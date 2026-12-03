use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use app::actions::drops::{self, SaveDropInput, SetDropItemInput};
use app::actions::orders::{self, CashAddressInput, RecordCashOrderInput};
use app::actions::preflight;
use app::actions::products::{self, SaveProductInput};
use app::checkout::start::{self as checkout_start, CheckoutRequest};
use app::config::shop;
use app::jobs::send_meta_event::SendMetaEvent;
use app::listeners::alert_admin_of_failed_job::notify_failed_job;
use app::listeners::warn_when_pushes_stop::warn_when_pushes_stop;
use app::mail::delivery_night_changed::DeliveryNightChanged;
use app::mail::drop_preflight_finished::DropPreflightFinishedMail;
use app::mail::in_house;
use app::mail::job_failed_alert::JobFailedAlertMail;
use app::mail::late_payment::LatePaymentNotification;
use app::mail::new_feedback::NewFeedbackNotification;
use app::mail::new_order::NewOrderNotification;
use app::mail::order_confirmation::OrderConfirmation;
use app::mail::pushes_stopped::PushesStoppedMail;
use app::models::{
    Bundle, DeliveryMethod, Drop, DropItem, DropStatus, Notification, Order, OrderFeedback, OrderItem, OrderStatus,
    PaymentMethod, PreflightReport, Product, ProductType, PushSubscription, ShippingAddress, User,
};
use app::services::web_push::PushNotificationFailed;
use app::services::{
    CheckoutSession, CheckoutSessionStatus, FakePaymentGateway, PaymentGateway, Price, StripeWebhookEvents,
    WebhookEndpoint,
};
use app::stock::ledger::{SetAsideOrder, StockLedger};
use app::support::errors::DomainError;
use app::support::turnstile::Turnstile;
use app::workflows::{CheckoutSettlementWorkflow, DropPreflightWorkflow, settled_token};
use laravel::db::sqlx::AssertSqlSafe;
use laravel::db::{self, Json};
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::{ToSpan, civil::Date};
use laravel::{mail, workflow};
use serde_json::json;

fn qty_map(pairs: &[(i64, i32)]) -> BTreeMap<i64, i32> {
    pairs.iter().copied().collect()
}

async fn make_order_for_mail(
    status: OrderStatus,
    delivery_method: DeliveryMethod,
    delivery_day: Option<&str>,
    customer_name: &str,
    amount_refunded: i32,
) -> laravel::Result<Order> {
    let drop = Drop::factory()
        .live()
        .state(|d, _| d.delivery_days(Json(vec!["2026-11-14".to_owned(), "2026-11-15".to_owned()])))
        .create()
        .await?;

    let box_prod = Product::factory()
        .beef_box(5)
        .state(|p, _| p.name("5kg Beef Box"))
        .create()
        .await?;
    let delivery_prod = Product::factory()
        .delivery()
        .state(|p, _| p.name("Delivery"))
        .create()
        .await?;

    let box_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_prod)
        .state(|d, _| d.price(16_000_i32).stripe_price_id("price_mail_box"))
        .create()
        .await?;
    let delivery_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &delivery_prod)
        .without_stock()
        .state(|d, _| d.price(1_500_i32).stripe_price_id("price_mail_del"))
        .create()
        .await?;

    let total = if delivery_method == DeliveryMethod::Delivery {
        17_500
    } else {
        16_000
    };

    let mut order = create!(Order {
        public_id: laravel::str::ulid(),
        drop: &drop,
        status,
        payment_method: PaymentMethod::Stripe,
        delivery_method,
        delivery_day: delivery_day.map(|s| s.parse::<Date>().unwrap()),
        customer_name: Some(customer_name.to_owned()),
        email: Some("buyer@example.test".to_owned()),
        phone: Some("+61400000002".to_owned()),
        shipping_address: if delivery_method == DeliveryMethod::Delivery {
            Some(ShippingAddress {
                line1: Some("1 Main St".to_owned()),
                line2: None,
                city: Some("Ballarat".to_owned()),
                state: Some("VIC".to_owned()),
                postal_code: Some("3350".to_owned()),
                country: Some("AU".to_owned()),
            })
        } else {
            None
        },
        total,
        amount_refunded,
        stripe_payment_intent_id: Some("pi_mail_1".to_owned()),
        paid_at: Some(laravel::now().timestamp()),
    })
    .await?;

    create!(OrderItem {
        order: &order,
        drop_item: &box_item,
        product: &box_prod,
        quantity: 1,
        unit_price: 16_000,
    })
    .await?;

    if delivery_method == DeliveryMethod::Delivery {
        create!(OrderItem {
            order: &order,
            drop_item: &delivery_item,
            product: &delivery_prod,
            quantity: 1,
            unit_price: 1_500,
        })
        .await?;
    }

    order.load((Order::drop, Order::items.with(OrderItem::product))).await?;

    Ok(order)
}

