use std::sync::Arc;

use app::models::{
    Bundle, DeliveryMethod, Drop, DropItem, DropStatus, McpToken, Notification, Order, OrderItem, OrderStatus, Product,
    ProductType, PushSubscription, SmsBroadcast, SmsDirection, SmsMessage, SmsStatus, Subscriber, User,
};
use app::seeders;
use app::services::{FakePaymentGateway, FakeSmsGateway, PaymentGateway, SmsGateway};
use app::support::ad_campaign::AdCampaign;
use app::support::catalogue::Catalogue;
use app::support::errors::DomainError;
use laravel::db::{self, Json};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

#[laravel::test]
async fn product_seeder_is_idempotent_and_seeds_catalogue_and_bundles(app: Application) -> laravel::Result<()> {
    app.seed(seeders::products).await;
    seeders::products().await?;

    app.assert_database_count("products", 11).await;
    app.assert_database_count("bundles", 3).await;

    let box_10 = Product::query()
        .with(Product::bundle)
        .filter(Product::slug.eq("beef-box-10kg"))
        .first_or_fail()
        .await?;
    assert!(box_10.is_bundle());
    assert!(!box_10.has_own_stock());
    assert_eq!(box_10.bundle.as_ref().map(|b| b.units), Some(2));

    let delivery = Product::first_where(Product::slug.eq("delivery-fee"))
        .await?
        .expect("delivery seeded");
    assert_eq!(delivery.product_type, ProductType::Delivery);
    assert!(!delivery.has_own_stock());

    Ok(())
}

#[laravel::test]
async fn demo_drop_and_admin_seeders_populate_catalogue_from_database(app: Application) -> laravel::Result<()> {
    app.seed(seeders::demo_drop).await;

    let catalogue = Catalogue::from_database().await?;
    assert_eq!(catalogue.boxes().len(), 2);
    assert_eq!(catalogue.delivery_fee(), Some(1_500));
    assert_eq!(catalogue.starting_box_price(), Some(16_000));

    let five_kg = catalogue.find("beef-box-5kg").expect("5kg box present");
    assert_eq!(five_kg.box_details.as_ref().and_then(|d| d.per_kg_price), Some(3_200));

    app.seed(seeders::admin_user).await;
    let admin = User::admin().await?.expect("admin user seeded");
    assert!(admin.can_access_admin());

    Ok(())
}

#[laravel::test]
async fn postgres_check_constraints_reject_invalid_stock_orders_and_feedback(_app: Application) -> laravel::Result<()> {
    let drop = Drop::factory().live().create().await?;
    let product = Product::factory().create().await?;

    // available > quantity must be rejected by Postgres CHECK constraint
    let bad_stock = db::transaction(async |_| {
        db::query!(
            "INSERT INTO drop_items (drop_id, product_id, price, stripe_price_id, quantity, available, max_per_order, created_at, updated_at) VALUES ({drop.id}, {product.id}, 16000, 'price_bad_1', 5, 6, 10, now(), now())"
        )
        .insert()
        .await
    })
    .await;
    assert!(bad_stock.is_err());

    // quantity non-null with available null must be rejected
    let half_null = db::transaction(async |_| {
        db::query!(
            "INSERT INTO drop_items (drop_id, product_id, price, stripe_price_id, quantity, available, max_per_order, created_at, updated_at) VALUES ({drop.id}, {product.id}, 16000, 'price_bad_2', 5, NULL, 10, now(), now())"
        )
        .insert()
        .await
    })
    .await;
    assert!(half_null.is_err());

    let drop_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &product)
        .create()
        .await?;
    let order = Order::factory().for_(Order::drop, &drop).create().await?;

    // free = true with non-zero unit_price must be rejected
    let bad_free = db::transaction(async |_| {
        db::query!(
            "INSERT INTO order_items (order_id, drop_item_id, product_id, quantity, unit_price, free, created_at, updated_at) VALUES ({order.id}, {drop_item.id}, {product.id}, 1, 16000, true, now(), now())"
        )
        .insert()
        .await
    })
    .await;
    assert!(bad_free.is_err());

    // rating outside 1..=5 must be rejected
    let bad_rating = db::transaction(async |_| {
        db::query!(
            "INSERT INTO order_feedback (order_id, rating, created_at, updated_at) VALUES ({order.id}, 6, now(), now())"
        )
        .insert()
        .await
    })
    .await;
    assert!(bad_rating.is_err());

    Ok(())
}

