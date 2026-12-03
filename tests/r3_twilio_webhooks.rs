use laravel::http::middleware::SpoofMethods;
use laravel::queue;
use laravel::routing::Router;
use laravel::testing::prelude::*;

use app::http::handlers::webhooks_twilio;
use app::http::middleware::validate_twilio_signature::{compute_twilio_signature, validate_twilio_signature};
use app::jobs::send_admin_push::SendAdminPushJob;
use app::models::{ConversationState, SmsDirection, SmsMessage, SmsStatus, Subscriber, User};

const TWILIO_TOKEN: &str = "twilio-auth-token";
const BASE_URL: &str = "https://fergusonlivestock.com.au";

fn register_twilio_routes(route: &mut Router) {
    route
        .post("/webhooks/twilio/status", webhooks_twilio::status)
        .middleware(validate_twilio_signature);
    route
        .post("/webhooks/twilio/inbound", webhooks_twilio::inbound)
        .middleware(validate_twilio_signature);
}

fn twilio_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_URL", BASE_URL),
            ("SHOP_URL", BASE_URL),
            ("SHOP_ADMIN_EMAIL", "daniel@example.com"),
            ("TWILIO_AUTH_TOKEN", TWILIO_TOKEN),
        ])
        .with_routing(|routing, _| {
            routing
                .web(app::http::handlers::admin::routes)
                .api(register_twilio_routes);
        })
        .create()
}

fn twilio_app_without_token() -> Application {
    app::testing::configure_slice()
        .with_envs([("APP_URL", BASE_URL), ("TWILIO_AUTH_TOKEN", "")])
        .with_routing(|routing, _| {
            routing
                .web(app::http::handlers::admin::routes)
                .api(register_twilio_routes);
        })
        .create()
}

fn twilio_app_without_spoof_methods() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", BASE_URL),
            ("SHOP_URL", BASE_URL),
            ("SHOP_ADMIN_EMAIL", "daniel@example.com"),
            ("TWILIO_AUTH_TOKEN", TWILIO_TOKEN),
        ])
        .with_middleware(|middleware, _| {
            middleware.remove::<SpoofMethods>();
        })
        .create()
}

fn encode_form(params: &[(&str, &str)]) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for &(k, v) in params {
        ser.append_pair(k, v);
    }
    ser.finish()
}

async fn post_signed(app: &Application, path: &str, params: &[(&str, &str)]) -> laravel::testing::TestResponse {
    let full_url = format!("{BASE_URL}{path}");
    let sig = compute_twilio_signature(TWILIO_TOKEN, &full_url, params);
    let body = encode_form(params);

    app.post(path)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-twilio-signature", &sig)
        .body(body)
        .await
}

#[laravel::test(app = twilio_app)]
async fn refuses_unsigned_and_tampered_twilio_webhooks(app: Application) -> laravel::Result<()> {
    let message = SmsMessage::factory()
        .create()
        .twilio_sid(Some("SM123".to_owned()))
        .await?;
    let body = encode_form(&[("MessageSid", "SM123"), ("MessageStatus", "delivered")]);

    app.post("/api/webhooks/twilio/status")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body.clone())
        .await
        .assert_forbidden();

    app.post("/api/webhooks/twilio/inbound")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-twilio-signature", "bm90IHRoZSByaWdodCBzaWduYXR1cmU=")
        .body(body)
        .await
        .assert_forbidden();

    assert_eq!(SmsMessage::find_or_fail(message.id).await?.status, SmsStatus::Sent);
    assert_eq!(SmsMessage::query().count().await?, 1);

    Ok(())
}

#[laravel::test(app = twilio_app_without_token)]
async fn refuses_all_requests_when_twilio_auth_token_is_blank(app: Application) -> laravel::Result<()> {
    let message = SmsMessage::factory()
        .create()
        .twilio_sid(Some("SM123".to_owned()))
        .await?;

    post_signed(
        &app,
        "/api/webhooks/twilio/status",
        &[("MessageSid", "SM123"), ("MessageStatus", "delivered")],
    )
    .await
    .assert_forbidden();

    assert_eq!(SmsMessage::find_or_fail(message.id).await?.status, SmsStatus::Sent);

    Ok(())
}