#[laravel::test]
async fn customer_and_farm_order_mailables_render_correctly_and_escape_html(_app: Application) -> laravel::Result<()> {
    // 1. Paid delivery OrderConfirmation + NewOrderNotification
    let paid = make_order_for_mail(
        OrderStatus::Paid,
        DeliveryMethod::Delivery,
        Some("2026-11-14"),
        "Sam Buyer",
        0,
    )
    .await?;
    let conf_email = mail::render(OrderConfirmation::for_order(paid.clone()).await?)?;
    assert_eq!(
        conf_email.subject(),
        format!("Your {} order {}", shop::NAME, paid.reference())
    );
    assert!(conf_email.reply_to().iter().any(|addr| addr.email() == shop::EMAIL));
    let conf_html = conf_email.html().expect("html body");
    assert!(conf_html.contains("Thanks, Sam!"));
    assert!(conf_html.contains("is paid and we’re getting it ready."));
    assert!(conf_html.contains("5kg Beef Box"));
    assert!(conf_html.contains("$160"));
    assert!(conf_html.contains("Delivery"));
    assert!(conf_html.contains("$175"));
    assert!(conf_html.contains("Saturday night, 14 November"));
    assert!(conf_html.contains("after 4pm"));
    assert!(conf_html.contains("1 Main St"));
    assert!(conf_html.contains("Ballarat 3350"));
    assert!(conf_html.contains(&paid.page_url()));

    let farm_email = mail::render(NewOrderNotification::for_order(paid.clone()).await?)?;
    assert_eq!(
        farm_email.subject(),
        format!("New order {}: Sam Buyer", paid.reference())
    );
    let farm_html = farm_email.html().expect("html body");
    assert!(farm_html.contains("Sam Buyer"));
    assert!(farm_html.contains("Saturday 14 November"));

    // 2. Processing, Fulfilled, Refunded in full, Either night, Pickup
    let processing = make_order_for_mail(
        OrderStatus::Processing,
        DeliveryMethod::Delivery,
        Some("2026-11-14"),
        "Sam Buyer",
        0,
    )
    .await?;
    assert!(
        mail::render(OrderConfirmation::for_order(processing).await?)?
            .html()
            .unwrap()
            .contains("is waiting for your bank payment to clear")
    );

    let fulfilled = make_order_for_mail(
        OrderStatus::Fulfilled,
        DeliveryMethod::Delivery,
        Some("2026-11-14"),
        "Sam Buyer",
        0,
    )
    .await?;
    let ful_html = mail::render(OrderConfirmation::for_order(fulfilled).await?)?
        .html()
        .unwrap()
        .to_owned();
    assert!(ful_html.contains("Thanks again for buying from us."));
    assert!(!ful_html.contains("We’ll text you closer to the time."));

    let refunded = make_order_for_mail(
        OrderStatus::Paid,
        DeliveryMethod::Delivery,
        Some("2026-11-14"),
        "Sam Buyer",
        17_500,
    )
    .await?;
    let ref_html = mail::render(OrderConfirmation::for_order(refunded).await?)?
        .html()
        .unwrap()
        .to_owned();
    assert!(ref_html.contains("has been refunded in full."));
    assert!(ref_html.contains("−$175"));
    assert!(!ref_html.contains("1 Main St"));

    let either = make_order_for_mail(OrderStatus::Paid, DeliveryMethod::Delivery, None, "Sam Buyer", 0).await?;
    assert!(
        mail::render(OrderConfirmation::for_order(either).await?)?
            .html()
            .unwrap()
            .contains("Saturday or Sunday night")
    );

    let pickup = make_order_for_mail(OrderStatus::Paid, DeliveryMethod::Pickup, None, "Sam Buyer", 0).await?;
    let pickup_html = mail::render(OrderConfirmation::for_order(pickup).await?)?
        .html()
        .unwrap()
        .to_owned();
    assert!(pickup_html.contains("from 306 Snake Valley-Chepstowe Rd, Snake Valley, Saturday or Sunday, 10am to 4pm"));
    assert!(pickup_html.contains("/farm\">open in Google Maps</a>"));

    // 3. XSS / Markdown safety
    let xss = make_order_for_mail(
        OrderStatus::Paid,
        DeliveryMethod::Delivery,
        Some("2026-11-14"),
        "<b onclick=\"x()\">Sam</b> [phish](https://phish.test/x)",
        0,
    )
    .await?;
    for rendered in [
        mail::render(OrderConfirmation::for_order(xss.clone()).await?)?,
        mail::render(NewOrderNotification::for_order(xss).await?)?,
    ] {
        let html = rendered.html().unwrap();
        assert!(html.contains("&lt;b"));
        assert!(!html.contains("<b onclick"));
        assert!(!html.contains("href=\"https://phish.test"));
    }

    // 4. LatePaymentNotification, DeliveryNightChanged, NewFeedbackNotification, and Operational Mailables
    let late_refunded = mail::render(LatePaymentNotification::for_order(paid.clone(), true).await?)?;
    assert!(late_refunded.subject().contains("refunded"));
    assert!(
        late_refunded
            .html()
            .unwrap()
            .contains("We have refunded $175 to their card.")
    );

    let late_manual = mail::render(LatePaymentNotification::for_order(paid.clone(), false).await?)?;
    assert!(late_manual.subject().contains("needs you"));
    assert!(late_manual.html().unwrap().contains("pi_mail_1"));

    let moved = mail::render(DeliveryNightChanged::new(
        paid.clone(),
        "Saturday night, 14 November",
        "Sunday night, 15 November",
    ))?;
    assert!(moved.subject().contains("moved to Sunday night, 15 November"));
    assert!(moved.html().unwrap().contains("Saturday night, 14 November"));

    let fb = create!(OrderFeedback {
        order: &paid,
        rating: 5_i16,
        comment: Some("Incredible beef!".to_owned()),
    })
    .await?;
    let fb_mail = mail::render(NewFeedbackNotification::for_feedback(fb.clone(), false).await?)?;
    assert!(fb_mail.html().unwrap().contains("left feedback"));
    assert!(fb_mail.html().unwrap().contains("Incredible beef!"));

    let fb_edited = mail::render(NewFeedbackNotification::new(fb, paid.clone(), true))?;
    assert!(fb_edited.html().unwrap().contains("changed their feedback"));

    let preflight_ok = mail::render(DropPreflightFinishedMail::new(
        (*paid.drop).clone(),
        PreflightReport {
            passed: true,
            problems: Vec::new(),
            checked_at: "2026-11-01T00:00:00Z".to_owned(),
        },
    ))?;
    assert!(preflight_ok.subject().starts_with("Ready to open:"));
    assert!(preflight_ok.html().unwrap().contains("All set."));

    let preflight_fail = mail::render(DropPreflightFinishedMail::new(
        (*paid.drop).clone(),
        PreflightReport {
            passed: false,
            problems: vec!["Add the delivery fee to this drop.".to_owned()],
            checked_at: "2026-11-01T00:00:00Z".to_owned(),
        },
    ))?;
    assert!(preflight_fail.subject().starts_with("Fix before opening:"));
    assert!(
        preflight_fail
            .html()
            .unwrap()
            .contains("Add the delivery fee to this drop.")
    );

    let job_failed = mail::render(JobFailedAlertMail::new("ProcessStripeEvent", "Stripe timeout"))?;
    assert!(job_failed.html().unwrap().contains("ProcessStripeEvent"));
    assert!(job_failed.html().unwrap().contains("Stripe timeout"));

    let pushes_stopped = mail::render(PushesStoppedMail::default())?;
    assert!(pushes_stopped.html().unwrap().contains("/admin/conversations"));

    Ok(())
}

static PREFLIGHT_DB_COUNTER: AtomicU64 = AtomicU64::new(1);