#[laravel::test]
async fn bundle_problems_for_enforces_domain_rules(_app: Application) -> laravel::Result<()> {
    let base = Product::factory().create().await?;
    let bundle_product = Product::factory().create().await?;
    let third = Product::factory().create().await?;
    let delivery = Product::factory().delivery().create().await?;

    assert!(Bundle::problems_for(&bundle_product, &base, 2).await?.is_empty());
    assert!(!Bundle::problems_for(&bundle_product, &base, 0).await?.is_empty());
    assert!(!Bundle::problems_for(&delivery, &base, 1).await?.is_empty());
    assert!(
        !Bundle::problems_for(&bundle_product, &bundle_product, 1)
            .await?
            .is_empty()
    );
    assert!(!Bundle::problems_for(&bundle_product, &delivery, 1).await?.is_empty());

    Bundle::factory()
        .for_(Bundle::product, &bundle_product)
        .for_(Bundle::component, &base)
        .create()
        .await?;

    // Cannot nest bundles in either direction.
    assert!(!Bundle::problems_for(&third, &bundle_product, 2).await?.is_empty());
    assert!(!Bundle::problems_for(&base, &third, 2).await?.is_empty());

    // A product already carrying stock on a drop cannot become a bundle.
    let drop = Drop::factory().create().await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &third)
        .create()
        .await?;
    assert!(!Bundle::problems_for(&third, &base, 2).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn drop_lifecycle_conflicts_and_duplication(_app: Application) -> laravel::Result<()> {
    let now = laravel::now().timestamp();

    let mut live = Drop::factory().live().create().await?;
    let product = Product::factory().create().await?;
    let mut item = DropItem::factory()
        .for_(DropItem::drop, &live)
        .for_(DropItem::product, &product)
        .create()
        .await?;

    live.load(Drop::items).await?;
    assert_eq!(live.status().await?, DropStatus::Live);
    assert_eq!(Drop::current().await?.map(|d| d.id), Some(live.id));
    assert_eq!(Drop::featured().await?.map(|d| d.id), Some(live.id));

    // Sold out when all own-stock items hit 0 available.
    update!(item { available: Some(0) }).await?;
    live.load(Drop::items).await?;
    assert_eq!(live.status().await?, DropStatus::SoldOut);

    // Announced draft shows in Drop::announced().
    let announced = Drop::factory().announced().create().await?;
    assert_eq!(announced.status().await?, DropStatus::Announced);
    assert_eq!(Drop::announced().await?.map(|d| d.id), Some(announced.id));

    // Duplicate as draft shifts opens_at and delivery_days by 7 days and resets available = quantity.
    let copy = live.duplicate_as_draft().await?;
    assert_eq!(copy.status().await?, DropStatus::Draft);
    assert!(copy.name.ends_with("(copy)"));
    assert_eq!(copy.opens_at, live.opens_at.plus(7.days()));
    assert_eq!(copy.delivery_days.0, vec!["2026-12-19"]);
    assert_eq!(copy.items.len(), 1);
    assert_eq!(copy.items[0].available, copy.items[0].quantity);

    // Conflicting published drop detection.
    assert!(Drop::conflicting_with(live.opens_at, None, None).await?.is_some());
    assert!(
        Drop::conflicting_with(live.opens_at, None, Some(live.id))
            .await?
            .is_none()
    );

    // Early access start/stop and deletion guard.
    let token = live.start_early_access().await?;
    assert_eq!(token.len(), 40);
    assert!(live.accepts_early_orders().await?);
    live.stop_early_access().await?;
    assert!(!live.accepts_early_orders().await?);
    assert!(live.why_it_cant_be_deleted().await?.is_some());

    // Closing the drop transitions status to Closed.
    live.close_now().await?;
    assert_eq!(live.status().await?, DropStatus::Closed);
    assert!(live.closed_at.unwrap() >= now);

    Ok(())
}

#[laravel::test]
async fn drop_item_hook_adjusts_stock_atomically_and_guards_removal(_app: Application) -> laravel::Result<()> {
    let drop = Drop::factory().create().await?;
    let base = Product::factory().create().await?;
    let bundle_prod = Product::factory().create().await?;
    Bundle::factory()
        .for_(Bundle::product, &bundle_prod)
        .for_(Bundle::component, &base)
        .create()
        .await?;

    // Creating hook auto-sets available = quantity when available is omitted.
    let mut item = create!(DropItem {
        drop: &drop,
        product: &base,
        price: 16_000,
        stripe_price_id: "price_hook_test",
        quantity: Some(10),
    })
    .await?;
    assert_eq!(item.available, Some(10));

    // Simulate 4 units committed (quantity=10, available=6).
    update!(item { available: Some(6) }).await?;
    assert_eq!(item.committed(), 4);

    // Increasing stock by 5 lifts both quantity and available by 5.
    item.adjust_quantity_to(15).await?;
    assert_eq!(item.quantity, Some(15));
    assert_eq!(item.available, Some(11));

    // Decreasing below committed (4) fails with DomainError::QuantityBelowCommitted.
    let err = item.adjust_quantity_to(3).await.unwrap_err();
    let domain = err.downcast_ref::<DomainError>().expect("expected DomainError");
    assert!(matches!(domain, DomainError::QuantityBelowCommitted { committed: 4 }));

    // Cannot remove while committed > 0.
    assert!(item.why_it_cant_be_removed().await?.is_some());

    // Even at 0 committed, cannot remove while dependent bundle is on the same drop.
    update!(item {
        available: item.quantity
    })
    .await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &bundle_prod)
        .without_stock()
        .create()
        .await?;
    let reason = item
        .why_it_cant_be_removed()
        .await?
        .expect("dependent bundle should block removal");
    assert!(reason.contains("sold from its stock"));

    Ok(())
}