#[laravel::test(app = twilio_app)]
async fn status_webhook_updates_monotonically_and_opts_out_on_21610(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let subscriber = Subscriber::factory().create().await?;
    let delivered_msg = SmsMessage::factory()
        .create()
        .twilio_sid(Some("SMdeliv".to_owned()))
        .await?;

    post_signed(
        &app,
        "/api/webhooks/twilio/status",
        &[("MessageSid", "SMdeliv"), ("MessageStatus", "delivered")],
    )
    .await
    .assert_no_content();

    let updated = SmsMessage::find_or_fail(delivered_msg.id).await?;
    assert_eq!(updated.status, SmsStatus::Delivered);
    assert!(updated.delivered_at.is_some());

    // Out-of-order "sent" does not regress "delivered"
    post_signed(
        &app,
        "/api/webhooks/twilio/status",
        &[("MessageSid", "SMdeliv"), ("MessageStatus", "sent")],
    )
    .await
    .assert_no_content();
    assert_eq!(
        SmsMessage::find_or_fail(delivered_msg.id).await?.status,
        SmsStatus::Delivered
    );

    // 21610 failure opts out subscriber
    let blocked_msg = SmsMessage::factory()
        .create()
        .subscriber_id(Some(subscriber.id))
        .contact_phone(&subscriber.phone)
        .to(&subscriber.phone)
        .twilio_sid(Some("SMblocked".to_owned()))
        .await?;

    post_signed(
        &app,
        "/api/webhooks/twilio/status",
        &[
            ("MessageSid", "SMblocked"),
            ("MessageStatus", "undelivered"),
            ("ErrorCode", "21610"),
        ],
    )
    .await
    .assert_no_content();

    let blocked = SmsMessage::find_or_fail(blocked_msg.id).await?;
    assert_eq!(blocked.status, SmsStatus::Undelivered);
    assert_eq!(blocked.error_code, Some(21610));
    assert!(!Subscriber::find_or_fail(subscriber.id).await?.is_subscribed());

    // Unknown MessageSid returns 204
    post_signed(
        &app,
        "/api/webhooks/twilio/status",
        &[("MessageSid", "SMunknown"), ("MessageStatus", "delivered")],
    )
    .await
    .assert_no_content();

    Ok(())
}

