use app::http::handlers::{customer_orders, pages};
use app::http::middleware::prevent_indexing::prevent_indexing;
use app::mail::delivery_night_changed::DeliveryNightChanged;
use app::mail::new_feedback::NewFeedbackNotification;
use app::mail::order_confirmation::OrderConfirmation;
use app::models::{DeliveryMethod, Drop, DropItem, Order, OrderFeedback, OrderItem, Product, SmsMessage};
use app::seeders;
use laravel::db::Json;
use laravel::mail;
use laravel::model::create;
use laravel::routing::Router;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

const SITE_URL: &str = "https://fergusonlivestock.com.au";

fn register_order_portal_routes(route: &mut Router) {
    route.middleware(prevent_indexing).group(|route| {
        route.get("/", pages::home);
        route.get("/farm", pages::farm);
        route.get("/orders/{order:access_token}", customer_orders::show);
        route.post("/orders/{order:access_token}/night", customer_orders::change_night);
        route.post("/orders/{order:access_token}/email", customer_orders::resend_email);
        route.post("/orders/{order:access_token}/feedback", customer_orders::leave_feedback);
        route.post(
            "/orders/{order:access_token}/arrived",
            customer_orders::announce_arrival,
        );
    });
}

fn portal_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_URL", SITE_URL),
            ("SHOP_URL", SITE_URL),
            ("SHOP_ADMIN_EMAIL", "daniel@fergusonlivestock.com.au"),
        ])
        .with_routing(|routing, _| {
            routing
                .web(register_order_portal_routes)
                .web(app::http::handlers::admin::routes);
        })
        .create()
}

async fn seed_placed_delivery_order() -> laravel::Result<(Drop, Order)> {
    seeders::products().await?;
    let box_product = Product::first_where(Product::slug.eq("beef-box-5kg"))
        .await?
        .expect("5kg box seeded");

    let first_night = laravel::now().in_tz("Australia/Melbourne")?.plus(5.days());
    let second_night = laravel::now().in_tz("Australia/Melbourne")?.plus(6.days());
    let day_1 = first_night.format("%Y-%m-%d");
    let day_2 = second_night.format("%Y-%m-%d");

    let drop = Drop::factory()
        .live()
        .state(move |d, _| d.delivery_days(Json(vec![day_1.clone(), day_2.clone()])))
        .create()
        .await?;

    let drop_id = drop.id;
    let drop_item = create!(DropItem {
        drop: &drop,
        product: &box_product,
        price: 16_000_i32,
        stripe_price_id: "price_order_portal_test_1",
        quantity: Some(10_i32),
        available: Some(10_i32),
    })
    .await?;

    let sms = SmsMessage::factory().create().await?;
    let sms_id = sms.id;

    let delivery_date = first_night.date();
    let order = Order::factory()
        .paid()
        .delivery(Some(delivery_date))
        .state(move |o, _| {
            o.drop_id(drop_id)
                .email(Some("jane@example.com".to_owned()))
                .customer_name(Some("Jane Doe".to_owned()))
                .phone(Some("+61412345678".to_owned()))
                .confirmation_sms_message_id(Some(sms_id))
                .total(16_000_i32)
        })
        .create()
        .await?;

    create!(OrderItem {
        order: &order,
        drop_item: &drop_item,
        product: &box_product,
        quantity: 1_i32,
        unit_price: 16_000_i32,
        stock_units: 1_i32,
    })
    .await?;

    Ok((drop, order))
}

