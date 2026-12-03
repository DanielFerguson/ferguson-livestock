use std::path::Path;

use app::models::{Drop, DropItem, Order, OrderItem, OrderStatus, Product, ProductType, Subscriber};
use app::services::{CheckoutSession, CheckoutSessionStatus, Price, PriceCheck, StripeWebhookEvents, WebhookEndpoint};
use app::support::ad_campaign::AdCampaign;
use app::support::australian_mobile;
use app::support::catalogue::{
    Catalogue, CatalogueBox, CatalogueEntry, escape_markdown_text, faqs_for, spreadsheet_cell_safe,
};
use app::support::customer_orders::CustomerOrders;
use app::support::delivery_run::DeliveryRun;
use app::support::drop_revenue::DropRevenue;
use app::support::meta::{MetaAdResults, MetaConversions, MetaEvents, MetaVisitor};
use app::support::money;
use app::support::responsive_images::ResponsiveImages;
use app::support::sms_text::{OptInKeywords, OptOutKeywords, QuietHours, SmsText, TwilioErrors};
use app::support::stock_label;
use app::support::structured_data::StructuredData;
use app::support::turnstile::Turnstile;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

#[laravel::test]
fn money_formats_whole_dollars_cents_commas_and_negatives() {
    assert_eq!(money::format(0), "$0");
    assert_eq!(money::format(16_000), "$160");
    assert_eq!(money::format(1_550), "$15.50");
    assert_eq!(money::format(125_000), "$1,250");
    assert_eq!(money::format(1_234_567), "$12,345.67");
    assert_eq!(money::format(-2_500), "-$25");
    assert_eq!(money::format(-95), "-$0.95");
    assert_eq!(money::per_kg(3_200), "$32/kg");
    assert_eq!(money::per_kg(3_250), "$32.50/kg");
}

#[laravel::test]
fn australian_mobile_normalizes_formats_and_extracts_search_digits() {
    assert_eq!(
        australian_mobile::to_e164("0412 345 678").as_deref(),
        Some("+61412345678")
    );
    assert_eq!(
        australian_mobile::to_e164("+61 412-345-678").as_deref(),
        Some("+61412345678")
    );
    assert_eq!(
        australian_mobile::to_e164("61 (412) 345.678").as_deref(),
        Some("+61412345678")
    );
    assert_eq!(australian_mobile::to_e164("03 5331 1234"), None);
    assert_eq!(australian_mobile::to_e164("041234567"), None);
    assert_eq!(australian_mobile::to_e164("not a phone"), None);

    assert_eq!(australian_mobile::format("+61412345678"), "0412 345 678");
    assert_eq!(australian_mobile::format("+14155550100"), "+14155550100");
    assert_eq!(australian_mobile::readable("0412345678"), "0412 345 678");
    assert_eq!(australian_mobile::readable("invalid"), "invalid");

    assert_eq!(australian_mobile::search_digits("0412 345").as_deref(), Some("412345"));
    assert_eq!(
        australian_mobile::search_digits("+61 412 345").as_deref(),
        Some("412345")
    );
    assert_eq!(australian_mobile::search_digits("0"), None);
    assert_eq!(australian_mobile::search_digits("abc"), None);
}

#[laravel::test]
fn ad_campaign_sanitizes_and_round_trips_through_cookie() {
    let campaign = AdCampaign::from_tags(
        Some("  Meta\n\r "),
        Some("Paid_Social"),
        Some("Spring Drop 2026 & Friends"),
    )
    .expect("valid campaign");

    assert_eq!(campaign.source, "meta");
    assert_eq!(campaign.medium.as_deref(), Some("paid_social"));
    assert_eq!(campaign.campaign.as_deref(), Some("Spring Drop 2026 & Friends"));

    let encoded = campaign.cookie_value();
    let decoded = AdCampaign::from_cookie_value(&encoded).expect("cookie should decode");
    assert_eq!(decoded, campaign);

    assert_eq!(AdCampaign::from_tags(Some("   "), None, None), None);

    let long_source = "A".repeat(150);
    let truncated = AdCampaign::from_tags(Some(&long_source), None, None).unwrap();
    assert_eq!(truncated.source.len(), 100);
}

