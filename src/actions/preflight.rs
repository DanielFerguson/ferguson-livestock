use laravel::cache;
use laravel::config::mail::MailerConfig;
use laravel::db::{self, col};
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::{ToSpan, civil::Date};
use serde_json::json;

use crate::config::services::{ResendConfig, StripeConfig, TwilioConfig};
use crate::config::shop::{self, ShopConfig};
use crate::mail::drop_preflight_finished::DropPreflightFinishedMail;
use crate::mail::in_house;
use crate::models::{Bundle, Drop, DropItem, Notification, PaymentMethod, PreflightReport, Product, ProductType, User};
use crate::services::{PaymentGateway, PriceCheck, StripeWebhookEvents};
use crate::support::turnstile::Turnstile;

pub const MINUTES_BEFORE_OPENING: i64 = 10;

pub async fn run(drop: &mut Drop) -> laravel::Result<PreflightReport> {
    drop.load_missing(Drop::items.with(DropItem::product.with(Product::bundle.with(Bundle::component))))
        .await?;

    let mut problems = Vec::new();
    problems.extend(stock_problems(drop).await?);
    problems.extend(delivery_problems(drop));
    problems.extend(bot_check_problems());
    problems.extend(Box::pin(infrastructure_problems()).await?);

    match Box::pin(price_and_webhook_problems(drop)).await {
        Ok(stripe_problems) => problems.extend(stripe_problems),
        Err(err) => problems.push(format!("Couldn’t reach Stripe to check this drop: {err}")),
    }

    let now = laravel::now().timestamp();
    let report = PreflightReport {
        passed: problems.is_empty(),
        problems,
        checked_at: format_iso8601_zulu(now),
    };

    update!(drop {
        preflight_ran_at: Some(now),
        preflight_report: Some(report.clone()),
    })
    .await?;

    Ok(report)
}

pub fn lock_key(drop_id: i64) -> String {
    format!("drop-preflight:{drop_id}")
}

pub async fn check_before_opening(drop: &mut Drop) -> laravel::Result<bool> {
    let drop_id = drop.id;
    let ran = cache::lock(&lock_key(drop_id), 120.seconds())?
        .get(async move || {
            let mut current = Drop::find_or_fail(drop_id).await?;
            if current.preflight_ran_at.is_some() {
                return Ok(false);
            }

            let report = run(&mut current).await?;
            notify_admin(&current, &report).await?;
            Ok(true)
        })
        .await?
        .unwrap_or(false);

    if ran {
        drop.refresh().await?;
    }

    Ok(ran)
}

pub async fn run_scheduled_if_unopened(drop_id: i64) -> laravel::Result<()> {
    let Some(mut drop) = Drop::query()
        .filter(Drop::id.eq(drop_id) & Drop::published_at.is_not_null() & Drop::preflight_ran_at.is_null())
        .first()
        .await?
    else {
        return Ok(());
    };

    let now = laravel::now().timestamp();
    if drop.opens_at <= now {
        return Ok(());
    }

    if now < drop.opens_at.minus(MINUTES_BEFORE_OPENING.minutes()) {
        return Ok(());
    }

    check_before_opening(&mut drop).await?;
    Ok(())
}

async fn stock_problems(drop: &Drop) -> laravel::Result<Vec<String>> {
    if drop.items.is_empty() {
        return Ok(vec!["Add at least one product to this drop.".to_owned()]);
    }

    let mut problems = Vec::new();
    let has_opened = laravel::now().timestamp() >= drop.opens_at;

    let has_early_orders = drop
        .orders()
        .filter(
            crate::models::Order::via_early_access.eq(true)
                | crate::models::Order::payment_method.eq(PaymentMethod::Cash),
        )
        .exists()
        .await?;

    for item in &drop.items {
        if let Some(bundle) = item.product.bundle.as_ref() {
            let component_on_drop = drop
                .items
                .iter()
                .any(|other| other.product_id == bundle.component_product_id && other.has_own_stock());

            if !component_on_drop {
                problems.push(format!(
                    "{} is sold from {} stock, but {} isn't on this drop with a quantity.",
                    item.product.name, bundle.component.name, bundle.component.name
                ));
            }
        }
    }

    for item in drop.items.iter().filter(|item| item.has_own_stock()) {
        if item.quantity == Some(0) {
            problems.push(format!("{} has no stock. Set a quantity.", item.product.name));
        } else if !has_opened && !has_early_orders && item.committed() > 0 {
            problems.push(format!(
                "{} has {} units held or sold before the drop has opened.",
                item.product.name,
                item.committed()
            ));
        }
    }

    Ok(problems)
}