#[laravel::test]
async fn order_hooks_and_presentation_helpers(_app: Application) -> laravel::Result<()> {
    let drop = create!(Drop {
        name: "Spring Drop",
        opens_at: laravel::now(),
        delivery_days: Json(vec!["2026-12-10".to_owned(), "2026-12-11".to_owned()]),
    })
    .await?;

    let order = Order::factory()
        .for_(Order::drop, &drop)
        .paid()
        .delivery(Some("2026-12-10".parse()?))
        .state(|o, _| {
            o.customer_name(Some("Daniel Ferguson".to_owned()))
                .email(Some("daniel@example.com".to_owned()))
        })
        .create()
        .await?;

    assert!(Order::is_valid_access_token(&order.access_token));
    assert!(order.reference().starts_with("FL-"));
    assert_eq!(order.reference().len(), 9);
    assert_eq!(order.first_name(), Some("Daniel"));
    assert_eq!(order.email_hint().as_deref(), Some("d•••@example.com"));
    assert_eq!(
        order.delivery_night(Some(&drop)).as_deref(),
        Some("Thursday night, 10 December")
    );
    assert_eq!(order.delivery_summary(), "Delivery, Thu 10 Dec");
    assert!(!order.is_refunded_in_full());
    assert_eq!(order.status, OrderStatus::Paid);
    assert_eq!(order.delivery_method, DeliveryMethod::Delivery);

    let pickup = Order::factory().for_(Order::drop, &drop).create().await?;
    assert_eq!(pickup.delivery_night(Some(&drop)), None);
    assert_eq!(pickup.delivery_summary(), "Farm pickup");

    // Verify OrderItem persists cleanly with stock_drop_item_id link.
    let drop_item = DropItem::factory().for_(DropItem::drop, &drop).create().await?;
    let line = OrderItem::factory()
        .for_(OrderItem::order, &order)
        .for_(OrderItem::drop_item, &drop_item)
        .create()
        .await?;
    assert_eq!(line.line_total(), line.unit_price * line.quantity);

    Ok(())
}

#[laravel::test]
async fn subscriber_sign_up_respects_opt_out_and_opt_back_in(_app: Application) -> laravel::Result<()> {
    let campaign = AdCampaign::from_tags(Some("meta"), Some("paid"), Some("spring")).unwrap();

    let mut sub =
        Subscriber::record_sign_up("Sam", "+61412345678", "3350", Some("203.0.113.1"), Some(&campaign)).await?;

    assert!(sub.is_subscribed());
    assert_eq!(sub.utm_source.as_deref(), Some("meta"));

    // Opting out prevents a website form re-submission from silently re-subscribing.
    sub.opt_out().await?;
    assert!(!sub.is_subscribed());

    let after_resubmit = Subscriber::record_sign_up("Sammy", "+61412345678", "3351", None, None).await?;
    assert_eq!(after_resubmit.id, sub.id);
    assert!(!after_resubmit.is_subscribed());
    assert_eq!(after_resubmit.first_name.as_deref(), Some("Sam"));

    // Texting START opts back in with fresh consent wording.
    sub.opt_back_in().await?;
    assert!(sub.is_subscribed());
    assert_eq!(sub.consent_source, "text reply");
    assert_eq!(sub.consent_wording, Subscriber::TEXT_REPLY_CONSENT_WORDING);

    Ok(())
}