fn non_refresh_app(env: &str, db_url: &str, extra: &[(&str, &str)]) -> Application {
    let mut builder = app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", env),
            ("APP_DEBUG", "false"),
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("CACHE_STORE", "memory"),
            ("DB_CONNECTION", "postgres"),
            ("MAIL_MAILER", "log"),
            ("QUEUE_CONNECTION", "sync"),
            ("SESSION_DRIVER", "memory"),
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
            ("WORKFLOW_STORE", "memory"),
        ])
        .with_env("DATABASE_URL", db_url);

    for &(k, v) in extra {
        builder = builder.with_env(k, v);
    }

    builder.create()
}

struct EphemeralPreflightDb {
    admin_url: String,
    db_name: String,
    db_url: String,
}

impl EphemeralPreflightDb {
    async fn create() -> laravel::Result<Self> {
        let base = std::env::var("TEST_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .ok()
            .filter(|url| !url.trim().is_empty())
            .unwrap_or_else(|| "postgres://root@127.0.0.1:5432/ferguson_livestock_testing".to_owned());
        let (prefix, _) = base.rsplit_once('/').expect("DATABASE_URL must have database path");
        let seq = PREFLIGHT_DB_COUNTER.fetch_add(1, Ordering::Relaxed);
        let db_name = format!("ferguson_livestock_pf_{}_{}", std::process::id(), seq);
        let admin_url = format!("{prefix}/postgres");
        let db_url = format!("{prefix}/{db_name}");

        let admin_pool = db::sqlx::PgPool::connect(&admin_url).await?;
        db::sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{db_name}\"")))
            .execute(&admin_pool)
            .await?;
        db::sqlx::query(AssertSqlSafe(format!("CREATE DATABASE \"{db_name}\"")))
            .execute(&admin_pool)
            .await?;
        admin_pool.close().await;

        let migrate_app = non_refresh_app("testing", &db_url, &[]);
        migrate_app.command("migrate").await.assert_successful();
        drop(migrate_app);

        Ok(Self {
            admin_url,
            db_name,
            db_url,
        })
    }

    async fn cleanup(self) -> laravel::Result<()> {
        let admin_pool = db::sqlx::PgPool::connect(&self.admin_url).await?;
        db::sqlx::query(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()",
        )
        .bind(&self.db_name)
        .execute(&admin_pool)
        .await?;
        db::sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{}\"", self.db_name)))
            .execute(&admin_pool)
            .await?;
        admin_pool.close().await;
        Ok(())
    }
}

#[laravel::test]
async fn keep_non_production_mail_in_house_redirects_staging_and_preserves_production_and_local(
    _app: Application,
) -> laravel::Result<()> {
    // Staging redirects all recipients to shop.email and strips Cc/Bcc while keeping subject
    let staging = non_refresh_app(
        "staging",
        "postgres://root@127.0.0.1:5432/ferguson_livestock_testing",
        &[],
    );
    staging
        .scope(async move || {
            assert!(in_house::should_keep_in_house());
            let fake = mail::fake();

            in_house::to("stranger@example.test")
                .cc("cc@example.test")
                .bcc("bcc@example.test")
                .send(JobFailedAlertMail::new("TestJob", "Boom"))
                .await?;

            fake.assert_sent_where::<JobFailedAlertMail>(|sent| {
                sent.has_to(shop::EMAIL)
                    && !sent.has_to("stranger@example.test")
                    && sent.cc().is_empty()
                    && sent.bcc().is_empty()
                    && sent.subject() == "A background job failed on the Ferguson Livestock site"
            });

            Ok::<_, laravel::Error>(())
        })
        .await?;

    // Production and Local preserve original recipients and Cc/Bcc
    for env_name in ["production", "local", "testing"] {
        let env_app = non_refresh_app(
            env_name,
            "postgres://root@127.0.0.1:5432/ferguson_livestock_testing",
            &[],
        );
        env_app
            .scope(async move || {
                assert!(!in_house::should_keep_in_house());
                let fake = mail::fake();

                in_house::to("stranger@example.test")
                    .cc("cc@example.test")
                    .bcc("bcc@example.test")
                    .send(JobFailedAlertMail::new("TestJob", "Boom"))
                    .await?;

                fake.assert_sent_where::<JobFailedAlertMail>(|sent| {
                    sent.has_to("stranger@example.test")
                        && sent.has_cc("cc@example.test")
                        && sent.has_bcc("bcc@example.test")
                });

                Ok::<_, laravel::Error>(())
            })
            .await?;
    }

    Ok(())
}

#[laravel::test]
async fn alert_admin_of_failed_job_and_warn_when_pushes_stop_respect_cooldowns(
    app: Application,
) -> laravel::Result<()> {
    let fake_mail = mail::fake();

    // Failed job alert: 1 per 15 minutes
    notify_failed_job("ProcessStripeEvent", "Stripe said no").await?;
    notify_failed_job("OrderConfirmation", "Timeout").await?;
    fake_mail.assert_sent_times::<JobFailedAlertMail>(1);
    fake_mail.assert_sent_where::<JobFailedAlertMail>(|m| {
        m.has_to("admin@fergusonlivestock.com.au")
            && m.mailable().job_name == "ProcessStripeEvent"
            && m.mailable().reason == "Stripe said no"
    });

    app.travel(16.minutes());
    notify_failed_job("SendMetaEvent", "503").await?;
    fake_mail.assert_sent_times::<JobFailedAlertMail>(2);

    // Empty SHOP_ADMIN_EMAIL skips silently
    let no_admin_app = app::testing::configure().with_env("SHOP_ADMIN_EMAIL", "").create();
    no_admin_app
        .scope(async move || {
            let m = mail::fake();
            notify_failed_job("AnyJob", "Err").await?;
            m.assert_nothing_sent();
            Ok::<_, laravel::Error>(())
        })
        .await?;

    // WarnWhenPushesStop: non-expired does not email; expired with remaining sub stays quiet; last sub sends once/24h
    let admin = User::factory().admin().create().await?;
    let sub1 = PushSubscription::upsert_for_user(
        &admin,
        "https://web.push.apple.com/sub-1",
        Some("BKey1"),
        Some("auth1"),
        Some("aes128gcm"),
    )
    .await?;

    // Non-expired failure
    let _ = app
        .listener(
            warn_when_pushes_stop,
            PushNotificationFailed {
                user_id: admin.id,
                endpoint: sub1.endpoint.clone(),
                status: Some(403),
                expired: false,
                reason: "Apple said no".to_owned(),
            },
        )
        .await;
    fake_mail.assert_not_sent::<PushesStoppedMail>();

    // Expired while another subscription still exists
    let sub2 = PushSubscription::upsert_for_user(
        &admin,
        "https://web.push.apple.com/sub-2",
        Some("BKey2"),
        Some("auth2"),
        Some("aes128gcm"),
    )
    .await?;
    PushSubscription::delete_for_user_by_endpoint(&admin, &sub1.endpoint).await?;
    let _ = app
        .listener(
            warn_when_pushes_stop,
            PushNotificationFailed {
                user_id: admin.id,
                endpoint: sub1.endpoint.clone(),
                status: Some(410),
                expired: true,
                reason: "Gone".to_owned(),
            },
        )
        .await;
    fake_mail.assert_not_sent::<PushesStoppedMail>();

    // Last subscription deleted -> queues PushesStoppedMail once per day
    PushSubscription::delete_for_user_by_endpoint(&admin, &sub2.endpoint).await?;
    let _ = app
        .listener(
            warn_when_pushes_stop,
            PushNotificationFailed {
                user_id: admin.id,
                endpoint: sub2.endpoint.clone(),
                status: Some(410),
                expired: true,
                reason: "Gone".to_owned(),
            },
        )
        .await;
    let _ = app
        .listener(
            warn_when_pushes_stop,
            PushNotificationFailed {
                user_id: admin.id,
                endpoint: sub2.endpoint,
                status: Some(404),
                expired: true,
                reason: "NotFound".to_owned(),
            },
        )
        .await;
    fake_mail.assert_queued_times::<PushesStoppedMail>(1);

    app.travel(25.hours());
    let _ = app
        .listener(
            warn_when_pushes_stop,
            PushNotificationFailed {
                user_id: admin.id,
                endpoint: "https://web.push.apple.com/sub-3".to_owned(),
                status: Some(410),
                expired: true,
                reason: "Gone".to_owned(),
            },
        )
        .await;
    fake_mail.assert_queued_times::<PushesStoppedMail>(2);

    Ok(())
}

