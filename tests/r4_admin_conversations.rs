use app::models::{ConversationState, PushSubscription, SmsDirection, SmsMessage, SmsStatus, Subscriber, User};
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;

const TEST_VAPID_PRIVATE_KEY: &str = "IQ9Ur0ykXoHS9gzfYX0aBjy9lvdrjx_PFUXmie9YRcY";
const TEST_VAPID_PUBLIC_KEY: &str =
    "BMjQIp55pdbU8pfCBKyXcZjlmER_mXt5LqNrN1hrXbdBS5EnhIbMu3Au-RV53iIpztzNXkGI56BFB1udQ8Bq_H4";
const TEST_P256DH: &str = "BH1HTeKM7-NwaLGHEqxeu2IamQaVVLkcsFHPIHmsCnqxcBHPQBprF41bEMOr3O1hUQ2jU1opNEm1F_lZV_sxMP8";
const TEST_AUTH: &str = "sBXU5_tIYz-5w7G2B25BEw";

fn conversations_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
            ("VAPID_PUBLIC_KEY", TEST_VAPID_PUBLIC_KEY),
            ("VAPID_PRIVATE_KEY", TEST_VAPID_PRIVATE_KEY),
            ("VAPID_SUBJECT", "mailto:admin@fergusonlivestock.com.au"),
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

#[laravel::test(app = conversations_app)]
async fn conversations_inbox_marks_read_replies_and_manages_follow_up(app: Application) -> laravel::Result<()> {
    let (_admin, session) = login_verified_admin(&app).await?;
    let _sub = Subscriber::factory()
        .create()
        .first_name(Some("Kate".to_owned()))
        .phone("+61412345678")
        .await?;

    let inbound = create!(SmsMessage {
        direction: SmsDirection::Inbound,
        from: "+61412345678",
        to: "+61400000000",
        body: "Do you deliver to Buninyong?",
        status: SmsStatus::Received,
    })
    .await?;

    // Unopened inbox shows 1 unread conversation.
    app.get("/admin/conversations")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Conversations/Index")
        .has_count("conversations", 1)
        .equals("conversations.0.unread", 1);

    // Opening conversation marks inbound message as read.
    app.get("/admin/conversations?phone=%2B61412345678")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("admin/Conversations/Index")
        .equals("selectedPhone", "+61412345678")
        .has_count("thread", 1);

    let reloaded = SmsMessage::find_or_fail(inbound.id).await?;
    assert!(reloaded.read_at.is_some());

    // Flag follow-up, clear, and mark done.
    app.post("/admin/conversations/follow-up")
        .with_cookies_from(&session)
        .json(json!({ "phone": "+61412345678" }))
        .await
        .assert_redirect();

    let state = ConversationState::first_where(ConversationState::contact_phone.eq("+61412345678"))
        .await?
        .expect("conversation state created");
    assert!(state.follow_up_at.is_some());

    app.post("/admin/conversations/done")
        .with_cookies_from(&session)
        .json(json!({ "phone": "+61412345678" }))
        .await
        .assert_redirect();

    let done_state = ConversationState::first_where(ConversationState::contact_phone.eq("+61412345678"))
        .await?
        .expect("conversation state updated");
    assert!(done_state.done_at.is_some());
    assert!(done_state.follow_up_at.is_none());

    // Reply sends outbound message.
    app.post("/admin/conversations/reply")
        .with_cookies_from(&session)
        .json(json!({
            "phone": "+61412345678",
            "body": "Yes we do deliver to Buninyong!"
        }))
        .await
        .assert_redirect();

    assert!(
        SmsMessage::query()
            .filter(SmsMessage::to.eq("+61412345678") & SmsMessage::direction.eq(SmsDirection::Outbound))
            .exists()
            .await?
    );

    Ok(())
}

#[laravel::test(app = conversations_app)]
async fn push_subscriptions_store_test_and_delete(app: Application) -> laravel::Result<()> {
    let (admin, session) = login_verified_admin(&app).await?;
    let http = client::fake().with("web.push.apple.com/*", 201);

    // Invalid endpoint rejected with 422
    app.post("/admin/push-subscriptions")
        .with_cookies_from(&session)
        .json(json!({
            "endpoint": "http://insecure.example/push",
            "keys": { "p256dh": TEST_P256DH, "auth": TEST_AUTH },
            "contentEncoding": "aes128gcm"
        }))
        .await
        .assert_unprocessable();

    // Valid subscription saved
    app.post("/admin/push-subscriptions")
        .with_cookies_from(&session)
        .json(json!({
            "endpoint": "https://web.push.apple.com/sub-1",
            "keys": { "p256dh": TEST_P256DH, "auth": TEST_AUTH },
            "contentEncoding": "aes128gcm"
        }))
        .await
        .assert_ok()
        .assert_json_path("saved", true);

    assert_eq!(PushSubscription::count_for_user(&admin).await?, 1);

    // Send test push
    app.post("/admin/push-subscriptions/test")
        .with_cookies_from(&session)
        .json(json!({}))
        .await
        .assert_ok()
        .assert_json_path("status", "sent");

    http.assert_sent(|req| req.url() == "https://web.push.apple.com/sub-1");

    // Delete subscription
    app.delete("/admin/push-subscriptions")
        .with_cookies_from(&session)
        .json(json!({ "endpoint": "https://web.push.apple.com/sub-1" }))
        .await
        .assert_ok()
        .assert_json_path("removed", true);

    assert_eq!(PushSubscription::count_for_user(&admin).await?, 0);

    Ok(())
}