#[laravel::test]
async fn sms_message_hooks_claim_next_and_monotonic_status(_app: Application) -> laravel::Result<()> {
    let broadcast = SmsBroadcast::factory().create().await?;
    let sub = Subscriber::factory().create().await?;

    // Creating hook sets contact_phone from `to` (outbound) or `from` (inbound).
    let outbound = create!(SmsMessage {
        subscriber: &sub,
        broadcast: &broadcast,
        direction: SmsDirection::Outbound,
        to: &sub.phone,
        from: "+61485048980",
        body: "Hello!",
        status: SmsStatus::Queued,
    })
    .await?;
    assert_eq!(outbound.contact_phone, sub.phone);

    let inbound = create!(SmsMessage {
        direction: SmsDirection::Inbound,
        to: "+61485048980",
        from: "+61499888777",
        body: "When is the next drop?",
        status: SmsStatus::Received,
    })
    .await?;
    assert_eq!(inbound.contact_phone, "+61499888777");

    // Claiming next queued message atomically moves it to Sending.
    let claimed = SmsMessage::claim_next(broadcast.id)
        .await?
        .expect("should claim queued message");
    assert_eq!(claimed.id, outbound.id);
    assert_eq!(claimed.status, SmsStatus::Sending);
    assert!(SmsMessage::claim_next(broadcast.id).await?.is_none());

    // Monotonic status updates: Sending -> Delivered sets delivered_at, and later Sent is ignored.
    claimed.record_status(SmsStatus::Delivered, None).await?;
    let delivered = SmsMessage::find_or_fail(claimed.id).await?;
    assert_eq!(delivered.status, SmsStatus::Delivered);
    assert!(delivered.delivered_at.is_some());

    delivered.record_status(SmsStatus::Sent, Some(30008)).await?;
    let after_stale = SmsMessage::find_or_fail(claimed.id).await?;
    assert_eq!(after_stale.status, SmsStatus::Delivered);
    assert_eq!(after_stale.error_code, None);

    Ok(())
}

#[laravel::test]
async fn mcp_token_issue_lookup_expiry_and_revocation(_app: Application) -> laravel::Result<()> {
    let user = User::factory().admin().create().await?;

    let (mut token, plain_text) = McpToken::issue(&user, "Claude", None).await?;
    assert!(plain_text.starts_with(McpToken::PREFIX));
    assert_eq!(token.token_hash, McpToken::hash(&plain_text));

    let found = McpToken::find_usable(&plain_text).await?.expect("token should resolve");
    assert_eq!(found.id, token.id);
    assert_eq!(found.user.id, user.id);

    assert!(McpToken::find_usable("wrong_prefix_abc").await?.is_none());

    // Revoked token is no longer usable.
    update!(token {
        revoked_at: laravel::now()
    })
    .await?;
    assert!(McpToken::find_usable(&plain_text).await?.is_none());

    // Expired token is not usable.
    let (_expired, expired_plain) =
        McpToken::issue(&user, "Old", Some(laravel::now().minus(1.hour()).timestamp())).await?;
    assert!(McpToken::find_usable(&expired_plain).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn container_swaps_payment_and_sms_gateways(app: Application) -> laravel::Result<()> {
    let payments = Arc::new(FakePaymentGateway::new());
    let sms = Arc::new(FakeSmsGateway::new());

    app.swap_as(Arc::clone(&payments) as Arc<dyn PaymentGateway>);
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);

    let resolved_sms = app.resolve::<dyn SmsGateway>().await;
    let sent = resolved_sms.send("+61412345678", "Test SMS").await?;
    assert_eq!(sent.segments, 1);
    assert_eq!(sms.sent().len(), 1);

    let resolved_payments = app.resolve::<dyn PaymentGateway>().await;
    assert!(resolved_payments.active_prices().await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn m0_model_helpers_recovery_codes_push_and_notifications(_app: Application) -> laravel::Result<()> {
    let mut admin = User::factory().admin().create().await?;

    let codes = admin.regenerate_recovery_codes().await?;
    assert_eq!(codes.len(), 8);
    assert!(admin.verify_recovery_code(&codes[0].to_lowercase()).await?);
    // Single-use: verifying the same code again fails.
    assert!(!admin.verify_recovery_code(&codes[0]).await?);
    assert!(!admin.verify_recovery_code("INVALID-CODE").await?);

    let sub = PushSubscription::upsert_for_user(
        &admin,
        "https://web.push.apple.com/test-endpoint",
        Some("BOr3c2"),
        Some("auth-token"),
        Some("aes128gcm"),
    )
    .await?;
    assert!(sub.subscription_info().is_some());
    assert_eq!(admin.push_subscriptions().await?.len(), 1);
    assert_eq!(
        PushSubscription::delete_for_user_by_endpoint(&admin, "https://web.push.apple.com/test-endpoint").await?,
        1
    );
    assert!(admin.push_subscriptions().await?.is_empty());

    let mut notification = Notification::record_for_user(
        &admin,
        "App\\Notifications\\DropPreflightFinished",
        json!({ "title": "Drop ready" }),
    )
    .await?;
    assert_eq!(Notification::unread_count_for_user(&admin).await?, 1);
    notification.mark_read().await?;
    assert_eq!(Notification::unread_count_for_user(&admin).await?, 0);

    let (_token, plain) = McpToken::issue(&admin, "Test", None).await?;
    let mut found = McpToken::find_by_plain_text(&plain)
        .await?
        .expect("token should resolve");
    assert!(found.last_used_at.is_none());
    found.touch_last_used().await?;
    assert!(found.last_used_at.is_some());

    Ok(())
}