fn ready_preflight_app(env: &str, db_url: &str) -> Application {
    non_refresh_app(
        env,
        db_url,
        &[
            ("TURNSTILE_SITE_KEY", "test-site-key"),
            ("TURNSTILE_SECRET_KEY", "test-secret-key"),
            ("MAIL_MAILER", "resend"),
            ("RESEND_API_KEY", "re_test_123"),
            ("TWILIO_ACCOUNT_SID", "ACtest"),
            ("TWILIO_AUTH_TOKEN", "token"),
            ("TWILIO_FROM_NUMBER", "+61400000000"),
            ("QUEUE_CONNECTION", "database"),
            ("STRIPE_SECRET", "sk_live_123"),
        ],
    )
}

async fn setup_ready_drop(stripe: &FakePaymentGateway) -> laravel::Result<Drop> {
    let opens_at = laravel::now().plus(5.minutes()).timestamp();
    let delivery_day = laravel::now()
        .in_tz(shop::TIMEZONE)
        .unwrap()
        .date()
        .plus(3.days())
        .format("%Y-%m-%d");

    let drop = Drop::factory()
        .published()
        .state(move |d, _| d.opens_at(opens_at).delivery_days(Json(vec![delivery_day.clone()])))
        .create()
        .await?;

    let box_prod = Product::factory()
        .beef_box(5)
        .state(|p, _| p.name("5kg Beef Box"))
        .create()
        .await?;
    let del_prod = Product::factory()
        .delivery()
        .state(|p, _| p.name("Delivery"))
        .create()
        .await?;

    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_prod)
        .state(|d, _| {
            d.price(16_000_i32)
                .stripe_price_id("price_pf_box")
                .quantity(Some(5_i32))
                .available(Some(5_i32))
        })
        .create()
        .await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &del_prod)
        .without_stock()
        .state(|d, _| d.price(1_500_i32).stripe_price_id("price_pf_del"))
        .create()
        .await?;

    stripe.register_price(Price {
        id: "price_pf_box".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(16_000),
        product_name: Some("5kg Beef Box".to_owned()),
    });
    stripe.register_price(Price {
        id: "price_pf_del".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(1_500),
        product_name: Some("Delivery".to_owned()),
    });
    stripe.set_endpoints(vec![WebhookEndpoint {
        url: "https://fergusonlivestock.com.au/api/webhooks/stripe".to_owned(),
        enabled: true,
        events: StripeWebhookEvents::REQUIRED.iter().map(|s| (*s).to_owned()).collect(),
    }]);

    Ok(drop)
}