#[laravel::test]
fn sms_text_tidies_and_counts_gsm_and_ucs2_segments() {
    let tidied = SmsText::tidy("  We’re open — “fresh” beef…\r\nSee you soon!\u{00A0} ");
    assert_eq!(tidied, "We're open - \"fresh\" beef...\nSee you soon!");

    let broadcast = SmsText::for_broadcast("Beef boxes are live.");
    assert_eq!(
        broadcast.text,
        "Ferguson Livestock: Beef boxes are live.\nReply STOP to opt out"
    );
    assert!(broadcast.is_gsm());
    assert_eq!(broadcast.segments(), 1);

    // Extension characters count as 2 septets in GSM-7.
    let with_euro = SmsText::new("Cost €50");
    assert!(with_euro.is_gsm());
    assert_eq!(with_euro.length(), 9);

    // GSM segment boundaries: 160 => 1, 161 => 2, 306 => 2, 307 => 3.
    assert_eq!(SmsText::new("a".repeat(160)).segments(), 1);
    assert_eq!(SmsText::new("a".repeat(161)).segments(), 2);
    assert_eq!(SmsText::new("a".repeat(306)).segments(), 2);
    assert_eq!(SmsText::new("a".repeat(307)).segments(), 3);

    // Emoji forces UCS-2 (UTF-16 code units, 70 / 67 boundaries).
    let with_emoji = SmsText::new("Fresh beef 🥩");
    assert!(!with_emoji.is_gsm());
    assert_eq!(with_emoji.characters_outside_alphabet(), vec!["🥩"]);
    assert_eq!(with_emoji.length(), 13); // 11 BMP chars + 2 UTF-16 code units for 🥩
    assert_eq!(SmsText::new(format!("🥩{}", "a".repeat(68))).segments(), 1);
    assert_eq!(SmsText::new(format!("🥩{}", "a".repeat(69))).segments(), 2);
}

#[laravel::test]
fn quiet_hours_respects_melbourne_daytime_and_overnight_windows() -> laravel::Result<()> {
    // 2026-07-15 is winter in Melbourne (AEST = UTC+10).
    let morning_quiet: Timestamp = "2026-07-14T21:59:00Z".parse()?; // 07:59 AEST
    let morning_open: Timestamp = "2026-07-14T22:00:00Z".parse()?; // 08:00 AEST
    let evening_open: Timestamp = "2026-07-15T09:59:00Z".parse()?; // 19:59 AEST
    let evening_quiet: Timestamp = "2026-07-15T10:00:00Z".parse()?; // 20:00 AEST
    let next_morning: Timestamp = "2026-07-15T22:00:00Z".parse()?; // 08:00 next day AEST

    assert!(QuietHours::contains(morning_quiet));
    assert_eq!(QuietHours::next_sending_time(morning_quiet)?, morning_open);

    assert!(!QuietHours::contains(morning_open));
    assert_eq!(QuietHours::next_sending_time(morning_open)?, morning_open);

    assert!(!QuietHours::contains(evening_open));
    assert!(QuietHours::contains(evening_quiet));
    assert_eq!(QuietHours::next_sending_time(evening_quiet)?, next_morning);

    Ok(())
}

