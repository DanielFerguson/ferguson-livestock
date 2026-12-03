use std::collections::BTreeSet;
use std::sync::Arc;

use app::jobs::process_stripe_event::ProcessStripeEvent;
use app::models::{
    DeliveryMethod, Drop, DropItem, McpToken, Order, OrderStatus, Product, SmsMessage, StripeEvent, Subscriber, User,
};
use app::services::{
    FakePaymentGateway, FakeSmsGateway, PaymentGateway, Price, SmsGateway, StripeWebhookEvents, WebhookEndpoint,
};
use app::workflows::{OrderConfirmationTextWorkflow, ScheduledBroadcastWorkflow};
use laravel::db::Json;
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::{Dates, Timestamp, ToSpan};
use laravel::{queue, workflow};
use serde_json::{Value, json};

fn configured_mcp_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_SHORT_DOMAIN", "fergs.au"),
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
            ("SHOP_ADMIN_PHONE", "+61412000999"),
            ("STRIPE_KEY", "pk_test_123"),
            ("STRIPE_SECRET", "sk_test_123"),
            ("STRIPE_WEBHOOK_SECRET", "whsec_test_123"),
            ("TWILIO_ACCOUNT_SID", "AC123"),
            ("TWILIO_AUTH_TOKEN", "twilio_secret"),
            ("TWILIO_FROM_NUMBER", "+61400000000"),
            ("RESEND_API_KEY", "re_test_123"),
            ("TURNSTILE_SITE_KEY", "1x00000000000000000000AA"),
            ("TURNSTILE_SECRET_KEY", "1x0000000000000000000000000000000AA"),
        ])
        .with_routing(|routing, _| {
            routing
                .web(app::http::handlers::admin::routes)
                .routes(app::http::handlers::mcp::routes);
        })
        .create()
}

async fn setup_admin_token() -> laravel::Result<String> {
    let admin = User::factory().admin().create().await?;
    let (_, plain) = McpToken::issue(&admin, "Claude Code", None).await?;
    Ok(plain)
}

async fn rpc(app: &Application, token: &str, method: &str, params: Value) -> TestResponse {
    app.post("/mcp/ferguson")
        .token(token)
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params
        }))
        .await
}