#[laravel::test]
async fn run_drop_preflight_checks_all_conditions_and_infra(_app: Application) -> laravel::Result<()> {
    let pf_db = EphemeralPreflightDb::create().await?;

    // 1. Passing drop in production-like environment
    let prod_app = ready_preflight_app("production", &pf_db.db_url);
    prod_app
        .clone()
        .scope(async move || {
            prod_app.freeze_second();
            let stripe = Arc::new(FakePaymentGateway::new());
            let mut drop = setup_ready_drop(&stripe).await?;
            prod_app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
            let _http = client::fake().with(
                Turnstile::VERIFY_URL,
                json!({ "success": false, "error-codes": ["invalid-input-response"] }),
            );

            let report = preflight::run(&mut drop).await?;
            assert!(report.passed, "expected ready drop to pass: {:?}", report.problems);
            assert!(report.problems.is_empty());
            assert_eq!(drop.preflight_ran_at, Some(laravel::now().timestamp()));

            // Wrong Stripe price is flagged
            stripe.register_price(Price {
                id: "price_pf_box".to_owned(),
                active: true,
                price_type: "one_time".to_owned(),
                currency: "aud".to_owned(),
                unit_amount: Some(15_000),
                product_name: Some("5kg Beef Box".to_owned()),
            });
            let wrong_price = preflight::run(&mut drop).await?;
            assert!(!wrong_price.passed);
            assert!(wrong_price.problems.iter().any(|p| p.contains("5kg Beef Box: Stripe charges $150")));

            // Restore price, verify failed_jobs warning
            stripe.register_price(Price {
                id: "price_pf_box".to_owned(),
                active: true,
                price_type: "one_time".to_owned(),
                currency: "aud".to_owned(),
                unit_amount: Some(16_000),
                product_name: Some("5kg Beef Box".to_owned()),
            });
            let failed_at = laravel::now().timestamp();
            db::query!(
                "INSERT INTO failed_jobs (job_id, connection, queue, payload, error, failed_at) VALUES ('job-1', 'database', 'default', '{{}}', 'boom', {failed_at})"
            )
            .insert()
            .await?;
            db::query!(
                "INSERT INTO workflow_runs (id, workflow, input, context, connection, queue, status, error, created_at) VALUES ('wf-1', 'orders.settle', '{{}}', '{{}}', 'database', 'default', 'failed', 'boom', {failed_at})"
            )
            .insert()
            .await?;
            let with_failed = preflight::run(&mut drop).await?;
            assert!(with_failed.problems.iter().any(|p| p.contains("1 background job has failed")));
            assert!(with_failed.problems.iter().any(|p| p.contains("1 workflow run has failed")));

            Ok::<_, laravel::Error>(())
        })
        .await?;

    // 2. Local environment skips Turnstile & webhook checks
    let local_app = non_refresh_app("local", &pf_db.db_url, &[]);
    local_app
        .clone()
        .scope(async move || {
            let stripe = Arc::new(FakePaymentGateway::new());
            let mut drop = setup_ready_drop(&stripe).await?;
            stripe.set_endpoints(Vec::new());
            local_app.swap_as(stripe as Arc<dyn PaymentGateway>);

            let report = preflight::run(&mut drop).await?;
            assert!(report.passed, "local preflight should pass: {:?}", report.problems);

            // Empty drop flags missing product & delivery fee & delivery day
            let mut empty = Drop::factory().create().await?;
            let empty_report = preflight::run(&mut empty).await?;
            assert!(!empty_report.passed);
            assert!(
                empty_report
                    .problems
                    .iter()
                    .any(|p| p.contains("Add at least one product"))
            );
            assert!(empty_report.problems.iter().any(|p| p.contains("Add the delivery fee")));

            Ok::<_, laravel::Error>(())
        })
        .await?;

    // 3. Production with rejected Turnstile secret and debug/test stripe
    let bad_app = non_refresh_app(
        "production",
        &pf_db.db_url,
        &[
            ("APP_DEBUG", "true"),
            ("STRIPE_SECRET", "sk_test_123"),
            ("TURNSTILE_SITE_KEY", "site"),
            ("TURNSTILE_SECRET_KEY", "bad-secret"),
            ("MAIL_MAILER", "log"),
            ("QUEUE_CONNECTION", "sync"),
        ],
    );
    bad_app
        .clone()
        .scope(async move || {
            let stripe = Arc::new(FakePaymentGateway::new());
            let mut drop = setup_ready_drop(&stripe).await?;
            bad_app.swap_as(stripe as Arc<dyn PaymentGateway>);
            let _http = client::fake().with(
                Turnstile::VERIFY_URL,
                json!({ "success": false, "error-codes": ["invalid-input-secret"] }),
            );

            let report = preflight::run(&mut drop).await?;
            assert!(!report.passed);
            let joined = report.problems.join("\n");
            assert!(joined.contains("Debug mode is on"));
            assert!(joined.contains("Stripe is in test mode"));
            assert!(joined.contains("Order emails won’t reach customers"));
            assert!(joined.contains("Texts aren’t set up"));
            assert!(joined.contains("There’s no queue worker"));
            assert!(joined.contains("Cloudflare doesn’t accept the bot-check secret"));

            Ok::<_, laravel::Error>(())
        })
        .await?;

    pf_db.cleanup().await?;
    Ok(())
}

#[laravel::test]
async fn workflow_drop_preflight_sleeps_until_due_and_notifies_admin(app: Application) -> laravel::Result<()> {
    let fake_mail = mail::fake();
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);

    let admin = User::factory().admin().create().await?;

    let opens_at = laravel::now().plus(45.minutes()).timestamp();
    let drop = Drop::factory()
        .published()
        .state(move |d, _| d.opens_at(opens_at))
        .create()
        .await?;

    let run = app
        .workflow(DropPreflightWorkflow {
            drop_id: drop.id,
            due_at: opens_at.minus(10.minutes()),
        })
        .await;
    run.assert_sleeping();
    assert!(Drop::find_or_fail(drop.id).await?.preflight_ran_at.is_none());

    app.travel(36.minutes());
    run.advance().await.assert_completed().assert_step_ran("preflight");

    assert!(Drop::find_or_fail(drop.id).await?.preflight_ran_at.is_some());
    fake_mail.assert_queued_where::<DropPreflightFinishedMail>(|m| {
        m.has_to("admin@fergusonlivestock.com.au") && m.mailable().drop.id == drop.id
    });
    assert_eq!(Notification::unread_count_for_user(&admin).await?, 1);

    Ok(())
}