#[laravel::test]
fn opt_in_and_opt_out_keywords_handle_phrases_and_false_positives() {
    assert!(OptInKeywords::matches("START"));
    assert!(OptInKeywords::matches("  unstop! "));
    assert!(!OptInKeywords::matches("start again please"));

    assert!(OptOutKeywords::matches("STOP"));
    assert!(OptOutKeywords::matches("Stop."));
    assert!(OptOutKeywords::matches("unsubscribe"));
    assert!(OptOutKeywords::matches("Please remove me"));
    assert!(OptOutKeywords::matches("Don't text me"));
    assert!(OptOutKeywords::matches("Take me off this list"));

    // False-positive guards: NOT_STOPPING and >6-word conversational replies.
    assert!(!OptOutKeywords::matches("Don't stop sending beef!"));
    assert!(!OptOutKeywords::matches("Can I stop by the farm?"));
    assert!(!OptOutKeywords::matches(
        "I wanted to stop in on Saturday morning to collect my beef box please"
    ));

    assert_eq!(
        TwilioErrors::explain(Some(21610)).as_deref(),
        Some("They replied STOP to Twilio")
    );
    assert_eq!(
        TwilioErrors::explain(Some(99999)).as_deref(),
        Some("Twilio error 99999")
    );
    assert_eq!(TwilioErrors::explain(None), None);
}

#[laravel::test]
fn stock_label_matches_thresholds() {
    assert_eq!(stock_label::text(-1), "Sold out");
    assert_eq!(stock_label::text(0), "Sold out");
    assert_eq!(stock_label::text(1), "1 left");
    assert_eq!(stock_label::text(10), "10 left");
    assert_eq!(stock_label::text(11), "Available");
}

#[laravel::test]
fn price_check_and_webhook_events_flag_misconfigurations() {
    assert_eq!(PriceCheck::problems(None, 16_000).len(), 1);

    let good = Price {
        id: "price_123".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(16_000),
        product_name: Some("5kg Beef Box".to_owned()),
    };
    assert!(PriceCheck::problems(Some(&good), 16_000).is_empty());

    let bad = Price {
        id: "price_bad".to_owned(),
        active: false,
        price_type: "recurring".to_owned(),
        currency: "usd".to_owned(),
        unit_amount: Some(15_000),
        product_name: None,
    };
    assert_eq!(PriceCheck::problems(Some(&bad), 16_000).len(), 4);

    let valid_endpoint = WebhookEndpoint {
        url: "https://fergusonlivestock.com.au/api/webhooks/stripe".to_owned(),
        enabled: true,
        events: StripeWebhookEvents::REQUIRED.iter().map(|e| (*e).to_owned()).collect(),
    };
    assert!(StripeWebhookEvents::problems(&[valid_endpoint], "https://fergusonlivestock.com.au/").is_empty());

    let incomplete_endpoint = WebhookEndpoint {
        url: "https://fergusonlivestock.com.au/api/webhooks/stripe".to_owned(),
        enabled: true,
        events: vec!["checkout.session.completed".to_owned()],
    };
    let problems = StripeWebhookEvents::problems(&[incomplete_endpoint], "https://fergusonlivestock.com.au");
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("charge.refunded"));
}

#[laravel::test]
fn checkout_session_parses_stripe_payload() {
    let payload = json!({
        "id": "cs_test_abc",
        "status": "complete",
        "payment_status": "paid",
        "url": "https://checkout.stripe.com/pay/cs_test_abc",
        "metadata": { "order_id": "01JABCDEF" },
        "payment_intent": { "id": "pi_123" },
        "customer_details": {
            "name": "Alex Buyer",
            "email": "alex@example.com",
            "phone": "+61412345678"
        },
        "collected_information": {
            "shipping_details": {
                "address": {
                    "line1": "10 Main St",
                    "city": "Ballarat",
                    "state": "VIC",
                    "postal_code": "3350",
                    "country": "AU"
                }
            }
        }
    });

    let session = CheckoutSession::from_stripe(&payload);
    assert_eq!(session.id, "cs_test_abc");
    assert_eq!(session.status, CheckoutSessionStatus::Complete);
    assert!(session.is_paid());
    assert!(!session.is_awaiting_payment());
    assert_eq!(session.order_public_id.as_deref(), Some("01JABCDEF"));
    assert_eq!(session.payment_intent_id.as_deref(), Some("pi_123"));
    assert_eq!(session.customer_name.as_deref(), Some("Alex Buyer"));
    assert_eq!(
        session.shipping_address.as_ref().and_then(|a| a.city.as_deref()),
        Some("Ballarat")
    );
}

