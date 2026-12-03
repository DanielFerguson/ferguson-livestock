use laravel::container::Inject;
use laravel::http::{StatusCode, client};
use laravel::mail;
use laravel::routing::Router;
use laravel::testing::prelude::*;

use app::jobs::send_admin_push::SendAdminPushJob;
use app::listeners::alert_admin_of_failed_job::notify_failed_job;
use app::mail::job_failed_alert::JobFailedAlertMail;
use app::mail::pushes_stopped::PushesStoppedMail;
use app::models::{PushSubscription, User};
use app::services::web_push::{AdminPush, PushDeliveryError, WebPushService};

const TEST_VAPID_PRIVATE_KEY: &str = "IQ9Ur0ykXoHS9gzfYX0aBjy9lvdrjx_PFUXmie9YRcY";
const TEST_VAPID_PUBLIC_KEY: &str =
    "BMjQIp55pdbU8pfCBKyXcZjlmER_mXt5LqNrN1hrXbdBS5EnhIbMu3Au-RV53iIpztzNXkGI56BFB1udQ8Bq_H4";
const TEST_P256DH: &str = "BH1HTeKM7-NwaLGHEqxeu2IamQaVVLkcsFHPIHmsCnqxcBHPQBprF41bEMOr3O1hUQ2jU1opNEm1F_lZV_sxMP8";
const TEST_AUTH: &str = "sBXU5_tIYz-5w7G2B25BEw";

fn push_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_ADMIN_EMAIL", "daniel@example.com"),
            ("VAPID_PUBLIC_KEY", TEST_VAPID_PUBLIC_KEY),
            ("VAPID_PRIVATE_KEY", TEST_VAPID_PRIVATE_KEY),
            ("VAPID_SUBJECT", "mailto:daniel@example.com"),
        ])
        .with_routing(|routing, _| {
            routing
                .web(app::http::handlers::admin::routes)
                .api(|route: &mut Router| {
                    route.post(
                        "/_test/send-admin-push",
                        |web_push: Inject<WebPushService>| async move {
                            web_push.send_to_admin(&AdminPush::test()).await?;
                            Ok::<_, laravel::Error>(StatusCode::NO_CONTENT)
                        },
                    );
                });
        })
        .create()
}

fn push_app_without_admin_email() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_ADMIN_EMAIL", ""),
        ])
        .create()
}

#[laravel::test(app = push_app)]
async fn web_push_sends_encrypted_payload_with_vapid_and_ttl_headers(app: Application) -> laravel::Result<()> {
    let http = client::fake().with("web.push.apple.com/*", 201);
    let admin = User::factory().create().email("daniel@example.com").await?;

    PushSubscription::factory()
        .for_owner(&admin)
        .create()
        .endpoint("https://web.push.apple.com/device-1")
        .public_key(Some(TEST_P256DH.to_owned()))
        .auth_token(Some(TEST_AUTH.to_owned()))
        .await?;

    assert!(AdminPush::is_set_up());

    app.job(SendAdminPushJob::test()).await.assert_succeeded();

    http.assert_sent(|req| {
        req.url() == "https://web.push.apple.com/device-1"
            && req.has_header("ttl", "86400")
            && req.has_header("urgency", "high")
            && req.has_header("content-encoding", "aes128gcm")
            && req.header("authorization").is_some_and(|v| v.starts_with("vapid "))
            && !req.body().is_empty()
    });

    Ok(())
}