async fn call_tool(app: &Application, token: &str, name: &str, arguments: Value) -> Value {
    let resp = rpc(
        app,
        token,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
    .await;
    resp.assert_ok();
    let body = resp.json();
    let result = body["result"].clone();
    assert_ne!(
        result["isError"],
        json!(true),
        "tool {name} returned unexpected error: {result}"
    );
    result["structuredContent"].clone()
}

#[laravel::test(app = configured_mcp_app)]
async fn mcp_exposes_56_tools_3_resources_and_3_prompts(app: Application) -> laravel::Result<()> {
    let token = setup_admin_token().await?;

    // Initialize
    let init = rpc(
        &app,
        &token,
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test-client", "version": "1.0.0" }
        }),
    )
    .await;
    init.assert_ok();
    let init_json = init.json();
    assert_eq!(init_json["result"]["serverInfo"]["name"], "Ferguson Livestock");
    let instructions = init_json["result"]["instructions"].as_str().unwrap_or("");
    assert!(instructions.contains("Ferguson Livestock"));
    assert!(instructions.contains("enable-early-access-tool"));

    // Tools list: exact 56 tools
    let tools_resp = rpc(&app, &token, "tools/list", json!({})).await;
    tools_resp.assert_ok();
    let tools = tools_resp.json()["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone();
    assert_eq!(tools.len(), 56);

    let names: BTreeSet<String> = tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
    let expected: BTreeSet<String> = [
        // Overview (1)
        "get-overview",
        // Drops & Products (19)
        "list-drops",
        "get-drop",
        "create-drop",
        "update-drop",
        "duplicate-drop",
        "run-drop-preflight",
        "prepare-publish-drop",
        "publish-drop",
        "unpublish-drop",
        "close-drop-now",
        "prepare-delete-drop",
        "delete-drop",
        "enable-early-access",
        "disable-early-access",
        "set-drop-item",
        "remove-drop-item",
        "list-products",
        "create-product",
        "update-product",
        // Orders (11)
        "list-orders",
        "get-order",
        "get-delivery-run",
        "mark-order-fulfilled",
        "record-cash-order",
        "mark-cash-received",
        "cancel-cash-order",
        "give-free-items",
        "remove-free-item",
        "prepare-order-texts",
        "send-order-texts",
        // Broadcasts (12)
        "list-broadcasts",
        "get-broadcast",
        "count-audience",
        "draft-broadcast",
        "draft-drop-announcement",
        "update-broadcast",
        "send-broadcast-test",
        "preview-broadcast",
        "schedule-broadcast",
        "unschedule-broadcast",
        "send-broadcast-now",
        "delete-broadcast",
        // Conversations (5)
        "list-conversations",
        "get-conversation",
        "prepare-reply",
        "send-reply",
        "update-conversation",
        // Subscribers (3)
        "get-subscriber-stats",
        "list-subscribers",
        "opt-out-subscriber",
        // Stripe (5)
        "list-stripe-events",
        "get-stripe-event",
        "retry-stripe-event",
        "list-stripe-prices",
        "check-stripe-setup",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(names, expected);

    // Resources list (3) and read all 3
    let live_drop = Drop::factory().live().create().await?;
    let res_list = rpc(&app, &token, "resources/list", json!({})).await;
    res_list.assert_ok();
    let resources = res_list.json()["result"]["resources"]
        .as_array()
        .expect("resources array")
        .clone();
    assert_eq!(resources.len(), 3);

    for uri in [
        "ferguson://business-rules",
        "ferguson://current-drop",
        "ferguson://sms-rules",
    ] {
        let read_resp = rpc(&app, &token, "resources/read", json!({ "uri": uri })).await;
        read_resp.assert_ok();
        let text = read_resp.json()["result"]["contents"][0]["text"]
            .as_str()
            .expect("resource text")
            .to_owned();
        assert!(!text.is_empty());
        if uri == "ferguson://current-drop" {
            let parsed: Value = serde_json::from_str(&text)?;
            assert_eq!(parsed["id"], live_drop.id);
        }
    }

    // Prompts list (3) and get all 3
    let prompts_resp = rpc(&app, &token, "prompts/list", json!({})).await;
    prompts_resp.assert_ok();
    let prompts = prompts_resp.json()["result"]["prompts"]
        .as_array()
        .expect("prompts array")
        .clone();
    assert_eq!(prompts.len(), 3);

    for (name, args) in [
        ("new-drop-setup", json!({ "notes": "10 boxes for November" })),
        ("plan-broadcast", json!({ "topic": "reminder before closing" })),
        ("draft-reply", json!({ "phone": "0412 345 678" })),
    ] {
        let got = rpc(&app, &token, "prompts/get", json!({ "name": name, "arguments": args })).await;
        got.assert_ok();
        let text = got.json()["result"]["messages"][0]["content"]["text"]
            .as_str()
            .expect("prompt text")
            .to_owned();
        assert!(!text.is_empty());
    }

    Ok(())
}

#[laravel::test(app = configured_mcp_app)]
async fn overview_drops_and_products_tools_work_end_to_end(app: Application) -> laravel::Result<()> {
    let stripe = Arc::new(FakePaymentGateway::new());
    stripe.register_price(Price {
        id: "price_5kg".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(16_000),
        product_name: Some("5kg Beef Box".to_owned()),
    });
    stripe.register_price(Price {
        id: "price_del".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(1_500),
        product_name: Some("Ballarat Delivery".to_owned()),
    });
    stripe.set_endpoints(vec![WebhookEndpoint {
        url: "https://fergusonlivestock.com.au/api/webhooks/stripe".to_owned(),
        enabled: true,
        events: StripeWebhookEvents::REQUIRED.iter().map(|e| (*e).to_owned()).collect(),
    }]);
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);

    let token = setup_admin_token().await?;

    // Create & update products
    let created_box = call_tool(
        &app,
        &token,
        "create-product",
        json!({
            "slug": "5kg-beef-box",
            "type": "box",
            "name": "5kg Beef Box",
            "description": "Murray Grey mixed cuts",
            "box_weight_kg": 5,
            "box_best_for": "Couples",
            "box_freezer_guidance": "Half a shelf",
            "box_contents": ["Scotch fillet", "Sausages"]
        }),
    )
    .await;
    let box_id = created_box["product_id"].as_i64().expect("box product id");

    let created_del = call_tool(
        &app,
        &token,
        "create-product",
        json!({
            "slug": "delivery",
            "type": "delivery",
            "name": "Delivery",
            "description": "Flat-rate delivery"
        }),
    )
    .await;
    let del_id = created_del["product_id"].as_i64().expect("delivery product id");

    let updated_box = call_tool(
        &app,
        &token,
        "update-product",
        json!({ "product_id": box_id, "name": "5kg Murray Grey Box" }),
    )
    .await;
    assert_eq!(updated_box["updated"], true);
    assert_eq!(updated_box["product_id"], box_id);

    let products = call_tool(&app, &token, "list-products", json!({})).await;
    assert_eq!(products["products"].as_array().unwrap().len(), 2);
    assert!(
        products["products"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "5kg Murray Grey Box")
    );

    // Create & update drop + set-drop-item
    let opens_at = laravel::now()
        .plus(7.days())
        .in_tz("Australia/Melbourne")?
        .format("%Y-%m-%dT%H:%M:%S");
    let delivery_day = laravel::now()
        .plus(14.days())
        .in_tz("Australia/Melbourne")?
        .format("%Y-%m-%d");
    let created_drop = call_tool(
        &app,
        &token,
        "create-drop",
        json!({
            "name": "November Drop",
            "opens_at": opens_at,
            "delivery_days": [delivery_day],
            "announce_date": true,
            "items": [
                { "product_id": box_id, "stripe_price_id": "price_5kg", "quantity": 8 },
                { "product_id": del_id, "stripe_price_id": "price_del" }
            ]
        }),
    )
    .await;
    let drop_id = created_drop["drop"]["id"].as_i64().expect("drop id");

    call_tool(
        &app,
        &token,
        "update-drop",
        json!({ "drop_id": drop_id, "name": "November Spring Drop" }),
    )
    .await;

    call_tool(
        &app,
        &token,
        "set-drop-item",
        json!({ "drop_id": drop_id, "product_id": box_id, "quantity": 10 }),
    )
    .await;

    let fetched = call_tool(&app, &token, "get-drop", json!({ "drop_id": drop_id })).await;
    assert_eq!(fetched["name"], "November Spring Drop");
    assert_eq!(fetched["items"].as_array().unwrap().len(), 2);

    // Overview snapshot
    let overview = call_tool(&app, &token, "get-overview", json!({})).await;
    assert!(overview["subscribers"].is_object());
    assert!(overview["stripe_events"].is_object());

    // Early access & preflight
    let ea = call_tool(&app, &token, "enable-early-access", json!({ "drop_id": drop_id })).await;
    assert!(ea["drop"]["early_access"]["url"].as_str().is_some());
    call_tool(&app, &token, "disable-early-access", json!({ "drop_id": drop_id })).await;

    let preflight = call_tool(&app, &token, "run-drop-preflight", json!({ "drop_id": drop_id })).await;
    assert!(preflight["checked_at"].is_string());
    assert!(preflight["problems"].is_array());

    // Publish -> unpublish -> duplicate -> close -> delete duplicate
    let prep_pub = call_tool(
        &app,
        &token,
        "prepare-publish-drop",
        json!({ "drop_id": drop_id, "ignore_preflight_problems": true }),
    )
    .await;
    assert_eq!(prep_pub["can_publish"], true);
    let pub_token = prep_pub["confirmation_token"].as_str().unwrap().to_owned();
    call_tool(
        &app,
        &token,
        "publish-drop",
        json!({
            "drop_id": drop_id,
            "confirmation_token": pub_token,
            "ignore_preflight_problems": true
        }),
    )
    .await;

    let dup = call_tool(&app, &token, "duplicate-drop", json!({ "drop_id": drop_id })).await;
    let dup_id = dup["drop"]["id"].as_i64().expect("duplicate drop id");

    call_tool(
        &app,
        &token,
        "remove-drop-item",
        json!({ "drop_id": dup_id, "product_id": del_id }),
    )
    .await;

    let prep_del = call_tool(&app, &token, "prepare-delete-drop", json!({ "drop_id": dup_id })).await;
    assert_eq!(prep_del["can_delete"], true);
    let del_token = prep_del["confirmation_token"].as_str().unwrap().to_owned();
    call_tool(
        &app,
        &token,
        "delete-drop",
        json!({ "drop_id": dup_id, "confirmation_token": del_token }),
    )
    .await;

    call_tool(&app, &token, "unpublish-drop", json!({ "drop_id": drop_id })).await;

    // Make live and close now
    let mut drop_model = Drop::find_or_fail(drop_id).await?;
    update!(drop_model {
        opens_at: laravel::now().minus(laravel::time::ToSpan::hours(1)),
        published_at: Some(laravel::now().minus(laravel::time::ToSpan::hours(2)).timestamp()),
    })
    .await?;
    let closed = call_tool(&app, &token, "close-drop-now", json!({ "drop_id": drop_id })).await;
    assert_eq!(closed["drop"]["status"], "closed");

    let listed = call_tool(&app, &token, "list-drops", json!({ "status": "closed", "limit": 10 })).await;
    assert_eq!(listed["drops"].as_array().unwrap().len(), 1);

    Ok(())
}