#[laravel::test]
fn spreadsheet_and_markdown_helpers_neutralize_special_characters() {
    assert_eq!(
        spreadsheet_cell_safe(Some("=SUM(A1:A2)")).as_deref(),
        Some("'=SUM(A1:A2)")
    );
    assert_eq!(
        spreadsheet_cell_safe(Some("+61412345678")).as_deref(),
        Some("'+61412345678")
    );
    assert_eq!(spreadsheet_cell_safe(Some("Alex")).as_deref(), Some("Alex"));
    assert_eq!(spreadsheet_cell_safe(None), None);

    let escaped = escape_markdown_text(Some("<b>*hello*</b>"));
    assert!(!escaped.contains('<'));
    assert!(!escaped.contains('*'));
}

#[laravel::test]
fn responsive_images_load_all_variants_from_manifest() -> laravel::Result<()> {
    let images = ResponsiveImages::from_manifest(Path::new(env!("CARGO_MANIFEST_DIR")))?;
    let hero = images.get("hero-cattle").expect("hero-cattle variant should exist");

    assert_eq!(hero.width, 960);
    assert!(hero.height > 0);
    assert!(hero.avif_srcset.contains(".avif"));
    assert!(hero.webp_srcset.contains(".webp"));
    assert!(hero.fallback.starts_with("/build/"));

    let portrait = images
        .get("family-portrait")
        .expect("family-portrait variant should exist");
    assert_eq!(portrait.width, 578);
    assert_eq!(portrait.height, 723);

    Ok(())
}

#[laravel::test]
fn faqs_format_catalogue_box_prices_and_delivery_fee() {
    let catalogue = Catalogue::new(vec![
        CatalogueEntry {
            slug: "beef-box-5kg".to_owned(),
            name: "5kg Beef Box".to_owned(),
            description: "5kg box".to_owned(),
            product_type: ProductType::Box,
            price: Some(16_000),
            box_details: Some(CatalogueBox {
                weight_kg: 5,
                contents: vec![],
                best_for: String::new(),
                freezer_guidance: String::new(),
                per_kg_price: Some(3_200),
            }),
        },
        CatalogueEntry {
            slug: "beef-box-10kg".to_owned(),
            name: "10kg Beef Box".to_owned(),
            description: "10kg box".to_owned(),
            product_type: ProductType::Box,
            price: Some(30_000),
            box_details: Some(CatalogueBox {
                weight_kg: 10,
                contents: vec![],
                best_for: String::new(),
                freezer_guidance: String::new(),
                per_kg_price: Some(3_000),
            }),
        },
        CatalogueEntry {
            slug: "delivery".to_owned(),
            name: "Local Delivery".to_owned(),
            description: "Delivery".to_owned(),
            product_type: ProductType::Delivery,
            price: Some(1_000),
            box_details: None,
        },
    ]);

    let faqs = faqs_for(&catalogue);
    assert_eq!(faqs.len(), 8);
    assert!(faqs[1].answer.contains("5kg beef boxes are $160 ($32/kg)"));
    assert!(faqs[1].answer.contains("10kg beef boxes are $300 ($30/kg)"));
    assert!(faqs[4].answer.contains("Delivery is $10 per order."));
}