#[laravel::test]
async fn workflow_checkout_settlement_sleeps_until_expiry_after_grace_check(app: Application) -> laravel::Result<()> {
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);

    let live_drop = Drop::factory().live().create().await?;
    let box_prod = Product::factory().beef_box(5).create().await?;
    let box_item = DropItem::factory()
        .for_(DropItem::drop, &live_drop)
        .for_(DropItem::product, &box_prod)
        .state(|d, _| d.quantity(Some(5_i32)).available(Some(5_i32)))
        .create()
        .await?;

    let workflows = workflow::fake();
    let _url = checkout_start::run(CheckoutRequest {
        drop_id: live_drop.id,
        quantities: qty_map(&[(box_item.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "wf-visitor".to_owned(),
        ip: "192.0.2.1".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await?;
    drop(workflows);

    let order = Order::query()
        .filter(Order::drop_id.eq(live_drop.id))
        .first_or_fail()
        .await?;
    assert_eq!(DropItem::find_or_fail(box_item.id).await?.available, Some(4));

    let settle_run = app
        .workflow(CheckoutSettlementWorkflow {
            order_id: order.id,
            due_at: order.created_at.plus(2.minutes()),
        })
        .claim(settled_token(order.id))
        .await;
    settle_run.assert_waiting_for(settled_token(order.id));

    // Advance past 2m grace check -> must STILL be Pending and waiting until expires_at (+15m)!
    app.travel(3.minutes());
    settle_run.advance().await.assert_waiting_for(settled_token(order.id));
    assert_eq!(Order::find_or_fail(order.id).await?.status, OrderStatus::Pending);
    assert_eq!(DropItem::find_or_fail(box_item.id).await?.available, Some(4));

    // Advance past expires_at (+15m total) -> settles & restores stock!
    app.travel(13.minutes());
    settle_run.advance().await.assert_completed().assert_step_ran("settle");
    assert_eq!(Order::find_or_fail(order.id).await?.status, OrderStatus::Expired);
    assert_eq!(DropItem::find_or_fail(box_item.id).await?.available, Some(5));

    Ok(())
}

#[laravel::test]
async fn send_meta_event_job_sends_and_handles_permanent_4xx_vs_retryable_errors(
    _app: Application,
) -> laravel::Result<()> {
    let meta_app = app::testing::configure()
        .with_envs([
            ("META_PIXEL_ID", "1234567890"),
            ("META_CONVERSIONS_API_TOKEN", "test-meta-token"),
            ("META_TEST_EVENT_CODE", "TEST123"),
        ])
        .create();

    meta_app
        .clone()
        .scope(async move || {
            let lead = json!({
                "event_name": "Lead",
                "event_time": 1700000000,
                "event_id": "lead-1",
                "action_source": "website",
                "event_source_url": "https://fergusonlivestock.com.au/",
                "user_data": { "ph": "hashed" }
            });

            // 1. 200 OK sends access_token & test_event_code in body
            let http_ok = client::fake().with(
                "graph.facebook.com/v26.0/1234567890/events",
                json!({ "events_received": 1 }),
            );
            meta_app
                .job(SendMetaEvent { event: lead.clone() })
                .await
                .assert_succeeded();
            http_ok.assert_sent(|req| {
                req.data()["access_token"] == "test-meta-token"
                    && req.data()["test_event_code"] == "TEST123"
                    && req.data()["data"][0]["event_id"] == "lead-1"
            });
            drop(http_ok);

            // 2. Non-429 4xx fails permanently via attempt.fail()
            let _http_400 = client::fake().with(
                "graph.facebook.com/*",
                client::response()
                    .status(400)
                    .json(json!({ "error": { "message": "Invalid token" } })),
            );
            meta_app
                .job(SendMetaEvent { event: lead.clone() })
                .await
                .assert_failed();
            drop(_http_400);

            // 3. 429 and 503 return Err so the queue retries them
            for status in [429_u16, 503_u16] {
                let _http_err = client::fake().with("graph.facebook.com/*", status);
                meta_app
                    .job(SendMetaEvent { event: lead.clone() })
                    .await
                    .assert_failed();
            }

            Ok::<_, laravel::Error>(())
        })
        .await
}

#[laravel::test]
async fn console_commands_sweep_orders_and_run_preflights(app: Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);
    let workflows = workflow::fake();

    let drop = Drop::factory().live().create().await?;
    let box_prod = Product::factory().beef_box(5).create().await?;
    let box_item = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_prod)
        .state(|d, _| d.quantity(Some(10_i32)).available(Some(10_i32)))
        .create()
        .await?;

    // Order 1: expired 40 min ago at Stripe -> swept to Expired, stock restored
    app.travel(-40.minutes());
    checkout_start::run(CheckoutRequest {
        drop_id: drop.id,
        quantities: qty_map(&[(box_item.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "sweep-1".to_owned(),
        ip: "192.0.2.1".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await?;

    // Order 2: paid at Stripe but webhook lost -> swept to Paid
    checkout_start::run(CheckoutRequest {
        drop_id: drop.id,
        quantities: qty_map(&[(box_item.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "sweep-2".to_owned(),
        ip: "192.0.2.2".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await?;
    stripe.register_session(CheckoutSession {
        id: "cs_test_fake_2".to_owned(),
        status: CheckoutSessionStatus::Complete,
        payment_status: "paid".to_owned(),
        url: None,
        order_public_id: None,
        payment_intent_id: Some("pi_sweep_2".to_owned()),
        customer_name: Some("Lost Webhook".to_owned()),
        email: Some("lost@example.test".to_owned()),
        phone: None,
        shipping_address: None,
    });

    // Order 3: never reached Stripe (3 min ago) -> swept to Expired
    app.travel(37.minutes());
    let orphan = StockLedger::reserve(
        &drop,
        &qty_map(&[(box_item.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        Default::default(),
    )
    .await?;

    // Order 4: cash order (should be untouched by sweep)
    let cash = StockLedger::set_aside(
        &drop,
        &qty_map(&[(box_item.id, 1)]),
        SetAsideOrder {
            status: OrderStatus::CashOwed,
            customer_name: Some("Cash Friend".to_owned()),
            ..Default::default()
        },
    )
    .await?;

    app.travel_back();

    // Order 5: fresh pending order (10 min ago, still inside 15m hold -> untouched)
    app.travel(-10.minutes());
    checkout_start::run(CheckoutRequest {
        drop_id: drop.id,
        quantities: qty_map(&[(box_item.id, 1)]),
        delivery_method: DeliveryMethod::Pickup,
        delivery_day: None,
        session_id: "sweep-fresh".to_owned(),
        ip: "192.0.2.3".to_owned(),
        bot_check_token: String::new(),
        early_access_token: None,
        visitor: None,
        campaign: None,
        either_night: false,
    })
    .await?;
    app.travel_back();

    app.command("orders:sweep")
        .await
        .assert_successful()
        .assert_error_output_contains("Swept 3 orders.");

    assert_eq!(
        Order::first_where(Order::stripe_checkout_session_id.eq("cs_test_fake_1"))
            .await?
            .unwrap()
            .status,
        OrderStatus::Expired
    );
    assert_eq!(
        Order::first_where(Order::stripe_checkout_session_id.eq("cs_test_fake_2"))
            .await?
            .unwrap()
            .status,
        OrderStatus::Paid
    );
    assert_eq!(Order::find_or_fail(orphan.id).await?.status, OrderStatus::Expired);
    assert_eq!(Order::find_or_fail(cash.id).await?.status, OrderStatus::CashOwed);
    assert_eq!(
        Order::first_where(Order::stripe_checkout_session_id.eq("cs_test_fake_3"))
            .await?
            .unwrap()
            .status,
        OrderStatus::Pending
    );
    // 10 - 1 (paid) - 1 (cash) - 1 (fresh pending) = 7 available
    assert_eq!(DropItem::find_or_fail(box_item.id).await?.available, Some(7));

    // drops:preflight command: checks soon (8m), schedules within 60m (45m), ignores draft/later/open
    let _admin = User::factory().admin().create().await?;
    let soon_at = laravel::now().plus(8.minutes()).timestamp();
    let later_hour_at = laravel::now().plus(45.minutes()).timestamp();
    let far_at = laravel::now().plus(90.minutes()).timestamp();

    let soon = Drop::factory()
        .published()
        .state(move |d, _| d.opens_at(soon_at))
        .create()
        .await?;
    let within_hour = Drop::factory()
        .published()
        .state(move |d, _| d.opens_at(later_hour_at))
        .create()
        .await?;
    let draft = Drop::factory().state(move |d, _| d.opens_at(soon_at)).create().await?;
    let far = Drop::factory()
        .published()
        .state(move |d, _| d.opens_at(far_at))
        .create()
        .await?;

    app.command("drops:preflight")
        .await
        .assert_successful()
        .assert_error_output_contains(&format!("Checked {}.", soon.name));

    assert!(Drop::find_or_fail(soon.id).await?.preflight_ran_at.is_some());
    assert!(Drop::find_or_fail(within_hour.id).await?.preflight_ran_at.is_none());
    assert!(Drop::find_or_fail(draft.id).await?.preflight_ran_at.is_none());
    assert!(Drop::find_or_fail(far.id).await?.preflight_ran_at.is_none());
    workflows.assert_started_where::<DropPreflightWorkflow>(|wf| wf.drop_id == within_hour.id);

    // Calling preflight::check_before_opening when lock is held skips cleanly
    let soon_locked = Drop::factory()
        .published()
        .state(move |d, _| d.opens_at(soon_at))
        .create()
        .await?;
    let lock = laravel::cache::lock(&preflight::lock_key(soon_locked.id), 120.seconds())?;
    assert!(lock.acquire().await?);
    let mut soon_mut = soon_locked.clone();
    assert!(!preflight::check_before_opening(&mut soon_mut).await?);
    assert!(Drop::find_or_fail(soon_locked.id).await?.preflight_ran_at.is_none());
    let _ = lock.release().await;

    Ok(())
}

#[laravel::test]
async fn domain_actions_drops_and_products_enforce_invariants(app: Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let stripe = Arc::new(FakePaymentGateway::new());
    stripe.register_price(Price {
        id: "price_act_box".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(16_000),
        product_name: Some("5kg Box".to_owned()),
    });
    stripe.register_price(Price {
        id: "price_act_bundle".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(30_000),
        product_name: Some("10kg Box".to_owned()),
    });
    stripe.register_price(Price {
        id: "price_act_del".to_owned(),
        active: true,
        price_type: "one_time".to_owned(),
        currency: "aud".to_owned(),
        unit_amount: Some(1_500),
        product_name: Some("Delivery".to_owned()),
    });
    app.swap_as(stripe as Arc<dyn PaymentGateway>);
    let _workflows = workflow::fake();

    // 1. Products: save & set_bundle
    let box_5kg = products::save(
        None,
        SaveProductInput {
            slug: Some("act-5kg".to_owned()),
            product_type: Some(ProductType::Box),
            name: Some("5kg Box".to_owned()),
            description: Some("A 5kg box".to_owned()),
            box_details: Some(json!({
                "weight_kg": 5,
                "best_for": "Couples",
                "freezer_guidance": "One drawer",
                "contents": ["Steaks", "Mince"]
            })),
            ..Default::default()
        },
    )
    .await?;

    let box_10kg = products::save(
        None,
        SaveProductInput {
            slug: Some("act-10kg".to_owned()),
            product_type: Some(ProductType::Box),
            name: Some("10kg Box".to_owned()),
            description: Some("Two 5kg boxes".to_owned()),
            box_details: Some(json!({
                "weight_kg": 10,
                "best_for": "Families",
                "freezer_guidance": "Two drawers",
                "contents": ["Steaks", "Mince"]
            })),
            bundle_of: Some(box_5kg.clone()),
            bundle_units: Some(2),
            ..Default::default()
        },
    )
    .await?;
    assert!(Bundle::first_where(Bundle::product_id.eq(box_10kg.id)).await?.is_some());

    let delivery_prod = products::save(
        None,
        SaveProductInput {
            slug: Some("act-delivery".to_owned()),
            product_type: Some(ProductType::Delivery),
            name: Some("Delivery".to_owned()),
            description: Some("Local delivery".to_owned()),
            ..Default::default()
        },
    )
    .await?;

    // 2. Drops: save, set_item, publish, unpublish, early access, announce, duplicate, close_now, delete
    let future_open = laravel::now().plus(5.days()).timestamp();
    let day1 = laravel::now().plus(7.days()).date().format("%Y-%m-%d");
    let day2 = laravel::now().plus(8.days()).date().format("%Y-%m-%d");
    let mut drop = drops::save(
        None,
        SaveDropInput {
            name: Some("Action Drop".to_owned()),
            opens_at: Some(future_open),
            delivery_days: Some(vec![day1, day2]),
            announced: Some(true),
            ..Default::default()
        },
    )
    .await?;
    assert_eq!(drop.status().await?, DropStatus::Announced);

    // Cannot add bundle before component
    let err = drops::set_item(
        &drop,
        &box_10kg,
        SetDropItemInput {
            stripe_price_id: Some("price_act_bundle".to_owned()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<DomainError>(),
        Some(DomainError::CannotChangeDrop(_))
    ));

    let item_5kg = drops::set_item(
        &drop,
        &box_5kg,
        SetDropItemInput {
            stripe_price_id: Some("price_act_box".to_owned()),
            quantity: Some(6),
            max_per_order: Some(1),
            ..Default::default()
        },
    )
    .await?;
    let item_10kg = drops::set_item(
        &drop,
        &box_10kg,
        SetDropItemInput {
            stripe_price_id: Some("price_act_bundle".to_owned()),
            ..Default::default()
        },
    )
    .await?;
    let _item_del = drops::set_item(
        &drop,
        &delivery_prod,
        SetDropItemInput {
            stripe_price_id: Some("price_act_del".to_owned()),
            ..Default::default()
        },
    )
    .await?;
    assert_eq!(item_5kg.quantity, Some(6));
    assert!(item_10kg.quantity.is_none());

    drop = drops::publish(&mut drop).await?;
    assert_eq!(drop.status().await?, DropStatus::Scheduled);
    drop = drops::unpublish(&mut drop).await?;
    assert_eq!(drop.status().await?, DropStatus::Announced);
    drop = drops::publish(&mut drop).await?;

    drop = drops::enable_early_access(&mut drop, false).await?;
    assert!(drop.early_access_token.is_some());
    drop = drops::disable_early_access(&mut drop).await?;
    assert!(drop.early_access_token.is_none());

    let draft_broadcast = drops::announce(&drop, None).await?;
    assert_eq!(draft_broadcast.drop_id, Some(drop.id));

    let mut copy = drops::duplicate(&drop).await?;
    assert!(copy.name.ends_with("(copy)"));
    drops::delete(&mut copy).await?;

    let past_open = laravel::now().minus(1.hour()).timestamp();
    drop = drops::save(
        Some(&mut drop),
        SaveDropInput {
            opens_at: Some(past_open),
            ..Default::default()
        },
    )
    .await?;
    drops::close_now(&mut drop).await?;
    assert_eq!(drop.status().await?, DropStatus::Closed);

    Ok(())
}

#[laravel::test]
async fn domain_actions_orders_record_cash_night_change_hand_over_and_arrival(
    _app: Application,
) -> laravel::Result<()> {
    let _mail = mail::fake();

    let today_str = laravel::now().in_tz(shop::TIMEZONE).unwrap().date().format("%Y-%m-%d");
    let day1 = laravel::now().plus(7.days()).date().format("%Y-%m-%d");
    let day2 = laravel::now().plus(8.days()).date().format("%Y-%m-%d");

    let drop = Drop::factory()
        .live()
        .state({
            let days = vec![today_str.clone(), day1.clone(), day2.clone()];
            move |d, _| d.delivery_days(Json(days.clone()))
        })
        .create()
        .await?;

    let box_prod = Product::factory().beef_box(5).create().await?;
    let del_prod = Product::factory().delivery().create().await?;

    let item_5kg = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_prod)
        .state(|d, _| d.price(16_000_i32).quantity(Some(6_i32)).available(Some(6_i32)))
        .create()
        .await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &del_prod)
        .without_stock()
        .state(|d, _| d.price(1_500_i32))
        .create()
        .await?;

    let cash_order = orders::record_cash(
        &drop,
        RecordCashOrderInput {
            quantities: qty_map(&[(item_5kg.id, 1)]),
            delivery_method: DeliveryMethod::Delivery,
            delivery_day: Some(day1.parse()?),
            customer_name: "Sam Cash".to_owned(),
            phone: Some("0412 345 678".to_owned()),
            address: Some(CashAddressInput {
                line1: Some("10 Main St".to_owned()),
                city: Some("Ballarat".to_owned()),
                postal_code: Some("3350".to_owned()),
            }),
            paid: false,
        },
    )
    .await?;
    assert_eq!(cash_order.status, OrderStatus::CashOwed);

    let moved_order = orders::change_delivery_night(cash_order.clone(), &day2).await?;
    assert_eq!(moved_order.delivery_day, Some(day2.parse()?));

    let not_handed = orders::hand_over(vec![moved_order.clone()]).await?;
    assert!(not_handed.is_empty());
    assert_eq!(
        Order::find_or_fail(moved_order.id).await?.status,
        OrderStatus::Fulfilled
    );

    let admin = User::factory().admin().create().await?;
    PushSubscription::upsert_for_user(
        &admin,
        "https://web.push.apple.com/arrival-sub",
        Some("BKey"),
        Some("auth"),
        Some("aes128gcm"),
    )
    .await?;

    let pickup = orders::record_cash(
        &drop,
        RecordCashOrderInput {
            quantities: qty_map(&[(item_5kg.id, 1)]),
            delivery_method: DeliveryMethod::Pickup,
            delivery_day: None,
            customer_name: "Pickup Pal".to_owned(),
            phone: None,
            address: None,
            paid: true,
        },
    )
    .await?;
    assert!(orders::can_announce_arrival(&pickup).await?);
    assert!(orders::announce_arrival(&pickup).await?);
    assert!(!orders::announce_arrival(&pickup).await?);

    Ok(())
}

#[derive(laravel::queue::Queueable)]
struct FailingAlertWorkflow;

#[laravel::workflow::workflow(name = "tests.failing_alert")]
impl FailingAlertWorkflow {
    async fn handle(self, run: &laravel::workflow::Run) -> laravel::Result<()> {
        run.step("explode", async {
            Err::<(), _>(laravel::workflow::fatal(laravel::Error::msg("workflow exploded")))
        })
        .await?;

        Ok(())
    }
}

#[laravel::test]
async fn alert_admin_of_failed_workflow_emails_admin_on_permanent_failure(app: Application) -> laravel::Result<()> {
    let fake_mail = mail::fake();

    let run = app.workflow(FailingAlertWorkflow).await;
    run.assert_failed();

    fake_mail.assert_sent_times::<JobFailedAlertMail>(1);
    fake_mail.assert_sent_where::<JobFailedAlertMail>(|m| {
        m.has_to("admin@fergusonlivestock.com.au")
            && m.mailable().job_name == "tests.failing_alert"
            && m.mailable().reason.contains("workflow exploded")
    });

    Ok(())
}

fn error_debug_app(debug: bool) -> Application {
    app::testing::configure()
        .with_env("APP_DEBUG", if debug { "true" } else { "false" })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/__test-500", || async {
                    Err::<&str, _>(laravel::Error::msg("secret debug boom"))
                });
            });
        })
        .create()
}

fn debug_enabled_error_app() -> Application {
    error_debug_app(true)
}

fn debug_disabled_error_app() -> Application {
    error_debug_app(false)
}

#[laravel::test(app = debug_enabled_error_app)]
async fn app_debug_true_preserves_debug_page_on_5xx_while_rendering_custom_404(
    app: Application,
) -> laravel::Result<()> {
    let server_err = app.get("/__test-500").await;
    server_err.assert_status(500);
    server_err.assert_see("secret debug boom");
    server_err.assert_dont_see("Something went wrong on our side.");

    let not_found = app.get("/missing-paddock").await;
    not_found.assert_not_found();
    not_found.assert_see("This page has wandered off.");

    Ok(())
}

#[laravel::test(app = debug_disabled_error_app)]
async fn app_debug_false_renders_custom_500_page(app: Application) -> laravel::Result<()> {
    let server_err = app.get("/__test-500").await;
    server_err.assert_status(500);
    server_err.assert_see("Something went wrong on our side.");
    server_err.assert_dont_see("secret debug boom");

    Ok(())
}