#[laravel::test(app = configured_mcp_app)]
async fn orders_cash_free_items_delivery_run_and_order_texts_tools_work(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-10-15T12:00:00+11:00".parse::<Timestamp>()?);
    let _queue = queue::fake();
    let workflows = workflow::fake();
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);

    let token = setup_admin_token().await?;

    let drop = Drop::factory()
        .live()
        .state(|d, _| d.delivery_days(Json(vec!["2026-10-17".to_owned()])))
        .create()
        .await?;
    let beef_box = Product::factory().beef_box(5).create().await?;
    let extra = Product::factory().extra().create().await?;
    let delivery = Product::factory().delivery().create().await?;

    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &beef_box)
        .state(|d, _| d.price(16_000).quantity(Some(10)).available(Some(10)))
        .create()
        .await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &extra)
        .state(|d, _| d.price(1_200).quantity(Some(10)).available(Some(10)))
        .create()
        .await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &delivery)
        .without_stock()
        .state(|d, _| d.price(1_500))
        .create()
        .await?;

    // Record cash order (unpaid -> cash owed), mark received, fulfill
    let cash = call_tool(
        &app,
        &token,
        "record-cash-order",
        json!({
            "drop_id": drop.id,
            "items": [{ "product_id": beef_box.id, "quantity": 1 }],
            "delivery_method": "delivery",
            "delivery_day": "2026-10-17",
            "customer_name": "Uncle Bob",
            "phone": "0412 345 678",
            "street": "10 Main St",
            "suburb": "Ballarat",
            "postcode": "3350"
        }),
    )
    .await;
    let cash_ref = cash["order"]["reference"].as_str().unwrap().to_owned();

    let received = call_tool(&app, &token, "mark-cash-received", json!({ "order": cash_ref })).await;
    assert_eq!(received["order"]["status"], "paid");

    // Second cash order -> cancel
    let cash2 = call_tool(
        &app,
        &token,
        "record-cash-order",
        json!({
            "drop_id": drop.id,
            "items": [{ "product_id": beef_box.id, "quantity": 1 }],
            "delivery_method": "pickup",
            "customer_name": "Aunt Sue"
        }),
    )
    .await;
    let cash2_ref = cash2["order"]["reference"].as_str().unwrap().to_owned();
    let cancelled = call_tool(&app, &token, "cancel-cash-order", json!({ "order": cash2_ref })).await;
    assert_eq!(cancelled["order"]["status"], "expired");

    // Free items & remove free item
    let given = call_tool(
        &app,
        &token,
        "give-free-items",
        json!({
            "order": cash_ref,
            "items": [{ "product_id": extra.id, "quantity": 1 }]
        }),
    )
    .await;
    assert!(given["order"]["items"].as_str().is_some());
    let with_free = call_tool(&app, &token, "get-order", json!({ "order": cash_ref })).await;
    assert!(with_free["lines"].as_array().unwrap().len() >= 2);
    call_tool(
        &app,
        &token,
        "remove-free-item",
        json!({ "order": cash_ref, "product_id": extra.id }),
    )
    .await;

    // List, get, delivery run, fulfill
    let list = call_tool(
        &app,
        &token,
        "list-orders",
        json!({ "drop_id": drop.id, "status": "paid" }),
    )
    .await;
    assert_eq!(list["orders"].as_array().unwrap().len(), 1);

    let got = call_tool(&app, &token, "get-order", json!({ "order": cash_ref })).await;
    assert_eq!(got["customer"], "Uncle Bob");

    let run = call_tool(
        &app,
        &token,
        "get-delivery-run",
        json!({ "drop_id": drop.id, "format": "csv" }),
    )
    .await;
    assert!(run["csv"].as_str().unwrap().contains("Uncle Bob"));

    let fulfilled = call_tool(&app, &token, "mark-order-fulfilled", json!({ "order": cash_ref })).await;
    assert_eq!(fulfilled["order"]["status"], "fulfilled");

    // Paid Stripe order eligible for order confirmation texts
    let paid_order = Order::factory()
        .paid()
        .for_(Order::drop, &drop)
        .state(|o, _| {
            o.delivery_method(DeliveryMethod::Pickup)
                .customer_name(Some("Sam Buyer".to_owned()))
                .phone(Some("+61412999888".to_owned()))
                .status(OrderStatus::Paid)
        })
        .create()
        .await?;

    let prep_texts = call_tool(&app, &token, "prepare-order-texts", json!({ "drop_id": drop.id })).await;
    assert_eq!(prep_texts["people"], 1);
    let texts_token = prep_texts["confirmation_token"].as_str().unwrap().to_owned();

    let sent_texts = call_tool(
        &app,
        &token,
        "send-order-texts",
        json!({ "drop_id": drop.id, "confirmation_token": texts_token }),
    )
    .await;
    assert_eq!(sent_texts["queued"], 1);
    workflows.assert_started::<OrderConfirmationTextWorkflow>();
    let _ = paid_order;

    Ok(())
}