#[laravel::test(app = twilio_app)]
async fn inbound_webhook_stores_replies_handles_opt_keywords_and_pushes_admin(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let admin = User::factory().create().email("daniel@example.com").await?;
    let jess = Subscriber::factory()
        .create()
        .first_name(Some("Jess".to_owned()))
        .phone("+61412345678")
        .await?;

    ConversationState::mark_done(&jess.phone).await?;

    // Valid inbound message clears done_at and pushes admin notification once
    let res = post_signed(
        &app,
        "/api/webhooks/twilio/inbound",
        &[
            ("MessageSid", "SMreply1"),
            ("From", "0412 345 678"),
            ("To", "+61400000000"),
            ("Body", "Can I swap to Thursday pickup?"),
            ("NumSegments", "1"),
        ],
    )
    .await;
    res.assert_ok()
        .assert_header_contains("content-type", "text/xml")
        .assert_see_html("<Response/>");

    let stored = SmsMessage::first_where(SmsMessage::twilio_sid.eq("SMreply1"))
        .await?
        .expect("inbound saved");
    assert_eq!(stored.direction, SmsDirection::Inbound);
    assert_eq!(stored.status, SmsStatus::Received);
    assert_eq!(stored.contact_phone, "+61412345678");
    assert_eq!(stored.subscriber_id, Some(jess.id));
    assert!(stored.read_at.is_none());

    let state = ConversationState::first_where(ConversationState::contact_phone.eq(&jess.phone))
        .await?
        .expect("state");
    assert!(state.done_at.is_none());

    queue.assert_pushed_where::<SendAdminPushJob>(|job| {
        job.title == "Jess" && job.body == "Can I swap to Thursday pickup?"
    });

    // Duplicate MessageSid does not create another row or push again
    post_signed(
        &app,
        "/api/webhooks/twilio/inbound",
        &[
            ("MessageSid", "SMreply1"),
            ("From", "0412 345 678"),
            ("To", "+61400000000"),
            ("Body", "Can I swap to Thursday pickup?"),
        ],
    )
    .await
    .assert_ok();

    assert_eq!(SmsMessage::query().count().await?, 1);
    queue.assert_pushed_times::<SendAdminPushJob>(1);

    // Untrimmed STOP preserves raw Body and opts out without pushing
    post_signed(
        &app,
        "/api/webhooks/twilio/inbound",
        &[
            ("MessageSid", "SMstop1"),
            ("From", &jess.phone),
            ("To", "+61400000000"),
            ("Body", "Stop please \n"),
        ],
    )
    .await
    .assert_ok();

    let stop_msg = SmsMessage::first_where(SmsMessage::twilio_sid.eq("SMstop1"))
        .await?
        .expect("stop saved");
    assert_eq!(stop_msg.body, "Stop please \n");
    assert!(!Subscriber::find_or_fail(jess.id).await?.is_subscribed());
    queue.assert_pushed_times::<SendAdminPushJob>(1);

    // START opts back in with text reply consent wording without pushing
    post_signed(
        &app,
        "/api/webhooks/twilio/inbound",
        &[
            ("MessageSid", "SMstart1"),
            ("From", &jess.phone),
            ("To", "+61400000000"),
            ("Body", "START"),
        ],
    )
    .await
    .assert_ok();

    let jess_after = Subscriber::find_or_fail(jess.id).await?;
    assert!(jess_after.is_subscribed());
    assert_eq!(jess_after.consent_source, "text reply");
    assert_eq!(jess_after.consent_wording, Subscriber::TEXT_REPLY_CONSENT_WORDING);
    assert!(jess_after.consent_ip.is_none());
    queue.assert_pushed_times::<SendAdminPushJob>(1);

    let _ = admin;
    Ok(())
}

#[laravel::test(app = twilio_app_without_spoof_methods)]
async fn validate_twilio_signature_loads_body_without_spoof_methods_and_preserves_raw_params(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake();
    let _admin = User::factory().create().email("daniel@example.com").await?;
    let subscriber = Subscriber::factory()
        .create()
        .first_name(Some("Sam".to_owned()))
        .phone("+61412345678")
        .await?;

    let raw_body_text = "  Yes please, 2kg!  \n";
    let params = [
        ("MessageSid", "SMuntrimmed1"),
        ("From", "+61412345678"),
        ("To", "+61400000000"),
        ("Body", raw_body_text),
    ];
    let encoded = encode_form(&params);
    let path = "/api/webhooks/twilio/inbound";
    let full_url = format!("{BASE_URL}{path}");
    let valid_sig = compute_twilio_signature(TWILIO_TOKEN, &full_url, &params);

    // Unsigned non-empty form POST is rejected
    app.post(path)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(encoded.clone())
        .await
        .assert_forbidden();

    // Tampered non-empty form POST (signature computed over different params) is rejected
    let tampered_body = encode_form(&[
        ("MessageSid", "SMuntrimmed1"),
        ("From", "+61412345678"),
        ("To", "+61400000000"),
        ("Body", "Tampered message"),
    ]);
    app.post(path)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-twilio-signature", &valid_sig)
        .body(tampered_body)
        .await
        .assert_forbidden();

    assert_eq!(SmsMessage::query().count().await?, 0);

    // Validly signed non-empty form POST succeeds when SpoofMethods did not pre-load input
    app.post(path)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-twilio-signature", &valid_sig)
        .body(encoded)
        .await
        .assert_ok()
        .assert_see_html("<Response/>");

    let stored = SmsMessage::first_where(SmsMessage::twilio_sid.eq("SMuntrimmed1"))
        .await?
        .expect("inbound message saved");
    assert_eq!(stored.subscriber_id, Some(subscriber.id));
    assert_eq!(stored.from, "+61412345678");
    assert_eq!(stored.body, raw_body_text);

    queue.assert_pushed_where::<SendAdminPushJob>(|job| job.title == "Sam" && job.body == raw_body_text);

    Ok(())
}
