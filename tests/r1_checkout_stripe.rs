use std::collections::BTreeMap;
use std::sync::Arc;

use app::checkout::start::{self as checkout_start, CheckoutRequest};
use app::checkout::{handle_stripe_event, order_payments};
use app::http::handlers::{checkout, early_access, order_page, webhooks_stripe};
use app::jobs::send_meta_event::SendMetaEvent;
use app::mail::late_payment::LatePaymentNotification;
use app::mail::new_order::NewOrderNotification;
use app::mail::order_confirmation::OrderConfirmation;
use app::models::{Bundle, DeliveryMethod, Drop, DropItem, Order, OrderStatus, Product, StripeEvent};
use app::services::stripe_gateway::{STRIPE_API_VERSION, StripePaymentGateway};
use app::services::{
    CheckoutLineItem, CheckoutSession, CheckoutSessionStatus, FakePaymentGateway, NewCheckoutSession, PaymentGateway,
};
use app::stock::ledger::{ReserveContext, SetAsideOrder, StockLedger};
use app::support::errors::DomainError;
use app::support::meta::MetaVisitor;
use app::support::turnstile::Turnstile;
use app::workflows::CheckoutSettlementWorkflow;
use hmac::{Hmac, KeyInit, Mac};
use laravel::db::Json;
use laravel::http::client;
use laravel::http::middleware::PreventRequestForgery;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::{mail, queue, workflow};
use serde_json::json;
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

struct StockedDrop {
    drop: Drop,
    box_5kg: DropItem,
    box_10kg: DropItem,
    mince: DropItem,
    delivery: DropItem,
}

async fn create_stocked_drop(boxes: i32, mince_qty: i32) -> laravel::Result<StockedDrop> {
    let drop = Drop::factory()
        .live()
        .state(|d, _| d.delivery_days(Json(vec!["2026-12-12".to_owned()])))
        .create()
        .await?;

    let box_5kg_prod = Product::factory()
        .beef_box(5)
        .state(|p, _| p.slug("5kg-beef-box").name("5kg Beef Box"))
        .create()
        .await?;
    let box_10kg_prod = Product::factory()
        .beef_box(10)
        .state(|p, _| p.slug("10kg-beef-box").name("10kg Beef Box"))
        .create()
        .await?;
    Bundle::factory()
        .for_(Bundle::product, &box_10kg_prod)
        .for_(Bundle::component, &box_5kg_prod)
        .state(|b, _| b.units(2_i16))
        .create()
        .await?;

    let mince_prod = Product::factory()
        .extra()
        .state(|p, _| p.slug("500g-beef-mince").name("500g Beef Mince"))
        .create()
        .await?;
    let delivery_prod = Product::factory()
        .delivery()
        .state(|p, _| p.slug("delivery").name("Delivery"))
        .create()
        .await?;

    let box_5kg = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_5kg_prod)
        .state(move |d, _| {
            d.price(16_000_i32)
                .stripe_price_id("price_box")
                .quantity(Some(boxes))
                .available(Some(boxes))
                .max_per_order(1_i16)
        })
        .create()
        .await?;

    let box_10kg = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_10kg_prod)
        .without_stock()
        .state(|d, _| {
            d.price(30_000_i32)
                .stripe_price_id("price_large_box")
                .max_per_order(1_i16)
        })
        .create()
        .await?;

    let mince = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &mince_prod)
        .state(move |d, _| {
            d.price(1_200_i32)
                .stripe_price_id("price_mince")
                .quantity(Some(mince_qty))
                .available(Some(mince_qty))
                .max_per_order(10_i16)
        })
        .create()
        .await?;

    let delivery = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &delivery_prod)
        .without_stock()
        .state(|d, _| d.price(1_500_i32).stripe_price_id("price_delivery"))
        .create()
        .await?;

    Ok(StockedDrop {
        drop,
        box_5kg,
        box_10kg,
        mince,
        delivery,
    })
}

fn qty_map(pairs: &[(i64, i32)]) -> BTreeMap<i64, i32> {
    pairs.iter().copied().collect()
}

fn sign_stripe_payload(payload: &[u8], secret: &str, timestamp: i64) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(payload);
    let sig = hex::encode(mac.finalize().into_bytes());
    format!("t={timestamp},v1={sig}")
}

fn checkout_test_app() -> Application {
    app::testing::create_with_routing(|routing, _| {
        routing
            .web(|route| {
                route.get("/order", order_page::show);
                route.get("/early/{drop:early_access_token}", early_access::show);
                route.post("/checkout", checkout::store);
                route.get("/checkout/cancel", checkout::cancel);
                route.get("/order-confirmed", checkout::confirmed);
            })
            .web(app::http::handlers::admin::routes)
            .api(|route| {
                route
                    .post("/webhooks/stripe", webhooks_stripe::handle)
                    .without_middleware::<PreventRequestForgery>();
            });
    })
}