fn delivery_problems(drop: &Drop) -> Vec<String> {
    let mut problems = Vec::new();

    if !drop
        .items
        .iter()
        .any(|item| item.product.product_type == ProductType::Delivery)
    {
        problems.push("Add the delivery fee to this drop.".to_owned());
    }

    if drop.delivery_days.0.is_empty() {
        problems.push("Add at least one delivery day.".to_owned());
        return problems;
    }

    let opening_day = drop
        .opens_at
        .in_tz(shop::TIMEZONE)
        .map(|z| z.date().format("%Y-%m-%d"))
        .unwrap_or_else(|_| drop.opens_at.format("%Y-%m-%d"));

    for day in &drop.delivery_days.0 {
        if day.as_str() < opening_day.as_str() {
            let formatted = day
                .parse::<Date>()
                .map(|d| d.format("%a %-d %b"))
                .unwrap_or_else(|_| day.clone());
            problems.push(format!("Delivery day {formatted} is before the drop opens."));
        }
    }

    problems
}

fn bot_check_problems() -> Vec<String> {
    if laravel::config().app.env.is_local() || Turnstile::is_enabled() {
        return Vec::new();
    }

    vec![
        "Cloudflare’s bot check is off, so the order and wait-list forms accept anything. Set TURNSTILE_SITE_KEY and TURNSTILE_SECRET_KEY in this environment."
            .to_owned(),
    ]
}

async fn infrastructure_problems() -> laravel::Result<Vec<String>> {
    let config = laravel::config();
    if config.app.env.is_local() {
        return Ok(Vec::new());
    }

    let mut problems = Vec::new();

    let default_mailer = config.mail.default.as_str();
    let mailer_is_log = matches!(config.mail.mailers.get(default_mailer), Some(MailerConfig::Log))
        || matches!(default_mailer, "log" | "array" | "null");
    let resend_missing = default_mailer == "resend" && !config.section::<ResendConfig>().is_configured();
    if mailer_is_log || resend_missing {
        problems.push(
            "Order emails won’t reach customers: set MAIL_MAILER=resend and RESEND_API_KEY in this environment."
                .to_owned(),
        );
    }

    let twilio = config.section::<TwilioConfig>();
    if !twilio.is_configured() {
        problems.push(
            "Texts aren’t set up, so the wait list can’t be told the drop is open: set TWILIO_ACCOUNT_SID, TWILIO_AUTH_TOKEN and TWILIO_FROM_NUMBER."
                .to_owned(),
        );
    }

    problems.extend(queue_problems().await);
    problems.extend(cache_problems().await);
    problems.extend(settings_problems());

    if Turnstile::is_enabled() && Turnstile::secret_is_rejected().await {
        problems.push(
            "Cloudflare doesn’t accept the bot-check secret, so every customer would be turned away. Check TURNSTILE_SECRET_KEY."
                .to_owned(),
        );
    }

    Ok(problems)
}

async fn queue_problems() -> Vec<String> {
    let config = laravel::config();
    if config.queue.default == "sync" {
        return vec![
            "There’s no queue worker: jobs run inside the customer’s request, so a slow email slows their order. Use the managed queue."
                .to_owned(),
        ];
    }

    let mut problems = Vec::new();
    let manager = laravel::queue::manager();
    let default_conn = manager.default_connection();
    let default_queue = config
        .queue
        .connections
        .get(default_conn)
        .map(|c| c.queue())
        .unwrap_or("default");

    if let Err(err) = manager.sizes(default_conn, default_queue).await {
        problems.push(format!(
            "Can’t reach the queue ({err}). Order emails and stock releases depend on it."
        ));
    }

    if let Ok(failed) = db::table("failed_jobs").count().await
        && failed > 0
    {
        let noun = if failed == 1 { "job has" } else { "jobs have" };
        problems.push(format!(
            "{failed} background {noun} failed. Look at them before the drop: they may be order emails or payments."
        ));
    }

    if let Ok(failed_workflows) = db::table("workflow_runs")
        .filter(col("status").eq("failed"))
        .count()
        .await
        && failed_workflows > 0
    {
        let noun = if failed_workflows == 1 {
            "workflow run has"
        } else {
            "workflow runs have"
        };
        problems.push(format!(
            "{failed_workflows} {noun} failed. Look at them before the drop: they may be order settlements or customer texts."
        ));
    }

    problems
}

