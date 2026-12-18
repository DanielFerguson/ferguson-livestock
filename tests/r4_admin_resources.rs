use std::sync::Arc;

use app::models::{
    Drop, DropItem, Notification, Order, OrderFeedback, OrderItem, OrderStatus, Product, SmsBroadcast, SmsMessage,
    SmsStatus, StripeEvent, Subscriber, User,
};
use app::services::{FakePaymentGateway, PaymentGateway, Price};
use laravel::http::client::Attachment;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

fn admin_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
            ("SHOP_ADMIN_PHONE", "+61412000999"),
        ])
        .with_routing(|routing, _| {
            routing.web(app::http::handlers::admin::routes);
        })
        .create()
}

async fn login_verified_admin(app: &Application) -> laravel::Result<(User, laravel::testing::TestResponse)> {
    let mut admin = create!(User::factory().admin() {
        password: "admin-password",
    })
    .await?;
    let codes = admin.regenerate_recovery_codes().await?;

    let login_res = app
        .post("/admin/login")
        .form([("email", admin.email.as_str()), ("password", "admin-password")])
        .await;
    login_res
        .assert_redirect_to("/admin/auth/challenge")
        .assert_authenticated_as(&admin);

    let verified_res = app
        .post("/admin/auth/challenge/recovery")
        .with_cookies_from(&login_res)
        .form([("code", codes[0].as_str())])
        .await;
    verified_res.assert_redirect_to("/admin");

    Ok((admin, verified_res))
}