#[laravel::test]
async fn delivery_run_drop_revenue_and_customer_orders_aggregate_correctly(_app: Application) -> laravel::Result<()> {
    let drop = Drop::factory().live().create().await?;
    let box_product = Product::factory().beef_box(5).create().await?;
    let delivery_product = Product::factory().delivery().create().await?;

    let box_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_product)
        .state(|d, _| d.price(16_000))
        .create()
        .await?;
    let delivery_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &delivery_product)
        .without_stock()
        .state(|d, _| d.price(1_500))
        .create()
        .await?;

    // Order 1: Paid delivery with same phone as Order 2.
    let order1 = Order::factory()
        .for_(Order::drop, &drop)
        .paid()
        .delivery(Some("2026-12-12".parse()?))
        .state(|o, _| {
            o.customer_name(Some("=Sam O’Brien".to_owned()))
                .phone(Some("+61412345678".to_owned()))
                .total(17_500_i32)
        })
        .create()
        .await?;
    create!(OrderItem {
        order: &order1,
        drop_item: &box_item,
        product: &box_product,
        quantity: 1,
        unit_price: 16_000,
    })
    .await?;
    create!(OrderItem {
        order: &order1,
        drop_item: &delivery_item,
        product: &delivery_product,
        quantity: 1,
        unit_price: 1_500,
    })
    .await?;

    // Order 2: Cash owed pickup matching Order 1 by phone (written in local 04 format).
    let order2 = Order::factory()
        .for_(Order::drop, &drop)
        .cash_owed()
        .state(|o, _| {
            o.customer_name(Some("Sam O'Brien".to_owned()))
                .phone(Some("0412 345 678".to_owned()))
                .total(16_000_i32)
        })
        .create()
        .await?;
    create!(OrderItem {
        order: &order2,
        drop_item: &box_item,
        product: &box_product,
        quantity: 1,
        unit_price: 16_000,
    })
    .await?;

    // Order 3: Pending at checkout.
    let _pending = Order::factory()
        .for_(Order::drop, &drop)
        .state(|o, _| o.status(OrderStatus::Pending).total(16_000_i32))
        .create()
        .await?;

    let revenue = DropRevenue::for_drop(&drop).await?;
    assert_eq!(revenue.orders, 2);
    assert_eq!(revenue.beef, 32_000);
    assert_eq!(revenue.delivery_fees, 1_500);
    assert_eq!(revenue.revenue, 33_500);
    assert_eq!(revenue.cash_owed, 16_000);
    assert_eq!(revenue.cash_orders, 1);
    assert_eq!(revenue.at_checkout, 16_000);
    assert_eq!(revenue.orders_at_checkout, 1);

    let run = DeliveryRun::for_drop(&drop).await?;
    assert_eq!(run.deliveries.len(), 1);
    assert_eq!(run.pickups.len(), 1);
    let csv = run.to_csv()?;
    assert!(csv.contains("'=Sam O’Brien"));
    assert!(csv.contains("0412 345 678"));
    assert!(csv.contains("$160"));

    let grouped = CustomerOrders::on_drop(drop.id).await?;
    let sam_orders = grouped.of(&order1);
    assert_eq!(sam_orders.len(), 2);
    assert_eq!(sam_orders[0].id, order1.id);
    assert_eq!(sam_orders[1].id, order2.id);

    Ok(())
}

#[laravel::test]
async fn meta_turnstile_and_structured_data_helpers_work(_app: Application) -> laravel::Result<()> {
    let sub = Subscriber::factory().create().await?;
    let visitor = MetaVisitor {
        ip: Some("203.0.113.5".to_owned()),
        user_agent: Some("TestAgent/1.0".to_owned()),
        fbp: Some("fb.1.123.456".to_owned()),
        fbc: None,
    };

    let lead = MetaEvents::lead(&sub, &visitor, "lead-1", "https://fergusonlivestock.com.au/thank-you");
    assert_eq!(lead["event_name"], "Lead");
    assert!(lead["user_data"]["ph"].as_str().is_some_and(|s| s.len() == 64));

    let drop = Drop::factory().live().create().await?;
    let ad_summary = MetaAdResults::for_drop(&drop).await?;
    assert_eq!(ad_summary.orders, 0);

    let http = client::fake().with("graph.facebook.com/*", json!({ "events_received": 1 }));
    MetaConversions::send(&lead).await?;
    http.assert_sent_count(1);

    // Turnstile is disabled when keys are blank, so passes returns true without hitting network.
    assert!(!Turnstile::is_enabled());
    assert!(Turnstile::passes(None, None).await);

    let home_ld = StructuredData::home("Home", "Murray Grey beef");
    assert_eq!(home_ld["@graph"][0]["@type"], "LocalBusiness");

    Ok(())
}