#[laravel::test(app = configured_mcp_app)]
async fn broadcasts_conversations_subscribers_and_stripe_tools_work(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-10-15T12:00:00+11:00".parse::<Timestamp>()?);
    let queue = queue::fake();
    let workflows = workflow::fake();
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);

    let stripe = Arc::new(FakePaymentGateway::new());
    stripe.register_price(Price {
        id: "price_active".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(16_000),
        product_name: Some("5kg Beef Box".to_owned()),
    });
    stripe.set_endpoints(vec![WebhookEndpoint {
        url: "https://fergusonlivestock.com.au/api/webhooks/stripe".to_owned(),
        enabled: true,
        events: StripeWebhookEvents::REQUIRED.iter().map(|e| (*e).to_owned()).collect(),
    }]);
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);

    let token = setup_admin_token().await?;

    // Subscribers & Audience
    let sub1 = Subscriber::factory()
        .state(|s, _| {
            s.first_name(Some("Kate".to_owned()))
                .phone("+61412111222")
                .postcode(Some("3350".to_owned()))
        })
        .create()
        .await?;
    let sub2 = Subscriber::factory()
        .state(|s, _| {
            s.first_name(Some("Liam".to_owned()))
                .phone("+61412333444")
                .postcode(Some("3351".to_owned()))
        })
        .create()
        .await?;

    let stats = call_tool(&app, &token, "get-subscriber-stats", json!({})).await;
    assert_eq!(stats["subscribed"], 2);

    let sub_list = call_tool(&app, &token, "list-subscribers", json!({ "postcode": "3350" })).await;
    assert_eq!(sub_list["subscribers"].as_array().unwrap().len(), 1);

    let audience = call_tool(&app, &token, "count-audience", json!({ "postcodes": ["3350"] })).await;
    assert_eq!(audience["recipients"], 1);

    // Broadcast tools
    let drop = Drop::factory().announced().create().await?;
    let ann = call_tool(&app, &token, "draft-drop-announcement", json!({ "drop_id": drop.id })).await;
    let ann_id = ann["broadcast"]["id"].as_i64().unwrap();

    let draft = call_tool(
        &app,
        &token,
        "draft-broadcast",
        json!({ "body": "Fresh beef boxes open tomorrow!", "postcodes": ["3350"] }),
    )
    .await;
    let b_id = draft["broadcast"]["id"].as_i64().unwrap();

    call_tool(
        &app,
        &token,
        "update-broadcast",
        json!({ "broadcast_id": b_id, "body": "Fresh beef boxes open Saturday morning!" }),
    )
    .await;

    let test_send = call_tool(&app, &token, "send-broadcast-test", json!({ "broadcast_id": b_id })).await;
    assert_eq!(test_send["sent_to"], "0412 000 999");

    // Preview & schedule & unschedule
    let send_at = laravel::now()
        .plus(30.minutes())
        .in_tz("Australia/Melbourne")?
        .format("%Y-%m-%dT%H:%M:%S");
    let prev_sched = call_tool(
        &app,
        &token,
        "preview-broadcast",
        json!({
            "broadcast_id": b_id,
            "send_at": send_at,
            "acknowledge_quiet_hours": true
        }),
    )
    .await;
    let sched_token = prev_sched["schedule"]["confirmation_token"]
        .as_str()
        .unwrap()
        .to_owned();
    call_tool(
        &app,
        &token,
        "schedule-broadcast",
        json!({
            "broadcast_id": b_id,
            "send_at": send_at,
            "confirmation_token": sched_token,
            "acknowledge_quiet_hours": true
        }),
    )
    .await;
    workflows.assert_started::<ScheduledBroadcastWorkflow>();

    let unsched = call_tool(&app, &token, "unschedule-broadcast", json!({ "broadcast_id": b_id })).await;
    assert_eq!(unsched["broadcast"]["status"], "draft");

    // Preview with send_at -> send_now.confirmation_token works for send-broadcast-now
    let prev_now = call_tool(
        &app,
        &token,
        "preview-broadcast",
        json!({
            "broadcast_id": b_id,
            "send_at": send_at,
            "acknowledge_quiet_hours": true
        }),
    )
    .await;
    let now_token = prev_now["send_now"]["confirmation_token"].as_str().unwrap().to_owned();
    let sent_now = call_tool(
        &app,
        &token,
        "send-broadcast-now",
        json!({
            "broadcast_id": b_id,
            "confirmation_token": now_token,
            "acknowledge_quiet_hours": true
        }),
    )
    .await;
    assert_eq!(sent_now["broadcast"]["status"], "sending");

    let b_list = call_tool(&app, &token, "list-broadcasts", json!({})).await;
    assert_eq!(b_list["broadcasts"].as_array().unwrap().len(), 2);

    let b_got = call_tool(&app, &token, "get-broadcast", json!({ "broadcast_id": b_id })).await;
    assert_eq!(b_got["id"], b_id);

    call_tool(&app, &token, "delete-broadcast", json!({ "broadcast_id": ann_id })).await;

    // Conversations
    let sub1_id = sub1.id;
    SmsMessage::factory()
        .inbound("+61412111222")
        .state(move |m, _| m.subscriber_id(Some(sub1_id)).body("What time does pickup start?"))
        .create()
        .await?;

    let convs = call_tool(&app, &token, "list-conversations", json!({ "filter": "needs_reply" })).await;
    assert_eq!(convs["conversations"].as_array().unwrap().len(), 1);

    let thread = call_tool(
        &app,
        &token,
        "get-conversation",
        json!({ "phone": "0412 111 222", "mark_read": true }),
    )
    .await;
    let messages = thread["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages.iter().any(|m| m["body"] == "What time does pickup start?"));

    let prep_reply = call_tool(
        &app,
        &token,
        "prepare-reply",
        json!({ "phone": "0412 111 222", "body": "Pickup starts at 10am Saturday!" }),
    )
    .await;
    let reply_token = prep_reply["confirmation_token"].as_str().unwrap().to_owned();

    let sent_reply = call_tool(
        &app,
        &token,
        "send-reply",
        json!({
            "phone": "0412 111 222",
            "body": "Pickup starts at 10am Saturday!",
            "confirmation_token": reply_token
        }),
    )
    .await;
    assert!(sent_reply["message"]["id"].is_i64());

    call_tool(
        &app,
        &token,
        "update-conversation",
        json!({ "phone": "0412 111 222", "action": "done" }),
    )
    .await;

    // Opt-out subscriber
    let opted_out = call_tool(&app, &token, "opt-out-subscriber", json!({ "subscriber_id": sub2.id })).await;
    assert_eq!(opted_out["subscriber"]["subscribed"], false);

    // Stripe tools
    let evt = StripeEvent::factory()
        .state(|e, _| {
            e.id("evt_failing_1")
                .event_type("checkout.session.completed")
                .last_error(Some("boom".to_owned()))
                .attempts(1)
        })
        .create()
        .await?;

    let evts = call_tool(&app, &token, "list-stripe-events", json!({ "state": "failing" })).await;
    assert_eq!(evts["events"].as_array().unwrap().len(), 1);

    let got_evt = call_tool(&app, &token, "get-stripe-event", json!({ "event_id": evt.id })).await;
    assert_eq!(got_evt["id"], "evt_failing_1");

    let retried = call_tool(&app, &token, "retry-stripe-event", json!({ "event_id": evt.id })).await;
    assert_eq!(retried["queued"], true);
    queue.assert_pushed::<ProcessStripeEvent>();

    let prices = call_tool(&app, &token, "list-stripe-prices", json!({})).await;
    assert_eq!(prices["prices"].as_array().unwrap().len(), 1);

    let setup = call_tool(&app, &token, "check-stripe-setup", json!({})).await;
    assert_eq!(setup["webhook_ok"], true);

    Ok(())
}