#[laravel::test(app = admin_app)]
async fn dashboard_and_notifications_render_and_mark_read(app: Application) -> laravel::Result<()> {
    let (admin, session) = login_verified_admin(&app).await?;
    let drop = Drop::factory().live().create().name("November drop").await?;
    let box_product = Product::factory().beef_box(5).create().name("5kg Beef Box").await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_product)
        .create()
        .price(16500)
        .quantity(Some(10))
        .available(Some(8))
        .await?;

    let n1 = Notification::factory()
        .for_owner(&admin)
        .create()
        .data(json!({ "title": "Pre-flight passed", "status": "success" }))
        .await?;
    let n2 = Notification::factory()
        .for_owner(&admin)
        .create()
        .data(json!({ "title": "Second notice", "status": "info" }))
        .await?;

    app.get("/admin")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Dashboard")
        .equals("currentDropStats.dropName", "November drop")
        .has("textsOverview")
        .has("metaAdsOverview");

    app.get("/admin/notifications")
        .with_cookies_from(&session)
        .await
        .assert_ok()
        .assert_json_path("unreadCount", 2);

    app.post(format!("/admin/notifications/{}/read", n1.id))
        .with_cookies_from(&session)
        .header("Accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("unreadCount", 1);

    app.post("/admin/notifications/read-all")
        .with_cookies_from(&session)
        .header("Accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("unreadCount", 0);

    let reloaded = Notification::find_or_fail(n2.id).await?;
    assert!(reloaded.read_at.is_some());

    Ok(())
}

#[laravel::test(app = admin_app)]
async fn drops_crud_items_preflight_early_access_and_announce(app: Application) -> laravel::Result<()> {
    let (_admin, session) = login_verified_admin(&app).await?;
    let stripe = Arc::new(FakePaymentGateway::new());
    stripe.register_price(Price {
        id: "price_5kg_123".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(16500),
        product_name: Some("5kg Beef Box".to_owned()),
    });
    app.swap_as(stripe as Arc<dyn PaymentGateway>);
    let product = Product::factory().beef_box(5).create().name("5kg Beef Box").await?;

    // Create draft drop
    let create_res = app
        .post("/admin/drops")
        .with_cookies_from(&session)
        .json(json!({
            "name": "December drop",
            "opens_at": "2026-12-20T09:00",
            "closes_at": null,
            "delivery_days": ["2026-12-23"],
            "published": false,
            "announced": true
        }))
        .await;
    create_res.assert_redirect();

    let drop = Drop::first_where(Drop::name.eq("December drop"))
        .await?
        .expect("drop created");

    app.get(format!("/admin/drops/{}/edit", drop.id))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Drops/Edit")
        .equals("drop.name", "December drop");

    // Add drop item
    app.post(format!("/admin/drops/{}/items", drop.id))
        .with_cookies_from(&session)
        .json(json!({
            "product_id": product.id,
            "stripe_price_id": "price_5kg_123",
            "price_cents": 16500,
            "quantity": 12,
            "max_per_order": 2
        }))
        .await
        .assert_redirect_to(format!("/admin/drops/{}/edit", drop.id))
        .assert_session_missing("toast_error")
        .assert_valid(&[]);

    let item = DropItem::first_where(DropItem::drop_id.eq(drop.id))
        .await?
        .expect("drop item saved");
    assert_eq!(item.price, 16500);
    assert_eq!(item.available, Some(12));

    // Early access enable & disable
    app.post(format!("/admin/drops/{}/early-access", drop.id))
        .with_cookies_from(&session)
        .json(json!({ "new_link": false }))
        .await
        .assert_redirect_to(format!("/admin/drops/{}/edit", drop.id));

    let with_early = Drop::find_or_fail(drop.id).await?;
    assert!(with_early.early_access_token.is_some());

    app.delete(format!("/admin/drops/{}/early-access", drop.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect_to(format!("/admin/drops/{}/edit", drop.id));

    // Announce by text creates draft SmsBroadcast and redirects to its edit page
    let announce_res = app
        .post(format!("/admin/drops/{}/announce", drop.id))
        .with_cookies_from(&session)
        .await;
    announce_res.assert_redirect();
    let broadcast = SmsBroadcast::first_where(SmsBroadcast::drop_id.eq(drop.id))
        .await?
        .expect("announcement broadcast created");
    assert_eq!(broadcast.drop_id, Some(drop.id));
    assert!(broadcast.body.contains("Our next beef drop opens"));

    // Duplicate & verify scoped binding rejects deleting an item via another drop
    app.post(format!("/admin/drops/{}/duplicate", drop.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect();

    let other_drop = Drop::first_where(Drop::id.ne(drop.id))
        .await?
        .expect("duplicated drop created");

    app.delete(format!("/admin/drops/{}/items/{}", other_drop.id, item.id))
        .with_cookies_from(&session)
        .await
        .assert_not_found();

    // Remove item & delete original draft drop
    app.delete(format!("/admin/drops/{}/items/{}", drop.id, item.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect_to(format!("/admin/drops/{}/edit", drop.id));

    app.delete(format!("/admin/drops/{}", drop.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect_to("/admin/drops");

    Ok(())
}

#[laravel::test(app = admin_app)]
async fn products_crud_and_bundle_configuration(app: Application) -> laravel::Result<()> {
    let (_admin, session) = login_verified_admin(&app).await?;
    let base_box = Product::factory()
        .beef_box(5)
        .create()
        .slug("5kg-box")
        .name("5kg Box")
        .await?;

    app.post("/admin/products")
        .with_cookies_from(&session)
        .json(json!({
            "name": "10kg Family Box",
            "slug": "10kg-family-box",
            "product_type": "box",
            "sort": 2,
            "description": "Two 5kg boxes.",
            "weight_kg": 10,
            "best_for": "Families",
            "freezer_guidance": "Half shelf",
            "contents": ["Steaks", "Mince"],
            "bundle_component_id": base_box.id,
            "bundle_units": 2
        }))
        .await
        .assert_redirect();

    let created = Product::first_where(Product::slug.eq("10kg-family-box"))
        .await?
        .expect("bundle product created");

    app.get(format!("/admin/products/{}/edit", created.id))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Products/Edit")
        .equals("product.bundleComponentId", base_box.id)
        .equals("product.bundleUnits", 2);

    app.get("/admin/products?bundle=bundles")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Products/Index")
        .has_count("products", 1);

    Ok(())
}

#[laravel::test(app = admin_app)]
async fn orders_cash_fulfill_free_items_feedback_and_delivery_run(app: Application) -> laravel::Result<()> {
    let (_admin, session) = login_verified_admin(&app).await?;
    let drop = Drop::factory().live().create().name("Run Drop").await?;
    let box_prod = Product::factory().beef_box(5).create().name("5kg Box").await?;
    let extra_prod = Product::factory().extra().create().name("Sausages").await?;

    let box_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_prod)
        .create()
        .price(16500)
        .quantity(Some(10))
        .available(Some(10))
        .await?;
    let extra_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &extra_prod)
        .create()
        .price(1800)
        .quantity(Some(10))
        .available(Some(10))
        .await?;

    // Record cash order
    app.post("/admin/orders")
        .with_cookies_from(&session)
        .json(json!({
            "drop_id": drop.id,
            "items": [{ "drop_item_id": box_item.id, "quantity": 1 }],
            "delivery_method": "pickup",
            "customer_name": "Uncle Bob",
            "phone": "0412345678",
            "paid": false
        }))
        .await
        .assert_redirect();

    let order = Order::first_where(Order::drop_id.eq(drop.id))
        .await?
        .expect("cash order created");
    assert_eq!(order.status, OrderStatus::CashOwed);

    // Add and take back free item
    app.post(format!("/admin/orders/{}/free-items", order.id))
        .with_cookies_from(&session)
        .json(json!({ "drop_item_id": extra_item.id, "quantity": 2 }))
        .await
        .assert_redirect_to(format!("/admin/orders/{}", order.id));

    let free_line = OrderItem::first_where(OrderItem::order_id.eq(order.id) & OrderItem::free.eq(true))
        .await?
        .expect("free line added");

    app.delete(format!("/admin/orders/{}/free-items", order.id))
        .with_cookies_from(&session)
        .json(json!({ "order_item_id": free_line.id }))
        .await
        .assert_redirect_to(format!("/admin/orders/{}", order.id));

    // Mark cash received and fulfill
    app.post(format!("/admin/orders/{}/cash-received", order.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect();

    let paid_order = Order::find_or_fail(order.id).await?;
    assert_eq!(paid_order.status, OrderStatus::Paid);

    // Delivery run print & CSV
    app.get(format!("/admin/orders/delivery-run/{}", drop.id))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Orders/PrintDeliveryRun")
        .equals("pickupsCount", 1);

    app.get(format!("/admin/orders/delivery-run/{}/csv", drop.id))
        .with_cookies_from(&session)
        .await
        .assert_ok()
        .assert_header_contains("content-type", "text/csv");

    // Fulfill order
    app.post(format!("/admin/orders/{}/fulfill", order.id))
        .with_cookies_from(&session)
        .json(json!({ "order_ids": [order.id] }))
        .await
        .assert_redirect_to(format!("/admin/orders/{}", order.id));

    let fulfilled = Order::find_or_fail(order.id).await?;
    assert_eq!(fulfilled.status, OrderStatus::Fulfilled);

    // Orders index uses native Paginator shape
    app.get("/admin/orders")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Orders/Index")
        .has_count("orders.data", 1)
        .equals("orders.current_page", 1)
        .equals("orders.last_page", 1)
        .equals("orders.per_page", 25)
        .equals("orders.total", 1);

    // Feedback page
    create!(OrderFeedback {
        order: &fulfilled,
        rating: 5_i16,
        comment: Some("Incredible beef!".to_owned()),
    })
    .await?;

    app.get("/admin/order-feedback")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/OrderFeedback/Index")
        .has_count("feedback.data", 1);

    Ok(())
}

#[laravel::test(app = admin_app)]
async fn broadcasts_subscribers_order_texts_and_stripe_events(app: Application) -> laravel::Result<()> {
    let (_admin, session) = login_verified_admin(&app).await?;
    let sub = Subscriber::factory()
        .create()
        .first_name(Some("Jane".to_owned()))
        .phone("+61411222333")
        .postcode(Some("3350".to_owned()))
        .await?;

    // Preview & create broadcast
    app.post("/admin/sms-broadcasts/preview")
        .with_cookies_from(&session)
        .json(json!({
            "body": "Beef boxes open Saturday at 9am.",
            "audience_scope": "everyone",
            "postcodes": [],
            "subscriber_ids": []
        }))
        .await
        .assert_ok()
        .assert_json_path("recipients", 1);

    app.post("/admin/sms-broadcasts")
        .with_cookies_from(&session)
        .json(json!({
            "body": "Beef boxes open Saturday at 9am.",
            "audience_scope": "everyone",
            "postcodes": [],
            "subscriber_ids": []
        }))
        .await
        .assert_redirect();

    let broadcast = SmsBroadcast::query().first().await?.expect("broadcast saved");

    // Send test, schedule, unschedule, send now
    app.post(format!("/admin/sms-broadcasts/{}/send-test", broadcast.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect_to(format!("/admin/sms-broadcasts/{}", broadcast.id));

    let future = laravel::now().plus(2.days());
    let future_str = future.format("%Y-%m-%dT%H:%M");
    app.post(format!("/admin/sms-broadcasts/{}/schedule", broadcast.id))
        .with_cookies_from(&session)
        .json(json!({
            "scheduled_for": future_str,
            "send_during_quiet_hours": true
        }))
        .await
        .assert_redirect();

    app.post(format!("/admin/sms-broadcasts/{}/unschedule", broadcast.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect();

    app.post(format!("/admin/sms-broadcasts/{}/send-now", broadcast.id))
        .with_cookies_from(&session)
        .json(json!({ "send_during_quiet_hours": true }))
        .await
        .assert_redirect();

    // Subscribers CSV export & Klaviyo import & edit & opt-out & delete
    app.get("/admin/subscribers/export")
        .with_cookies_from(&session)
        .await
        .assert_ok()
        .assert_header_contains("content-type", "text/csv")
        .assert_see("+61411222333");

    let csv_payload = "First Name,Phone Number,Zip Code,SMS Consent,SMS Consent Timestamp\nSam,0499888777,3350,SUBSCRIBED,2026-10-01 10:00:00\n";
    app.post("/admin/subscribers/import")
        .with_cookies_from(&session)
        .attach(
            "file",
            Attachment::from_data(csv_payload.as_bytes().to_vec(), "klaviyo.csv"),
        )
        .await
        .assert_redirect_to("/admin/subscribers");

    assert!(
        Subscriber::query()
            .filter(Subscriber::phone.eq("+61499888777"))
            .exists()
            .await?
    );

    app.get(format!("/admin/subscribers/{}/edit", sub.id))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Subscribers/Edit");

    app.post(format!("/admin/subscribers/{}/opt-out", sub.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect();

    // Order texts index
    let drop = Drop::factory().live().create().await?;
    SmsMessage::factory()
        .state(|m, _| m.status(SmsStatus::Queued).is_order_confirmation(true))
        .create()
        .await?;

    app.get("/admin/order-texts")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/OrderTexts/Index")
        .has_count("orderTexts.data", 1);

    app.get(format!("/admin/order-texts/drops/{}/preview", drop.id))
        .with_cookies_from(&session)
        .await
        .assert_ok();

    // Stripe events & retry
    let ev = create!(StripeEvent {
        id: "evt_test_retry_1",
        event_type: "checkout.session.completed",
        payload: json!({ "id": "evt_test_retry_1" }),
        received_at: laravel::now().timestamp(),
        last_error: Some("Temporary error".to_owned()),
    })
    .await?;

    app.get("/admin/stripe-events")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/StripeEvents/Index")
        .has_count("events.data", 1);

    app.post(format!("/admin/stripe-events/{}/retry", ev.id))
        .with_cookies_from(&session)
        .await
        .assert_redirect();

    Ok(())
}

#[laravel::test]
async fn awards_require_a_verified_admin(app: Application) -> laravel::Result<()> {
    app.get("/admin/awards").await.assert_redirect_to("/admin/login");
    app.post("/admin/awards").json(json!({})).await.assert_unauthorized();
    let user = User::factory().create().await?;
    app.post("/admin/awards")
        .acting_as(&user)
        .json(json!({}))
        .await
        .assert_forbidden();
    let admin = User::factory().admin().create().await?;
    app.get("/admin/awards")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/admin/auth/challenge");
    Ok(())
}

#[laravel::test]
async fn awards_validate_and_refresh_the_public_record(app: Application) -> laravel::Result<()> {
    let (_, session) = login_verified_admin(&app).await?;
    app.get("/admin/awards")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Awards/Index")
        .has("awards");
    let mut award = json!({
        "category": "animal",
        "event": "Test Show",
        "year": 2026,
        "title": "Junior Champion",
        "featured": true
    });
    app.post("/admin/awards")
        .with_cookies_from(&session)
        .json(award.clone())
        .await
        .assert_invalid(&["animal"]);
    award["animal"] = json!("Wattledene Hovea");
    app.get("/").await.assert_see("See all 39 show results");
    app.get("/show-results").await.assert_dont_see("Test Show");

    app.post("/admin/awards")
        .with_cookies_from(&session)
        .json(award.clone())
        .await
        .assert_redirect_to("/admin/awards");
    app.get("/")
        .await
        .assert_see("See all 40 show results")
        .assert_see("Test Show 2026");
    app.get("/show-results")
        .await
        .assert_see("Test Show")
        .assert_see("32 individual awards");

    award["animal"] = json!("wattledene hovea");
    app.post("/admin/awards")
        .with_cookies_from(&session)
        .json(award.clone())
        .await
        .assert_invalid(&["title"]);
    let saved = app::models::Award::first_where(app::models::Award::event.eq("Test Show"))
        .await?
        .unwrap();
    let url = format!("/admin/awards/{}", saved.id);
    award["category"] = json!("group");
    award["title"] = json!("Group of three");
    app.patch(&url)
        .with_cookies_from(&session)
        .json(award)
        .await
        .assert_redirect_to("/admin/awards");
    app.assert_database_has("awards", json!({"id":saved.id, "animal":null, "featured":false}))
        .await;
    app.get("/").await.assert_dont_see("Test Show 2026");
    app.get("/show-results")
        .await
        .assert_see("Group of three")
        .assert_see("five group awards");
    app.delete(&url)
        .with_cookies_from(&session)
        .await
        .assert_redirect_to("/admin/awards");
    app.get("/show-results").await.assert_dont_see("Test Show");
    app.get("/").await.assert_see("See all 39 show results");
    Ok(())
}