#[laravel::test(app = portal_app)]
async fn customer_order_portal_renders_no_store_noindex_and_also_in_text(app: Application) -> laravel::Result<()> {
    let (drop, order) = seed_placed_delivery_order().await?;
    let drop_id = drop.id;
    let sms_id = order.confirmation_sms_message_id;

    // Sibling placed order covered by same confirmation SMS & email shows under "Your other orders"
    let sibling = Order::factory()
        .paid()
        .state(move |o, _| {
            o.drop_id(drop_id)
                .email(Some("jane@example.com".to_owned()))
                .phone(Some("+61412345678".to_owned()))
                .confirmation_sms_message_id(sms_id)
        })
        .create()
        .await?;

    let response = app.get(order.page_path()).await;
    response.assert_ok();
    response.assert_header("cache-control", "private, no-store");
    response.assert_header("x-robots-tag", "noindex, nofollow");
    response
        .assert_head()
        .title(&format!("Your order {} | Ferguson Livestock", order.reference()))
        .meta("description", "Your Ferguson Livestock order.")
        .meta("robots", "noindex, nofollow")
        .meta("referrer", "strict-origin");
    response.assert_see("<meta name=\"referrer\" content=\"strict-origin\">");
    response.assert_see(&order.reference());
    response.assert_see(&sibling.reference());
    response.assert_see("5kg Beef Box");

    // Malformed or pending tokens return 404
    app.get("/orders/too-short").await.assert_not_found();

    let pending = Order::factory().state(move |o, _| o.drop_id(drop_id)).create().await?;
    app.get(pending.page_path()).await.assert_not_found();

    Ok(())
}

#[laravel::test(app = portal_app)]
async fn customer_can_change_night_resend_email_and_leave_feedback(app: Application) -> laravel::Result<()> {
    let fake_mail = mail::fake();
    let (drop, order) = seed_placed_delivery_order().await?;
    let second_night = drop.delivery_days.0[1].clone();

    // Change delivery night
    let night_res = app
        .post(format!("{}/night", order.page_path()))
        .header("sec-fetch-site", "same-origin")
        .form([("night", second_night.as_str())])
        .await;
    night_res.assert_redirect_to(format!("{}#delivery", order.page_path()));
    fake_mail.assert_queued_times::<DeliveryNightChanged>(1);

    // Resend email
    let email_res = app
        .post(format!("{}/email", order.page_path()))
        .header("sec-fetch-site", "same-origin")
        .await;
    email_res.assert_redirect_to(format!("{}#email", order.page_path()));
    fake_mail.assert_queued_times::<OrderConfirmation>(1);

    // Leave feedback validation failure -> redirects to #feedback
    let bad_fb = app
        .post(format!("{}/feedback", order.page_path()))
        .header("sec-fetch-site", "same-origin")
        .form([("rating", "9"), ("comment", "Too high")])
        .await;
    bad_fb.assert_redirect_to(format!("{}#feedback", order.page_path()));

    // Valid new feedback
    let good_fb = app
        .post(format!("{}/feedback", order.page_path()))
        .header("sec-fetch-site", "same-origin")
        .form([("rating", "5"), ("comment", "Lovely beef!")])
        .await;
    good_fb.assert_redirect_to(format!("{}#feedback", order.page_path()));
    fake_mail.assert_queued_times::<NewFeedbackNotification>(1);

    let saved = OrderFeedback::first_where(OrderFeedback::order_id.eq(order.id))
        .await?
        .expect("feedback saved");
    assert_eq!(saved.rating, 5);
    assert_eq!(saved.comment.as_deref(), Some("Lovely beef!"));

    // Updating existing feedback does NOT re-send notification email
    let update_fb = app
        .post(format!("{}/feedback", order.page_path()))
        .header("sec-fetch-site", "same-origin")
        .form([("rating", "4"), ("comment", "Updated")])
        .await;
    update_fb.assert_redirect_to(format!("{}#feedback", order.page_path()));
    fake_mail.assert_queued_times::<NewFeedbackNotification>(1);

    // Pickup arrival flow on pickup day (today's date in Melbourne)
    let today = laravel::now()
        .timestamp()
        .in_tz("Australia/Melbourne")?
        .date()
        .format("%Y-%m-%d");
    let pickup_drop = Drop::factory()
        .live()
        .state(move |d, _| d.delivery_days(Json(vec![today.clone()])))
        .create()
        .await?;
    let pickup_drop_id = pickup_drop.id;
    let pickup_order = Order::factory()
        .paid()
        .state(move |o, _| o.drop_id(pickup_drop_id))
        .create()
        .await?;
    assert_eq!(pickup_order.delivery_method, DeliveryMethod::Pickup);

    let arrived_res = app
        .post(format!("{}/arrived", pickup_order.page_path()))
        .header("sec-fetch-site", "same-origin")
        .await;
    arrived_res.assert_redirect_to(format!("{}#arrival", pickup_order.page_path()));

    Ok(())
}