#[laravel::test(app = push_app)]
async fn expired_last_push_subscription_prunes_and_emails_once_per_day(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().email("daniel@example.com").await?;

    PushSubscription::factory()
        .for_owner(&admin)
        .create()
        .endpoint("https://web.push.apple.com/old-phone")
        .public_key(Some(TEST_P256DH.to_owned()))
        .auth_token(Some(TEST_AUTH.to_owned()))
        .await?;

    let http = client::fake().with("web.push.apple.com/*", 410);
    let service = app.resolve::<WebPushService>().await;

    let reports = service.send_to_admin(&AdminPush::test()).await?;
    assert_eq!(reports.len(), 1);
    assert!(reports[0].expired);
    assert_eq!(PushSubscription::count_for_user(&admin).await?, 0);
    mail.assert_queued_times::<PushesStoppedMail>(1);

    // Re-adding and expiring again the same day does not send a second email
    PushSubscription::factory()
        .for_owner(&admin)
        .create()
        .endpoint("https://web.push.apple.com/old-phone-2")
        .public_key(Some(TEST_P256DH.to_owned()))
        .auth_token(Some(TEST_AUTH.to_owned()))
        .await?;

    service.send_to_admin(&AdminPush::test()).await?;
    mail.assert_queued_times::<PushesStoppedMail>(1);

    // Next day sends again
    app.travel(25.hours());
    PushSubscription::factory()
        .for_owner(&admin)
        .create()
        .endpoint("https://web.push.apple.com/new-phone")
        .public_key(Some(TEST_P256DH.to_owned()))
        .auth_token(Some(TEST_AUTH.to_owned()))
        .await?;

    service.send_to_admin(&AdminPush::test()).await?;
    mail.assert_queued_times::<PushesStoppedMail>(2);

    drop(http);
    Ok(())
}

#[laravel::test(app = push_app)]
async fn expired_push_stays_quiet_when_another_subscription_remains(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().email("daniel@example.com").await?;

    PushSubscription::factory()
        .for_owner(&admin)
        .create()
        .endpoint("https://web.push.apple.com/old-phone")
        .public_key(Some(TEST_P256DH.to_owned()))
        .auth_token(Some(TEST_AUTH.to_owned()))
        .await?;
    PushSubscription::factory()
        .for_owner(&admin)
        .create()
        .endpoint("https://web.push.apple.com/new-phone")
        .public_key(Some(TEST_P256DH.to_owned()))
        .auth_token(Some(TEST_AUTH.to_owned()))
        .await?;

    let _http = client::fake()
        .with("web.push.apple.com/old-phone", 404)
        .with("web.push.apple.com/new-phone", 201);

    let service = app.resolve::<WebPushService>().await;
    service.send_to_admin(&AdminPush::test()).await?;

    assert_eq!(PushSubscription::count_for_user(&admin).await?, 1);
    mail.assert_nothing_sent();

    Ok(())
}

#[laravel::test(app = push_app)]
async fn non_expired_push_failure_reports_error_without_emailing(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().email("daniel@example.com").await?;

    PushSubscription::factory()
        .for_owner(&admin)
        .create()
        .endpoint("https://web.push.apple.com/device")
        .public_key(Some(TEST_P256DH.to_owned()))
        .auth_token(Some(TEST_AUTH.to_owned()))
        .await?;

    let _http = client::fake().with("web.push.apple.com/*", client::response().status(403).body("Forbidden"));

    app.post("/api/_test/send-admin-push")
        .await
        .assert_no_content()
        .assert_reported::<PushDeliveryError>();

    assert_eq!(PushSubscription::count_for_user(&admin).await?, 1);
    mail.assert_nothing_sent();

    Ok(())
}

#[laravel::test(app = push_app)]
async fn failed_job_alert_throttles_to_once_per_15_minutes(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();

    notify_failed_job("ProcessStripeEvent", "Stripe said no").await?;
    notify_failed_job("OrderConfirmation", "Resend down").await?;

    mail.assert_sent_times::<JobFailedAlertMail>(1);
    mail.assert_sent_where::<JobFailedAlertMail>(|sent| {
        sent.has_to("daniel@example.com")
            && sent.mailable().job_name == "ProcessStripeEvent"
            && sent.mailable().reason == "Stripe said no"
    });

    app.travel(16.minutes());
    notify_failed_job("ProcessStripeEvent", "Still down").await?;
    mail.assert_sent_times::<JobFailedAlertMail>(2);

    Ok(())
}

#[laravel::test(app = push_app_without_admin_email)]
async fn failed_job_alert_stays_quiet_without_admin_email(_app: Application) -> laravel::Result<()> {
    let mail = mail::fake();

    notify_failed_job("ProcessStripeEvent", "Stripe said no").await?;

    mail.assert_nothing_sent();
    Ok(())
}