#[laravel::test]
async fn start_checkout_holds_stock_adds_delivery_creates_stripe_session_and_dispatches_side_effects(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_second();
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
    let workflows = workflow::fake();

    let shop = create_stocked_drop(5, 10).await?;

    let url = checkout_start::run(CheckoutRequest {
        drop_id: shop.drop.id,
        quantities: qty_map(&[(shop.box_5kg.id, 1), (shop.mince.id, 2)]),
        delivery_method: DeliveryMethod::Delivery,
        delivery_day: Some("2026-12-12".parse()?),
        session_id: "visitor-a".to_owned(),
        ip: "192.0.2.1".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: Some(MetaVisitor {
            ip: Some("192.0.2.1".to_owned()),
            user_agent: Some("TestBrowser".to_owned()),
            fbp: Some("fb.1.1700000000000.111".to_owned()),
            fbc: Some("fb.1.1700000000000.click-abc".to_owned()),
        }),
        campaign: None,
        either_night: false,
    })
    .await?;

    let order = Order::query().first_or_fail().await?;
    let requests = stripe.created_requests();
    assert_eq!(requests.len(), 1);
    let sent = &requests[0];

    assert_eq!(url, "https://checkout.stripe.test/c/pay/cs_test_fake_1");
    assert_eq!(order.status, OrderStatus::Pending);
    assert_eq!(order.stripe_checkout_session_id.as_deref(), Some("cs_test_fake_1"));
    assert_eq!(order.total, 16_000 + 2 * 1_200 + 1_500);
    assert_eq!(order.expires_at, Some(laravel::now().plus(15.minutes()).timestamp()));
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(4));
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(8));

    assert_eq!(sent.order_public_id, order.public_id.to_string());
    assert_eq!(
        sent.line_items,
        vec![
            CheckoutLineItem {
                price: "price_box".to_owned(),
                quantity: 1,
            },
            CheckoutLineItem {
                price: "price_mince".to_owned(),
                quantity: 2,
            },
            CheckoutLineItem {
                price: "price_delivery".to_owned(),
                quantity: 1,
            },
        ]
    );
    assert!(sent.collect_shipping_address);
    assert_eq!(sent.expires_at, laravel::now().plus(31.minutes()).timestamp());
    assert!(
        sent.success_url
            .ends_with("/order-confirmed?session_id={CHECKOUT_SESSION_ID}")
    );
    assert!(
        sent.cancel_url
            .ends_with("/checkout/cancel?session_id={CHECKOUT_SESSION_ID}")
    );

    workflows.assert_started_where::<CheckoutSettlementWorkflow>(|wf| wf.order_id == order.id);

    Ok(())
}

#[laravel::test]
async fn start_checkout_skips_delivery_and_address_for_pickup_and_dispatches_meta_when_enabled(
    _app: Application,
) -> laravel::Result<()> {
    let meta_app = app::testing::configure()
        .with_envs([
            ("META_PIXEL_ID", "1234567890"),
            ("META_CONVERSIONS_API_TOKEN", "test-meta-token"),
        ])
        .create();

    meta_app
        .clone()
        .scope(async move || {
            let stripe = Arc::new(FakePaymentGateway::new());
            meta_app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
            let queue = queue::fake();
            let _workflows = workflow::fake();

            let shop = create_stocked_drop(5, 10).await?;

            checkout_start::run(CheckoutRequest {
                drop_id: shop.drop.id,
                quantities: qty_map(&[(shop.mince.id, 1)]),
                delivery_method: DeliveryMethod::Pickup,
                delivery_day: None,
                session_id: "visitor-pickup".to_owned(),
                ip: "192.0.2.1".to_owned(),
                bot_check_token: String::new(),
                early_access_token: None,
                visitor: Some(MetaVisitor {
                    ip: Some("192.0.2.1".to_owned()),
                    user_agent: Some("TestBrowser".to_owned()),
                    fbp: None,
                    fbc: None,
                }),
                campaign: None,
                either_night: false,
            })
            .await?;

            let req = &stripe.created_requests()[0];
            assert!(!req.collect_shipping_address);
            assert_eq!(
                req.line_items,
                vec![CheckoutLineItem {
                    price: "price_mince".to_owned(),
                    quantity: 1,
                }]
            );

            let order = Order::query().first_or_fail().await?;
            queue.assert_pushed_where::<SendMetaEvent>(|job| {
                job.event["event_name"] == "InitiateCheckout"
                    && job.event["event_id"] == format!("checkout-{}", order.public_id)
            });

            Ok::<_, laravel::Error>(())
        })
        .await
}