async fn cache_problems() -> Vec<String> {
    let nonce = laravel::str::random(8);
    let key = format!("preflight-probe-{nonce}");

    match cache::put(&key, "ok", 10.seconds()).await {
        Ok(()) => {}
        Err(err) => {
            return vec![format!(
                "Can’t reach the cache ({err}). Rate limits and the live stock feed depend on it."
            )];
        }
    }

    let works = match cache::get::<String>(&key).await {
        Ok(val) => {
            let _ = cache::forget(&key).await;
            val.as_deref() == Some("ok")
        }
        Err(err) => {
            return vec![format!(
                "Can’t reach the cache ({err}). Rate limits and the live stock feed depend on it."
            )];
        }
    };

    if works {
        Vec::new()
    } else {
        vec!["The cache isn’t keeping values. Rate limits and the live stock feed depend on it.".to_owned()]
    }
}

fn settings_problems() -> Vec<String> {
    let config = laravel::config();
    if !config.app.env.is_production() {
        return Vec::new();
    }

    let mut problems = Vec::new();

    if config.app.debug {
        problems.push("Debug mode is on, which would show customers error details. Set APP_DEBUG=false.".to_owned());
    }

    let stripe = config.section::<StripeConfig>();
    if stripe
        .secret
        .as_deref()
        .is_some_and(|secret| secret.starts_with("sk_test_"))
    {
        problems
            .push("Stripe is in test mode: payments wouldn’t be real. Set STRIPE_SECRET to the live key.".to_owned());
    }

    problems
}

async fn price_and_webhook_problems(drop: &Drop) -> laravel::Result<Vec<String>> {
    let gateway = laravel::resolve::<dyn PaymentGateway>().await?;
    let mut problems = Vec::new();

    for item in &drop.items {
        let price = gateway.retrieve_price(&item.stripe_price_id).await?;
        for problem in PriceCheck::problems(price.as_ref(), item.price) {
            problems.push(format!("{}: {problem}", item.product.name));
        }
    }

    let config = laravel::config();
    if !config.app.env.is_local() {
        let endpoints = gateway.webhook_endpoints().await?;
        problems.extend(StripeWebhookEvents::problems(&endpoints, &config.app.url));
    }

    Ok(problems)
}

async fn notify_admin(drop: &Drop, report: &PreflightReport) -> laravel::Result<()> {
    let config = laravel::config();
    let shop = config.section::<ShopConfig>();
    let Some(email) = shop
        .admin_email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_owned)
    else {
        tracing::warn!(
            drop = %drop.name,
            "Checked {} before it opens, but SHOP_ADMIN_EMAIL is not set, so nobody was told.",
            drop.name
        );
        return Ok(());
    };

    let mail = DropPreflightFinishedMail::new(drop.clone(), report.clone());
    in_house::to(&email).queue(mail).await?;

    if let Some(admin) = User::admin().await? {
        let title = if report.passed {
            format!("{} is ready to open", drop.name)
        } else {
            format!("{} needs fixing before it opens", drop.name)
        };
        let body = if report.passed {
            None
        } else {
            Some(report.problems.join("\n"))
        };
        let drop_url = format!("{}/admin/drops/{}/edit", shop.canonical_url(), drop.id);

        Notification::record_for_user(
            &admin,
            "App\\Notifications\\DropPreflightFinished",
            json!({
                "title": title,
                "body": body,
                "status": if report.passed { "success" } else { "danger" },
                "actions": [{ "name": "open", "label": "Open the drop", "url": drop_url }],
            }),
        )
        .await?;
    }

    Ok(())
}

fn format_iso8601_zulu(ts: laravel::time::Timestamp) -> String {
    ts.format("%Y-%m-%dT%H:%M:%SZ")
}