#[laravel::test]
async fn start_checkout_enforces_validation_rules_rate_limits_and_stripe_rollback(
    app: Application,
) -> laravel::Result<()> {
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
    let _workflows = workflow::fake();

    let shop = create_stocked_drop(5, 10).await?;
    let other_item = DropItem::factory().create().await?;

    let invalid_cases = [
        (
            qty_map(&[]),
            DeliveryMethod::Pickup,
            None,
            false,
            "Choose a box or at least one extra.",
        ),
        (
            qty_map(&[(shop.box_5kg.id, 1), (shop.box_10kg.id, 1)]),
            DeliveryMethod::Pickup,
            None,
            false,
            "Choose one box per order.",
        ),
        (
            qty_map(&[(shop.mince.id, 11)]),
            DeliveryMethod::Pickup,
            None,
            false,
            "You can order up to 10 of 500g Beef Mince.",
        ),
        (
            qty_map(&[(other_item.id, 1)]),
            DeliveryMethod::Pickup,
            None,
            false,
            "Something in your order isn’t part of this drop.",
        ),
        (
            qty_map(&[(shop.delivery.id, 1)]),
            DeliveryMethod::Pickup,
            None,
            false,
            "Something in your order isn’t part of this drop.",
        ),
        (
            qty_map(&[(shop.mince.id, 1)]),
            DeliveryMethod::Delivery,
            None,
            false,
            "Choose which night suits you for delivery.",
        ),
        (
            qty_map(&[(shop.mince.id, 1)]),
            DeliveryMethod::Delivery,
            Some("2020-01-01"),
            false,
            "That delivery night isn’t available. Choose another.",
        ),
        (
            qty_map(&[(shop.mince.id, 1)]),
            DeliveryMethod::Delivery,
            None,
            true,
            "Choose which night suits you for delivery.",
        ),
    ];

    for (idx, (quantities, delivery_method, day, either_night, expected_msg)) in invalid_cases.into_iter().enumerate() {
        let err = checkout_start::run(CheckoutRequest {
            drop_id: shop.drop.id,
            quantities,
            delivery_method,
            delivery_day: day.map(|d| d.parse().unwrap()),
            session_id: format!("rules-visitor-{idx}"),
            ip: "192.0.2.50".to_owned(),
            bot_check_token: String::new(),
            early_access_token: None,
            visitor: None,
            campaign: None,
            either_night,
        })
        .await
        .unwrap_err();
        assert_eq!(err.to_string(), expected_msg);
    }

    // 5 visitor tries per 10 minutes
    for _ in 0..5 {
        let _ = checkout_start::run(CheckoutRequest {
            drop_id: shop.drop.id,
            quantities: qty_map(&[]),
            delivery_method: DeliveryMethod::Pickup,
            delivery_day: None,
            session_id: "rate-limited-visitor".to_owned(),
            ip: "192.0.2.60".to_owned(),
            bot_check_token: String::new(),
            early_access_token: None,
            visitor: None,
            campaign: None,
            either_night: false,
        })
        .await
        .unwrap_err();
    }
    let rate_err = checkout_start::run(CheckoutRequest {
        drop_id: shop.drop.id,
        quantities: qty_map(&[(shop.mince.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "rate-limited-visitor".to_owned(),
        ip: "192.0.2.60".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await
    .unwrap_err();
    assert!(matches!(
        rate_err.downcast_ref::<DomainError>(),
        Some(DomainError::TooManyCheckoutAttempts { .. })
    ));

    app.travel(11.minutes());

    // Stripe error rolls back reserved stock immediately
    stripe.fail_next("Stripe is offline");
    let stripe_err = checkout_start::run(CheckoutRequest {
        drop_id: shop.drop.id,
        quantities: qty_map(&[(shop.box_5kg.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "stripe-fail-visitor".to_owned(),
        ip: "192.0.2.61".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await
    .unwrap_err();
    assert!(matches!(
        stripe_err.downcast_ref::<DomainError>(),
        Some(DomainError::PaymentProviderUnavailable(_))
    ));
    let failed_order = Order::query().first_or_fail().await?;
    assert_eq!(failed_order.status, OrderStatus::Expired);
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(5));

    // Stock-out gives the try back so 8 retries still hit InsufficientStock, not TooManyCheckoutAttempts
    let mut box_item = shop.box_5kg.clone();
    update!(box_item { available: Some(0_i32) }).await?;
    for _ in 0..8 {
        let err = checkout_start::run(CheckoutRequest {
            drop_id: shop.drop.id,
            quantities: qty_map(&[(shop.box_5kg.id, 1)]),
            delivery_method: DeliveryMethod::Pickup,
            delivery_day: None,
            session_id: "beaten-visitor".to_owned(),
            ip: "192.0.2.62".to_owned(),
            bot_check_token: String::new(),
            early_access_token: None,
            visitor: None,
            campaign: None,
            either_night: false,
        })
        .await
        .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<DomainError>(),
            Some(DomainError::InsufficientStock { .. })
        ));
    }

    Ok(())
}

#[laravel::test]
async fn start_checkout_enforces_turnstile_when_enabled(_app: Application) -> laravel::Result<()> {
    let ts_app = app::testing::configure()
        .with_envs([
            ("TURNSTILE_SITE_KEY", "test-site-key"),
            ("TURNSTILE_SECRET_KEY", "test-secret-key"),
        ])
        .create();

    ts_app
        .clone()
        .scope(async move || {
            assert!(Turnstile::is_enabled());
            let stripe = Arc::new(FakePaymentGateway::new());
            ts_app.swap_as(stripe as Arc<dyn PaymentGateway>);
            let _workflows = workflow::fake();

            let shop = create_stocked_drop(5, 10).await?;

            // Empty token fails without hitting network
            let http = client::fake();
            assert!(!Turnstile::passes(Some(""), Some("203.0.113.7")).await);
            assert!(!Turnstile::passes(Some(&"a".repeat(2049)), Some("203.0.113.7")).await);
            http.assert_nothing_sent();
            drop(http);

            // Cloudflare rejects bad token -> checkout_start::run returns FailedBotCheck
            let http_reject = client::fake().with(
                "challenges.cloudflare.com/*",
                json!({ "success": false, "error-codes": ["invalid-input-response"] }),
            );
            let err = checkout_start::run(CheckoutRequest {
                drop_id: shop.drop.id,
                quantities: qty_map(&[(shop.mince.id, 1)]),
                delivery_method: DeliveryMethod::Pickup,
                delivery_day: None,
                session_id: "bot-visitor".to_owned(),
                ip: "203.0.113.7".to_owned(),
                bot_check_token: "bad-token".to_owned(),
                early_access_token: None,
                visitor: None,
                campaign: None,
                either_night: false,
            })
            .await
            .unwrap_err();
            assert!(matches!(
                err.downcast_ref::<DomainError>(),
                Some(DomainError::FailedBotCheck)
            ));
            http_reject.assert_sent_count(1);
            drop(http_reject);

            // Cloudflare accepts genuine token
            let http_ok = client::fake().with("challenges.cloudflare.com/*", json!({ "success": true }));
            let url = checkout_start::run(CheckoutRequest {
                drop_id: shop.drop.id,
                quantities: qty_map(&[(shop.mince.id, 1)]),
                delivery_method: DeliveryMethod::Pickup,
                delivery_day: None,
                session_id: "human-visitor".to_owned(),
                ip: "203.0.113.8".to_owned(),
                bot_check_token: "good-token".to_owned(),
                early_access_token: None,
                visitor: None,
                campaign: None,
                either_night: false,
            })
            .await?;
            assert!(url.contains("cs_test_fake_"));
            http_ok.assert_sent_count(1);
            drop(http_ok);

            // Cloudflare 503 fails open so customers aren't blocked
            let _http_down = client::fake().with("challenges.cloudflare.com/*", 503);
            assert!(Turnstile::passes(Some("any-token"), Some("203.0.113.9")).await);

            Ok::<_, laravel::Error>(())
        })
        .await
}

#[laravel::test]
async fn start_checkout_lets_go_of_earlier_unpaid_checkouts_and_keeps_paid(app: Application) -> laravel::Result<()> {
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
    let _workflows = workflow::fake();
    let _mail = mail::fake();

    let shop = create_stocked_drop(5, 10).await?;

    // First checkout: 1 box
    checkout_start::run(CheckoutRequest {
        drop_id: shop.drop.id,
        quantities: qty_map(&[(shop.box_5kg.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "repeat-visitor".to_owned(),
        ip: "192.0.2.1".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await?;
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(4));

    // Second checkout by same visitor releases the first box
    checkout_start::run(CheckoutRequest {
        drop_id: shop.drop.id,
        quantities: qty_map(&[(shop.mince.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "repeat-visitor".to_owned(),
        ip: "192.0.2.1".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await?;
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(5));

    let first_order = Order::query().order_by(Order::id).first_or_fail().await?;
    assert_eq!(first_order.status, OrderStatus::Expired);
    assert!(stripe.retrieve_checkout_session("cs_test_fake_1").await?.is_expired());

    // Mark second session as paid on Stripe, then start a third checkout: second must transition to Paid!
    stripe.register_session(CheckoutSession {
        id: "cs_test_fake_2".to_owned(),
        status: CheckoutSessionStatus::Complete,
        payment_status: "paid".to_owned(),
        url: None,
        order_public_id: None,
        payment_intent_id: Some("pi_paid_2".to_owned()),
        customer_name: Some("Paid Buyer".to_owned()),
        email: Some("paid@example.test".to_owned()),
        phone: None,
        shipping_address: None,
    });
    checkout_start::run(CheckoutRequest {
        drop_id: shop.drop.id,
        quantities: qty_map(&[(shop.box_5kg.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "repeat-visitor".to_owned(),
        ip: "192.0.2.1".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await?;
    let second_order = Order::first_where(Order::stripe_checkout_session_id.eq("cs_test_fake_2"))
        .await?
        .expect("second order exists");
    assert_eq!(second_order.status, OrderStatus::Paid);
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(9));

    Ok(())
}

#[laravel::test]
async fn stripe_payment_gateway_api_calls_caching_and_hmac_verification(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let gateway = StripePaymentGateway::new("sk_test_fake");

    // 1. retrieve_price + cache + 404 resource_missing
    let http_price = client::fake()
        .with(
            "api.stripe.com/v1/prices/price_5kg*",
            json!({
                "id": "price_5kg",
                "object": "price",
                "active": true,
                "type": "one_time",
                "currency": "aud",
                "unit_amount": 16000,
                "product": { "id": "prod_1", "name": "5kg Beef Box" }
            }),
        )
        .with(
            "api.stripe.com/v1/prices/price_missing*",
            client::response()
                .status(404)
                .json(json!({ "error": { "code": "resource_missing", "message": "No such price" } })),
        );

    let price = gateway.retrieve_price("price_5kg").await?.expect("price returned");
    assert_eq!(price.unit_amount, Some(16_000));
    assert_eq!(price.currency, "aud");
    assert_eq!(price.price_type, "one_time");
    assert!(price.active);
    assert_eq!(price.product_name.as_deref(), Some("5kg Beef Box"));

    // Cached second call does not hit HTTP again
    let _ = gateway.retrieve_price("price_5kg").await?;
    http_price.assert_sent_count(1);
    http_price.assert_sent(|req| req.has_header("stripe-version", STRIPE_API_VERSION));

    assert!(gateway.retrieve_price("price_missing").await?.is_none());
    drop(http_price);

    // 2. active_prices pagination + cache + webhook_endpoints
    let http_list = client::fake()
        .with(
            "api.stripe.com/v1/prices*",
            client::sequence()
                .push(json!({
                    "object": "list",
                    "has_more": true,
                    "data": [{
                        "id": "price_1",
                        "active": true,
                        "type": "one_time",
                        "currency": "aud",
                        "unit_amount": 16000,
                        "product": { "name": "5kg Beef Box" }
                    }]
                }))
                .push(json!({
                    "object": "list",
                    "has_more": false,
                    "data": [{
                        "id": "price_2",
                        "active": true,
                        "type": "one_time",
                        "currency": "aud",
                        "unit_amount": 30000,
                        "product": { "name": "10kg Beef Box" }
                    }]
                })),
        )
        .with(
            "api.stripe.com/v1/webhook_endpoints*",
            json!({
                "object": "list",
                "has_more": false,
                "data": [{
                    "id": "we_1",
                    "status": "enabled",
                    "url": "https://fergusonlivestock.com.au/api/webhooks/stripe",
                    "enabled_events": ["checkout.session.completed", "charge.refunded"]
                }]
            }),
        );

    let active = gateway.active_prices().await?;
    assert_eq!(active.len(), 2);
    assert_eq!(active[0].id, "price_1");
    assert_eq!(active[1].id, "price_2");
    // Second call uses cache
    assert_eq!(gateway.active_prices().await?.len(), 2);

    let endpoints = gateway.webhook_endpoints().await?;
    assert_eq!(endpoints.len(), 1);
    assert!(endpoints[0].enabled);
    assert_eq!(
        endpoints[0].events,
        vec!["checkout.session.completed", "charge.refunded"]
    );
    http_list.assert_sent_count(3);
    drop(http_list);

    // 3. create_checkout_session, retrieve, expire, refund, 500 error
    let http_sessions = client::fake()
        .with(
            "api.stripe.com/v1/checkout/sessions",
            json!({
                "id": "cs_test_123",
                "status": "open",
                "payment_status": "unpaid",
                "url": "https://checkout.stripe.com/c/pay/cs_test_123",
                "metadata": { "order_id": "01J9ORDER" }
            }),
        )
        .with(
            "api.stripe.com/v1/checkout/sessions/cs_test_123",
            json!({
                "id": "cs_test_123",
                "status": "open",
                "payment_status": "unpaid",
                "metadata": { "order_id": "01J9ORDER" }
            }),
        )
        .with(
            "api.stripe.com/v1/checkout/sessions/cs_test_123/expire",
            json!({
                "id": "cs_test_123",
                "status": "expired",
                "payment_status": "unpaid",
                "metadata": { "order_id": "01J9ORDER" }
            }),
        )
        .with(
            "api.stripe.com/v1/refunds",
            json!({ "id": "re_1", "status": "succeeded" }),
        );

    let session = gateway
        .create_checkout_session(&NewCheckoutSession {
            order_public_id: "01J9ORDER".to_owned(),
            line_items: vec![CheckoutLineItem {
                price: "price_box".to_owned(),
                quantity: 1,
            }],
            collect_shipping_address: true,
            expires_at: laravel::now().plus(31.minutes()).timestamp(),
            success_url: "https://example.test/order-confirmed?session_id={CHECKOUT_SESSION_ID}".to_owned(),
            cancel_url: "https://example.test/checkout/cancel?session_id={CHECKOUT_SESSION_ID}".to_owned(),
        })
        .await?;
    assert_eq!(session.id, "cs_test_123");
    assert_eq!(
        session.url.as_deref(),
        Some("https://checkout.stripe.com/c/pay/cs_test_123")
    );
    http_sessions.assert_sent(|req| req.has_header("idempotency-key", "checkout-01J9ORDER"));

    let expired = gateway.expire_checkout_session("cs_test_123").await?;
    assert!(expired.is_expired());
    gateway.refund("pi_123", "late-payment-01J9ORDER").await?;
    drop(http_sessions);

    // 4. Webhook signature verification (HMAC-SHA256 + 300s timestamp tolerance)
    let payload = br#"{"id":"evt_sig_1","type":"checkout.session.completed","data":{"object":{}}}"#;
    let now_secs = laravel::now().timestamp().as_second();

    let valid_header = sign_stripe_payload(payload, "whsec_test", now_secs);
    let verified = StripePaymentGateway::verify_webhook_signature(payload, &valid_header, "whsec_test")
        .expect("valid signature must verify");
    assert_eq!(verified.id, "evt_sig_1");
    assert_eq!(verified.event_type, "checkout.session.completed");

    // Multiple v1 signatures (rotation)
    let rotated = format!("t={now_secs},v1=deadbeef,{valid_header}");
    assert!(StripePaymentGateway::verify_webhook_signature(payload, &rotated, "whsec_test").is_ok());

    // Expired timestamp (>300s)
    let stale_header = sign_stripe_payload(payload, "whsec_test", now_secs - 301);
    assert!(StripePaymentGateway::verify_webhook_signature(payload, &stale_header, "whsec_test").is_err());

    // Future timestamp (>300s)
    let future_header = sign_stripe_payload(payload, "whsec_test", now_secs + 301);
    assert!(StripePaymentGateway::verify_webhook_signature(payload, &future_header, "whsec_test").is_err());

    // Wrong secret / empty header
    assert!(StripePaymentGateway::verify_webhook_signature(payload, &valid_header, "whsec_wrong").is_err());
    assert!(StripePaymentGateway::verify_webhook_signature(payload, "", "whsec_test").is_err());

    Ok(())
}

#[laravel::test]
async fn handle_stripe_event_covers_all_five_events_and_late_payment_recovery_or_refund(
    app: Application,
) -> laravel::Result<()> {
    let _mail = mail::fake();
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
    let shop = create_stocked_drop(5, 10).await?;

    // 1. checkout.session.completed (unpaid -> Processing), then async_payment_succeeded -> Paid
    let mut order = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        ReserveContext {
            session_fingerprint: "fp-async".to_owned(),
            ..Default::default()
        },
    )
    .await?;
    update!(order {
        stripe_checkout_session_id: Some("cs_async".to_owned()),
    })
    .await?;

    let processing_evt = laravel::model::create!(StripeEvent {
        id: "evt_proc",
        event_type: "checkout.session.completed",
        payload: json!({
            "data": {
                "object": {
                    "id": "cs_async",
                    "status": "complete",
                    "payment_status": "unpaid",
                    "payment_intent": "pi_async",
                    "customer_details": { "name": "Sam Buyer", "email": "sam@example.test" }
                }
            }
        }),
        received_at: laravel::now().timestamp(),
        attempts: 0,
    })
    .await?;
    handle_stripe_event::handle(&processing_evt).await?;
    order.refresh().await?;
    assert_eq!(order.status, OrderStatus::Processing);
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(4));

    let async_ok_evt = StripeEvent {
        id: "evt_async_ok".to_owned(),
        event_type: "checkout.session.async_payment_succeeded".to_owned(),
        payload: json!({
            "data": {
                "object": {
                    "id": "cs_async",
                    "status": "complete",
                    "payment_status": "paid",
                    "payment_intent": "pi_async",
                    "customer_details": { "name": "Sam Buyer", "email": "sam@example.test" }
                }
            }
        }),
        ..processing_evt.clone()
    };
    handle_stripe_event::handle(&async_ok_evt).await?;
    order.refresh().await?;
    assert_eq!(order.status, OrderStatus::Paid);

    // 2. charge.refunded records partial refund without restocking
    let refund_evt = StripeEvent {
        id: "evt_refund".to_owned(),
        event_type: "charge.refunded".to_owned(),
        payload: json!({
            "data": {
                "object": {
                    "id": "ch_1",
                    "payment_intent": "pi_async",
                    "amount_refunded": 5000
                }
            }
        }),
        ..processing_evt.clone()
    };
    handle_stripe_event::handle(&refund_evt).await?;
    order.refresh().await?;
    assert_eq!(order.amount_refunded, 5000);
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(4));

    // 3. async_payment_failed releases stock
    let mut order_fail = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 2)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        ReserveContext {
            session_fingerprint: "fp-fail".to_owned(),
            ..Default::default()
        },
    )
    .await?;
    update!(order_fail {
        stripe_checkout_session_id: Some("cs_fail".to_owned()),
    })
    .await?;
    let fail_evt = StripeEvent {
        id: "evt_fail".to_owned(),
        event_type: "checkout.session.async_payment_failed".to_owned(),
        payload: json!({
            "data": { "object": { "id": "cs_fail", "status": "complete", "payment_status": "unpaid" } }
        }),
        ..processing_evt.clone()
    };
    handle_stripe_event::handle(&fail_evt).await?;
    order_fail.refresh().await?;
    assert_eq!(order_fail.status, OrderStatus::Failed);
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(10));

    Ok(())
}

#[laravel::test]
async fn handle_stripe_event_ignores_foreign_sessions_and_refunds_late_soldout_orders(
    app: Application,
) -> laravel::Result<()> {
    let _mail = mail::fake();
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
    let shop = create_stocked_drop(5, 10).await?;

    // 4. Foreign session with matching order_id metadata is ignored!
    let mut order_foreign = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        ReserveContext {
            session_fingerprint: "fp-foreign".to_owned(),
            ..Default::default()
        },
    )
    .await?;
    update!(order_foreign {
        stripe_checkout_session_id: Some("cs_real".to_owned()),
    })
    .await?;
    let foreign_evt = laravel::model::create!(StripeEvent {
        id: "evt_foreign",
        event_type: "checkout.session.completed",
        payload: json!({
            "data": {
                "object": {
                    "id": "cs_payment_link_other",
                    "status": "complete",
                    "payment_status": "paid",
                    "metadata": { "order_id": order_foreign.public_id.to_string() }
                }
            }
        }),
        received_at: laravel::now().timestamp(),
        attempts: 0,
    })
    .await?;
    handle_stripe_event::handle(&foreign_evt).await?;
    order_foreign.refresh().await?;
    assert_eq!(order_foreign.status, OrderStatus::Pending);

    // 5. Late payment when stock is sold out triggers automatic Stripe refund & LatePaymentNotification once
    let mut box_item = DropItem::find_or_fail(shop.box_5kg.id).await?;
    update!(box_item { available: Some(0_i32) }).await?;
    let mut timed_out = StockLedger::set_aside(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 1)]),
        SetAsideOrder {
            status: OrderStatus::Pending,
            ..Default::default()
        },
    )
    .await?;
    update!(timed_out {
        stripe_checkout_session_id: Some("cs_late_soldout".to_owned()),
    })
    .await?;
    order_payments::mark_expired(&mut timed_out).await?;
    // Buy all remaining mince so reclaim fails
    StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 9)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        ReserveContext {
            session_fingerprint: "fp-drain".to_owned(),
            ..Default::default()
        },
    )
    .await?;
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(0));

    let late_session = CheckoutSession {
        id: "cs_late_soldout".to_owned(),
        status: CheckoutSessionStatus::Complete,
        payment_status: "paid".to_owned(),
        url: None,
        order_public_id: Some(timed_out.public_id.to_string()),
        payment_intent_id: Some("pi_late_99".to_owned()),
        customer_name: Some("Late Buyer".to_owned()),
        email: Some("late@example.test".to_owned()),
        phone: Some("+61400000099".to_owned()),
        shipping_address: None,
    };
    assert!(!order_payments::mark_paid(&mut timed_out, &late_session).await?);
    assert!(!order_payments::mark_paid(&mut timed_out, &late_session).await?);
    timed_out.refresh().await?;
    assert_eq!(timed_out.status, OrderStatus::Expired);
    assert_eq!(timed_out.amount_refunded, timed_out.total);
    assert!(timed_out.refunded_at.is_some());
    assert_eq!(
        stripe.refunds(),
        vec![("pi_late_99".to_owned(), format!("late-payment-{}", timed_out.public_id))]
    );

    Ok(())
}

#[laravel::test]
async fn stripe_webhook_handler_verifies_hmac_deduplicates_and_retries_failed_events(
    _app: Application,
) -> laravel::Result<()> {
    let app = app::testing::configure_slice()
        .with_env("STRIPE_WEBHOOK_SECRET", "whsec_test")
        .with_routing(|routing, _| {
            routing.web(app::http::handlers::admin::routes).api(|route| {
                route
                    .post("/webhooks/stripe", webhooks_stripe::handle)
                    .without_middleware::<PreventRequestForgery>();
            });
        })
        .create();

    app.clone()
        .scope(async move || {
            let mail = mail::fake();
            let shop = create_stocked_drop(5, 10).await?;

            let mut order = StockLedger::reserve(
                &shop.drop,
                &qty_map(&[(shop.box_5kg.id, 1)]),
                DeliveryMethod::Pickup,
                None,
                laravel::now().plus(15.minutes()).timestamp(),
                ReserveContext {
                    session_fingerprint: "fp-wh".to_owned(),
                    ..Default::default()
                },
            )
            .await?;
            update!(order {
                stripe_checkout_session_id: Some("cs_wh_1".to_owned()),
            })
            .await?;

            let payload = serde_json::to_vec(&json!({
                "id": "evt_wh_1",
                "object": "event",
                "type": "checkout.session.completed",
                "data": {
                    "object": {
                        "id": "cs_wh_1",
                        "status": "complete",
                        "payment_status": "paid",
                        "metadata": { "order_id": order.public_id.to_string() },
                        "payment_intent": "pi_wh_1",
                        "customer_details": {
                            "name": "Sam Buyer",
                            "email": "buyer@example.test",
                            "phone": "+61400000002"
                        }
                    }
                }
            }))?;

            // Unsigned request rejected with 400
            app.post("/api/webhooks/stripe")
                .header("content-type", "application/json")
                .body(payload.clone())
                .await
                .assert_bad_request();
            assert_eq!(StripeEvent::query().count().await?, 0);

            let sig = sign_stripe_payload(&payload, "whsec_test", laravel::now().timestamp().as_second());

            // Send valid event twice -> deduplicated, processed once, 1 email queued
            app.post("/api/webhooks/stripe")
                .header("content-type", "application/json")
                .header("stripe-signature", &sig)
                .body(payload.clone())
                .await
                .assert_ok();
            app.post("/api/webhooks/stripe")
                .header("content-type", "application/json")
                .header("stripe-signature", &sig)
                .body(payload)
                .await
                .assert_ok();

            order.refresh().await?;
            assert_eq!(order.status, OrderStatus::Paid);
            let stored = StripeEvent::find_or_fail("evt_wh_1").await?;
            assert_eq!(stored.attempts, 1);
            assert!(stored.processed_at.is_some());
            mail.assert_queued_times::<OrderConfirmation>(1);
            mail.assert_queued_times::<NewOrderNotification>(1);

            // Previously failed event (processed_at is null) IS retried when Stripe resends it
            let mut order2 = StockLedger::reserve(
                &shop.drop,
                &qty_map(&[(shop.mince.id, 1)]),
                DeliveryMethod::Pickup,
                None,
                laravel::now().plus(15.minutes()).timestamp(),
                ReserveContext {
                    session_fingerprint: "fp-wh-2".to_owned(),
                    ..Default::default()
                },
            )
            .await?;
            update!(order2 {
                stripe_checkout_session_id: Some("cs_wh_2".to_owned()),
            })
            .await?;

            let retry_payload = json!({
                "id": "evt_wh_retry",
                "object": "event",
                "type": "checkout.session.completed",
                "data": {
                    "object": {
                        "id": "cs_wh_2",
                        "status": "complete",
                        "payment_status": "paid",
                        "payment_intent": "pi_wh_2",
                        "customer_details": { "name": "Retry Buyer", "email": "retry@example.test" }
                    }
                }
            });
            laravel::model::create!(StripeEvent {
                id: "evt_wh_retry",
                event_type: "checkout.session.completed",
                payload: retry_payload.clone(),
                received_at: laravel::now().minus(1.minute()).timestamp(),
                attempts: 1,
                last_error: Some("Temporary error".to_owned()),
            })
            .await?;

            let retry_bytes = serde_json::to_vec(&retry_payload)?;
            let retry_sig = sign_stripe_payload(&retry_bytes, "whsec_test", laravel::now().timestamp().as_second());
            app.post("/api/webhooks/stripe")
                .header("content-type", "application/json")
                .header("stripe-signature", &retry_sig)
                .body(retry_bytes)
                .await
                .assert_ok();

            order2.refresh().await?;
            assert_eq!(order2.status, OrderStatus::Paid);
            let retried = StripeEvent::find_or_fail("evt_wh_retry").await?;
            assert_eq!(retried.attempts, 2);
            assert_eq!(retried.last_error, None);
            assert!(retried.processed_at.is_some());

            Ok::<_, laravel::Error>(())
        })
        .await
}

#[laravel::test]
async fn checkout_http_handlers_store_cancel_and_confirmed_work_end_to_end(_app: Application) -> laravel::Result<()> {
    let app = checkout_test_app();

    app.clone()
        .scope(async move || {
            let stripe = Arc::new(FakePaymentGateway::new());
            app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
            let _workflows = workflow::fake();
            let _mail = mail::fake();

            let shop = create_stocked_drop(2, 5).await?;

            // POST /checkout -> 200 { redirect_url }
            let ok_resp = app
                .post("/checkout")
                .json(json!({
                    "drop_id": shop.drop.id,
                    "box": shop.box_5kg.id.to_string(),
                    "extras": { shop.mince.id.to_string(): 1 },
                    "delivery_method": "pickup"
                }))
                .await;
            ok_resp.assert_ok();
            let redirect_url = ok_resp.json()["redirect_url"].as_str().unwrap().to_owned();
            assert!(redirect_url.contains("cs_test_fake_1"));

            // GET /checkout/cancel expires order and redirects back to /order with notice
            let cancel_resp = app.get("/checkout/cancel?session_id=cs_test_fake_1").await;
            cancel_resp
                .assert_redirect_to("/order")
                .assert_session_has("checkout.notice", "Your order was cancelled and nothing was charged.");
            let cancelled = Order::first_where(Order::stripe_checkout_session_id.eq("cs_test_fake_1"))
                .await?
                .expect("order exists");
            assert_eq!(cancelled.status, OrderStatus::Expired);
            assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(2));

            // POST /checkout exceeding stock -> 409 Conflict with cut + notices
            let conflict_resp = app
                .post("/checkout")
                .json(json!({
                    "drop_id": shop.drop.id,
                    "quantities": { shop.mince.id.to_string(): 8 },
                    "delivery_method": "pickup"
                }))
                .await;
            conflict_resp.assert_status(409);
            assert!(!conflict_resp.json()["notices"].as_array().unwrap().is_empty());

            // POST /checkout missing delivery_method -> 422
            app.post("/checkout")
                .json(json!({
                    "drop_id": shop.drop.id,
                    "quantities": { shop.mince.id.to_string(): 1 }
                }))
                .await
                .assert_status(422);

            // POST /checkout with Stripe offline -> 503
            stripe.fail_next("Down");
            app.post("/checkout")
                .json(json!({
                    "drop_id": shop.drop.id,
                    "quantities": { shop.mince.id.to_string(): 1 },
                    "delivery_method": "pickup"
                }))
                .await
                .assert_status(503);

            // Successful checkout -> paid on Stripe -> GET /order-confirmed renders confirmation & escapes XSS
            let ok2 = app
                .post("/checkout")
                .json(json!({
                    "drop_id": shop.drop.id,
                    "box": shop.box_5kg.id.to_string(),
                    "delivery_method": "pickup"
                }))
                .await;
            ok2.assert_ok();
            let cs2 = ok2.json()["redirect_url"]
                .as_str()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_owned();

            stripe.register_session(CheckoutSession {
                id: cs2.clone(),
                status: CheckoutSessionStatus::Complete,
                payment_status: "paid".to_owned(),
                url: None,
                order_public_id: None,
                payment_intent_id: Some("pi_conf_2".to_owned()),
                customer_name: Some("<script>alert(1)</script> Buyer".to_owned()),
                email: Some("conf@example.test".to_owned()),
                phone: Some("+61412345678".to_owned()),
                shipping_address: None,
            });

            let conf_resp = app.get(format!("/order-confirmed?session_id={cs2}")).await;
            conf_resp
                .assert_ok()
                .assert_see("Order confirmed,")
                .assert_see("Your beef box is being prepared")
                .assert_see_html("&lt;script&gt;")
                .assert_dont_see_html("<script>alert(1)</script>");

            // Unknown or expired session on /order-confirmed redirects to /order
            app.get("/order-confirmed?session_id=cs_unknown")
                .await
                .assert_redirect_to("/order");
            app.get("/order-confirmed?session_id=cs_test_fake_1")
                .await
                .assert_redirect_to("/order");

            // Keep Sha256 exercised
            let _ = Sha256::digest(b"ok");

            Ok::<_, laravel::Error>(())
        })
        .await
}

#[laravel::test]
async fn order_payments_handles_cash_orders_and_late_payment_reclaim_of_bundles(
    _app: Application,
) -> laravel::Result<()> {
    let mail = mail::fake();
    let shop = create_stocked_drop(5, 10).await?;

    // Cash order: mark_cash_received & cancel_cash_order do not send emails
    let mut cash = StockLedger::set_aside(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1)]),
        SetAsideOrder {
            status: OrderStatus::CashOwed,
            customer_name: Some("Cash Friend".to_owned()),
            ..Default::default()
        },
    )
    .await?;
    assert!(order_payments::mark_cash_received(&mut cash).await?);
    assert_eq!(cash.status, OrderStatus::Paid);
    assert!(cash.paid_at.is_some());
    mail.assert_nothing_sent();

    let mut cash_cancel = StockLedger::set_aside(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 2)]),
        SetAsideOrder {
            status: OrderStatus::CashOwed,
            customer_name: Some("Cancel Friend".to_owned()),
            ..Default::default()
        },
    )
    .await?;
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(2));
    assert!(order_payments::cancel_cash_order(&mut cash_cancel).await?);
    assert_eq!(cash_cancel.status, OrderStatus::Expired);
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(4));

    // Late payment recovery on a 10kg bundle reclaims 2 units of 5kg stock
    let mut late_bundle = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_10kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        ReserveContext {
            session_fingerprint: "fp-late-bundle".to_owned(),
            ..Default::default()
        },
    )
    .await?;
    update!(late_bundle {
        stripe_checkout_session_id: Some("cs_late_bundle".to_owned()),
    })
    .await?;
    order_payments::mark_expired(&mut late_bundle).await?;
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(4));

    let paid_session = CheckoutSession {
        id: "cs_late_bundle".to_owned(),
        status: CheckoutSessionStatus::Complete,
        payment_status: "paid".to_owned(),
        url: None,
        order_public_id: Some(late_bundle.public_id.to_string()),
        payment_intent_id: Some("pi_late_bundle".to_owned()),
        customer_name: Some("Sam Bundle".to_owned()),
        email: Some("bundle@example.test".to_owned()),
        phone: None,
        shipping_address: None,
    };
    assert!(order_payments::mark_paid(&mut late_bundle, &paid_session).await?);
    assert_eq!(late_bundle.status, OrderStatus::Paid);
    assert!(late_bundle.released_at.is_none());
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(2));
    mail.assert_queued_where::<OrderConfirmation>(|m| m.has_to("bundle@example.test"));
    mail.assert_not_sent::<LatePaymentNotification>();

    Ok(())
}
