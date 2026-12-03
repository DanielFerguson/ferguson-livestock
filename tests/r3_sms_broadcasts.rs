use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use laravel::db::Json;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::{queue, workflow};

use app::actions::broadcasts::{self, SaveBroadcastInput};
use app::actions::{conversations, order_texts};
use app::jobs::send_broadcast_messages::SendBroadcastMessages;
use app::models::{
    BroadcastAudience, BroadcastStatus, ConversationFilter, DeliveryMethod, Drop, Order, OrderStatus, Product,
    SmsBroadcast, SmsDirection, SmsMessage, SmsStatus, Subscriber,
};
use app::services::sms_gateway::{FakeSmsGateway, SentSms, SmsGateway};
use app::services::twilio_gateway::TwilioSmsGateway;
use app::sms::broadcast_preview::BroadcastPreview;
use app::sms::conversation_list::ConversationList;
use app::sms::drop_announcement::DropAnnouncement;
use app::sms::opt_keywords::{OptInKeywords, OptOutKeywords};
use app::sms::order_confirmation_text::OrderConfirmationText;
use app::sms::quiet_hours::QuietHours;
use app::sms::subscriber_stats::SubscriberStats;
use app::sms::text::SmsText;
use app::sms::twilio_errors::TwilioErrors;
use app::support::errors::{DomainError, TWILIO_RECIPIENT_OPTED_OUT};
use app::workflows::{
    OrderConfirmationTextWorkflow, ScheduledBroadcastWorkflow, SendNow, SignUpConfirmationWorkflow, send_now_token,
};

fn configured_app() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_SHORT_DOMAIN", "fergs.au"),
            ("SHOP_ADMIN_PHONE", "+61412000999"),
            ("TWILIO_ACCOUNT_SID", "AC123"),
            ("TWILIO_AUTH_TOKEN", "secret"),
            ("TWILIO_FROM_NUMBER", "+61400000000"),
            ("TWILIO_CONFIRMATIONS_PER_DAY", "2"),
        ])
        .create()
}

fn single_confirmation_limit_app() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_URL", "https://fergusonlivestock.com.au"),
            ("TWILIO_ACCOUNT_SID", "AC123"),
            ("TWILIO_AUTH_TOKEN", "secret"),
            ("TWILIO_FROM_NUMBER", "+61400000000"),
            ("TWILIO_CONFIRMATIONS_PER_DAY", "1"),
        ])
        .create()
}

#[laravel::test]
async fn twilio_gateway_sends_form_request_and_maps_error_codes(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "api.twilio.com/*",
        json!({ "sid": "SM123", "status": "queued", "num_segments": "2" }),
    );

    let gateway = TwilioSmsGateway::new(
        "AC123",
        "secret",
        "+61400000000",
        Some("https://example.test/api/webhooks/twilio/status".to_owned()),
    );

    let sent = gateway.send("+61412345678", "Hello").await?;
    assert_eq!(sent.sid, "SM123");
    assert_eq!(sent.segments, 2);

    http.assert_sent(|req| {
        req.url() == "https://api.twilio.com/2010-04-01/Accounts/AC123/Messages.json"
            && req.data()["To"] == "+61412345678"
            && req.data()["From"] == "+61400000000"
            && req.data()["Body"] == "Hello"
            && req.data()["StatusCallback"] == "https://example.test/api/webhooks/twilio/status"
    });

    drop(http);

    let _error_http = client::fake().with(
        "api.twilio.com/*",
        client::response().status(400).json(json!({
            "code": 21610,
            "message": "Attempt to send to unsubscribed recipient",
            "status": 400
        })),
    );

    let err = gateway
        .send("+61412345678", "Hello")
        .await
        .expect_err("expected 21610 refusal");
    let domain = err.downcast_ref::<DomainError>().expect("DomainError::SmsNotSent");
    assert!(domain.recipient_opted_out());

    Ok(())
}

#[laravel::test]
async fn sms_text_quiet_hours_and_keywords_behave_as_expected(_app: Application) -> laravel::Result<()> {
    // GSM-7 vs UCS-2 and extension character math
    let gsm = SmsText::new("Hello ^world");
    assert!(gsm.is_gsm());
    assert_eq!(gsm.length(), 13); // '^' takes 2 places
    assert_eq!(gsm.segments(), 1);

    let ucs2 = SmsText::new("Hello 🐄");
    assert!(!ucs2.is_gsm());
    assert_eq!(ucs2.characters_outside_alphabet(), vec!["🐄".to_owned()]);
    assert_eq!(ucs2.length(), 8); // surrogate pair counts as 2 UTF-16 code units

    let tidied = SmsText::for_broadcast("“Don’t miss out”… — see you soon!\r\n");
    assert!(tidied.is_gsm());
    assert_eq!(
        tidied.text,
        "Ferguson Livestock: \"Don't miss out\"... - see you soon!\nReply STOP to opt out"
    );

    // Quiet hours: 8pm - 8am Melbourne (AEDT +11 in Nov)
    let seven_fifty_nine_pm: Timestamp = "2026-11-02T19:59:00+11:00".parse()?;
    let eight_pm: Timestamp = "2026-11-02T20:00:00+11:00".parse()?;
    let seven_fifty_nine_am: Timestamp = "2026-11-03T07:59:00+11:00".parse()?;
    let eight_am: Timestamp = "2026-11-03T08:00:00+11:00".parse()?;

    assert!(!QuietHours::contains(seven_fifty_nine_pm));
    assert!(QuietHours::contains(eight_pm));
    assert!(QuietHours::contains(seven_fifty_nine_am));
    assert!(!QuietHours::contains(eight_am));

    assert_eq!(QuietHours::next_sending_time(eight_pm)?, eight_am);
    assert_eq!(QuietHours::next_sending_time(seven_fifty_nine_am)?, eight_am);
    assert_eq!(QuietHours::next_sending_time(eight_am)?, eight_am);

    // Keywords & error messages
    assert!(OptOutKeywords::matches("Stop please \n"));
    assert!(OptOutKeywords::matches("Don't text me"));
    assert!(!OptOutKeywords::matches("Never stop doing beef drops!"));
    assert!(OptInKeywords::matches("START"));
    assert!(OptInKeywords::matches("Unstop!"));
    assert!(!OptInKeywords::matches("When does the next drop start?"));
    assert_eq!(
        TwilioErrors::explain(Some(21610)).as_deref(),
        Some("They replied STOP to Twilio")
    );

    Ok(())
}

#[laravel::test(app = configured_app)]
async fn drop_announcement_and_broadcast_preview_format_cleanly(_app: Application) -> laravel::Result<()> {
    let opens_at: Timestamp = "2026-10-10T09:00:00+11:00".parse()?;
    let drop = Drop::factory().create().opens_at(opens_at).await?;

    assert_eq!(
        DropAnnouncement::body_for(&drop),
        "Our next beef drop opens Saturday 10 October at 9am. Order at fergusonlivestock.com.au/order"
    );

    Subscriber::factory().count(2).create().await?;
    let broadcast = SmsBroadcast::factory()
        .create()
        .body("Our next beef drop is open now! Order 🐄")
        .await?;

    let preview = BroadcastPreview::of(&broadcast).await?;
    assert_eq!(preview.recipients, 2);
    assert_eq!(preview.segments, 2);
    assert_eq!(preview.estimated_cost(), 2 * 2 * 8);
    assert!(preview.alphabet_warning().is_some());
    assert_eq!(
        preview.confirmation(),
        "It goes to 2 subscribers as 2 texts each, about $0.32."
    );

    Ok(())
}

#[laravel::test(app = configured_app)]
async fn order_confirmation_text_composes_and_handles_names_and_nights(_app: Application) -> laravel::Result<()> {
    let weekend = Drop::factory()
        .live()
        .create()
        .delivery_days(Json(vec!["2026-11-14".to_owned(), "2026-11-15".to_owned()]))
        .await?;

    let mut pickup = Order::factory()
        .paid()
        .for_(Order::drop, &weekend)
        .create()
        .customer_name(Some("Alec D Carson".to_owned()))
        .phone(Some("+61412345678".to_owned()))
        .await?;
    pickup.load(Order::drop).await?;

    let text = OrderConfirmationText::for_orders(&[pickup.clone()]);
    assert_eq!(
        text.text,
        format!(
            "Ferguson Livestock: Thanks Alec! Pick up order {} Saturday or Sunday, 10am to 4pm. Address & map: https://fergs.au/{}",
            pickup.reference(),
            pickup.access_token
        )
    );
    assert!(text.is_gsm());
    assert_eq!(text.segments(), 1);

    let mut delivery = Order::factory()
        .paid()
        .delivery(Some("2026-11-15".parse()?))
        .for_(Order::drop, &weekend)
        .create()
        .customer_name(Some("Paul Clarke".to_owned()))
        .phone(Some("+61412345678".to_owned()))
        .await?;
    delivery.load(Order::drop).await?;

    assert_eq!(
        OrderConfirmationText::for_orders(&[delivery.clone()]).text,
        format!(
            "Ferguson Livestock: Thanks Paul! We'll deliver order {} on Sunday after 4pm. Details: https://fergs.au/{}",
            delivery.reference(),
            delivery.access_token
        )
    );

    // Non-GSM name drops to plain "Thanks!" so it fits in 1 SMS segment
    let mut non_gsm = Order::factory()
        .paid()
        .for_(Order::drop, &weekend)
        .create()
        .customer_name(Some("Zoë Smith".to_owned()))
        .phone(Some("+61412345678".to_owned()))
        .await?;
    non_gsm.load(Order::drop).await?;
    let non_gsm_text = OrderConfirmationText::for_orders(&[non_gsm]);
    assert!(non_gsm_text.text.starts_with("Ferguson Livestock: Thanks! Pick up"));
    assert!(non_gsm_text.is_gsm());
    assert_eq!(non_gsm_text.segments(), 1);

    // Multi-order consolidation
    let mut second = Order::factory()
        .paid()
        .for_(Order::drop, &weekend)
        .create()
        .customer_name(Some("MR ELVIS GABOYO".to_owned()))
        .phone(Some("+61412345678".to_owned()))
        .await?;
    second.load(Order::drop).await?;
    let multi = OrderConfirmationText::for_orders(&[pickup.clone(), second]);
    assert!(multi.text.starts_with("Ferguson Livestock: Thanks"));
    assert!(multi.text.contains("your 2 orders"));
    assert!(multi.text.ends_with(&pickup.access_token));

    Ok(())
}

#[laravel::test(app = configured_app)]
async fn order_confirmation_texts_action_and_workflow_respect_quiet_hours_and_rewrites(
    app: Application,
) -> laravel::Result<()> {
    let workflows = workflow::fake();
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);

    let drop = Drop::factory()
        .live()
        .create()
        .delivery_days(Json(vec!["2026-11-14".to_owned(), "2026-11-15".to_owned()]))
        .await?;

    let mut order = Order::factory()
        .paid()
        .delivery(Some("2026-11-14".parse()?))
        .for_(Order::drop, &drop)
        .create()
        .customer_name(Some("Sam Buyer".to_owned()))
        .phone(Some("0412 345 678".to_owned()))
        .await?;

    let message = order_texts::for_paid_order(&order)
        .await?
        .expect("queued confirmation text");
    assert_eq!(message.status, SmsStatus::Queued);
    assert!(message.is_order_confirmation);
    assert_eq!(message.to, "+61412345678");
    assert!(message.body.contains("Saturday"));

    workflows.assert_started_where::<OrderConfirmationTextWorkflow>(|wf| wf.message_id == message.id);

    // Rewrite waiting text when customer changes delivery night
    order.refresh().await?;
    laravel::model::update!(order {
        delivery_day: Some("2026-11-15".parse::<laravel::time::civil::Date>()?),
    })
    .await?;
    order_texts::rewrite_waiting(&order).await?;
    let rewritten = SmsMessage::find_or_fail(message.id).await?;
    assert!(rewritten.body.contains("Sunday"));

    // Preview shows waiting text & eligible orders
    let other = Order::factory()
        .paid()
        .for_(Order::drop, &drop)
        .create()
        .customer_name(Some("Jess".to_owned()))
        .phone(Some("0499888777".to_owned()))
        .await?;
    let preview = order_texts::preview(&drop).await?;
    assert_eq!(preview.waiting.len(), 1);
    assert_eq!(preview.texts.len(), 1);
    assert_eq!(preview.texts[0].order_ids, vec![other.id]);

    std::mem::drop(workflows);

    // Quiet hours: 9pm Melbourne -> waits for 8am (or SendNow)
    app.travel_to("2027-03-10T21:00:00+11:00".parse::<Timestamp>()?);
    let morning = QuietHours::next_sending_time(laravel::now().timestamp())?;
    let token = send_now_token(message.id);
    let run = app
        .workflow(OrderConfirmationTextWorkflow {
            message_id: message.id,
            send_at: Some(morning),
        })
        .claim(&token)
        .await;
    run.assert_waiting_for(&token);
    assert!(sms.sent().is_empty());

    // Daytime: advancing after 8am sends once
    app.travel_to("2027-03-11T10:00:00+11:00".parse::<Timestamp>()?);
    run.advance().await.assert_completed().assert_step_ran("send sms");
    assert_eq!(sms.sent().len(), 1);
    assert_eq!(SmsMessage::find_or_fail(message.id).await?.status, SmsStatus::Sent);

    // Second run is idempotent
    app.workflow(OrderConfirmationTextWorkflow {
        message_id: message.id,
        send_at: None,
    })
    .await
    .assert_completed();
    assert_eq!(sms.sent().len(), 1);

    // Early wake-up during quiet hours via SendNow token sends immediately
    app.travel_to("2027-03-11T21:00:00+11:00".parse::<Timestamp>()?);
    let other_workflows = workflow::fake();
    let other_msg = order_texts::for_paid_order(&other)
        .await?
        .expect("queued second confirmation text");
    other_workflows.assert_started_where::<OrderConfirmationTextWorkflow>(|wf| {
        wf.message_id == other_msg.id && wf.send_at.is_some()
    });
    std::mem::drop(other_workflows);

    let next_morning = QuietHours::next_sending_time(laravel::now().timestamp())?;
    let other_token = send_now_token(other_msg.id);
    let waiting_run = app
        .workflow(OrderConfirmationTextWorkflow {
            message_id: other_msg.id,
            send_at: Some(next_morning),
        })
        .claim(&other_token)
        .await;
    waiting_run.assert_waiting_for(&other_token);
    assert_eq!(sms.sent().len(), 1);

    waiting_run
        .resume(&other_token, SendNow)
        .await
        .assert_completed()
        .assert_step_ran("send sms");
    assert_eq!(sms.sent().len(), 2);
    assert_eq!(SmsMessage::find_or_fail(other_msg.id).await?.status, SmsStatus::Sent);

    Ok(())
}

#[laravel::test(app = configured_app)]
async fn broadcast_lifecycle_and_chunked_sending_work_end_to_end(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-11-02T12:00:00+11:00".parse::<Timestamp>()?);
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);

    let ballarat = Subscriber::factory().create().postcode(Some("3350".to_owned())).await?;
    let creswick = Subscriber::factory().create().postcode(Some("3363".to_owned())).await?;
    let opted_out = Subscriber::factory().unsubscribed().create().await?;

    // broadcasts::save creates draft and validates constraints
    let broadcast = broadcasts::save(
        None,
        SaveBroadcastInput {
            body: Some("  The next drop opens Saturday.  ".to_owned()),
            postcodes: Some(vec!["3350".to_owned(), "3363".to_owned()]),
            ..Default::default()
        },
        None,
    )
    .await?;
    assert_eq!(broadcast.status(), BroadcastStatus::Draft);

    // broadcasts::send_test sends to SHOP_ADMIN_PHONE without recording DB rows
    let test_to = broadcasts::send_test(&*sms, &broadcast).await?;
    assert_eq!(test_to, "+61412000999");
    assert_eq!(sms.sent().len(), 1);
    assert_eq!(SmsMessage::query().count().await?, 0);

    // broadcasts::schedule blocks quiet hours unless acknowledged
    let tonight: Timestamp = "2026-11-02T22:00:00+11:00".parse()?;
    assert!(broadcasts::schedule(broadcast.clone(), tonight, false).await.is_err());

    let workflows = workflow::fake();
    let soon: Timestamp = "2026-11-02T12:30:00+11:00".parse()?;
    let scheduled = broadcasts::schedule(broadcast, soon, false).await?;
    assert_eq!(scheduled.status(), BroadcastStatus::Scheduled);
    workflows.assert_started_where::<ScheduledBroadcastWorkflow>(|wf| {
        wf.broadcast_id == scheduled.id && wf.scheduled_for == soon
    });

    let unscheduled = broadcasts::unschedule(scheduled).await?;
    assert_eq!(unscheduled.status(), BroadcastStatus::Draft);
    drop(workflows);

    // broadcasts::send_now queues messages & sends via SendBroadcastMessages
    let mut to_send = unscheduled;
    let queued_count = broadcasts::send_now(&mut to_send, false).await?;
    assert_eq!(queued_count, 2);
    to_send.refresh().await?;
    assert_eq!(to_send.status(), BroadcastStatus::Sent);
    assert_eq!(sms.sent().len(), 3); // 1 test + 2 subscribers

    // Opted-out subscriber never received a text
    assert!(
        !SmsMessage::query()
            .filter(SmsMessage::subscriber_id.eq(opted_out.id))
            .exists()
            .await?
    );

    // Second broadcasts::start is a no-op returning None
    assert_eq!(broadcasts::start(&mut to_send).await?, None);
    assert_eq!(sms.sent().len(), 3);

    // 21610 refusal opts out subscriber while continuing with other recipients
    let mut refusing = SmsBroadcast::factory().create().await?;
    sms.fail_next("Opted out", Some(TWILIO_RECIPIENT_OPTED_OUT));
    let _ = broadcasts::save(
        Some(refusing.clone()),
        SaveBroadcastInput {
            subscriber_ids: Some(vec![ballarat.id, creswick.id]),
            ..Default::default()
        },
        None,
    )
    .await?;
    refusing.refresh().await?;
    broadcasts::start(&mut refusing).await?;
    assert!(!Subscriber::find_or_fail(ballarat.id).await?.is_subscribed());
    assert!(Subscriber::find_or_fail(creswick.id).await?.is_subscribed());

    Ok(())
}

struct SlowGateway {
    sent: Mutex<Vec<String>>,
    app: Application,
}

#[async_trait]
impl SmsGateway for SlowGateway {
    async fn send(&self, to: &str, _body: &str) -> laravel::Result<SentSms> {
        self.sent.lock().unwrap().push(to.to_owned());
        self.app.travel(50.seconds());
        Ok(SentSms {
            sid: format!("SMslow{}", self.sent.lock().unwrap().len()),
            segments: 1,
        })
    }
}

#[laravel::test(app = configured_app)]
async fn send_broadcast_messages_hands_over_after_45_seconds(app: Application) -> laravel::Result<()> {
    let slow = Arc::new(SlowGateway {
        sent: Mutex::new(Vec::new()),
        app: app.clone(),
    });
    app.swap_as(Arc::clone(&slow) as Arc<dyn SmsGateway>);
    let queue = queue::fake();

    Subscriber::factory().count(3).create().await?;
    let mut broadcast = SmsBroadcast::factory().create().await?;
    broadcasts::start(&mut broadcast).await?;

    app.job(SendBroadcastMessages {
        broadcast_id: broadcast.id,
    })
    .await
    .assert_succeeded();

    assert_eq!(slow.sent.lock().unwrap().len(), 1);
    broadcast.refresh().await?;
    assert_eq!(broadcast.status(), BroadcastStatus::Sending);
    queue.assert_pushed_times::<SendBroadcastMessages>(2);

    Ok(())
}

#[laravel::test(app = configured_app)]
async fn send_scheduled_command_starts_due_and_times_upcoming(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-11-02T12:00:00+11:00".parse::<Timestamp>()?);
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);
    let queue = queue::fake();
    let workflows = workflow::fake();

    Subscriber::factory().create().await?;
    let mut due = SmsBroadcast::factory()
        .scheduled(laravel::now().minus(1.minute()).timestamp())
        .create()
        .await?;
    let mut upcoming = SmsBroadcast::factory()
        .scheduled(laravel::now().plus(50.minutes()).timestamp())
        .create()
        .await?;
    let mut later = SmsBroadcast::factory()
        .scheduled(laravel::now().plus(3.hours()).timestamp())
        .create()
        .await?;

    app.command("sms:send-scheduled").await.assert_successful();

    due.refresh().await?;
    upcoming.refresh().await?;
    later.refresh().await?;
    assert!(due.started_at.is_some());
    assert!(upcoming.started_at.is_none());
    assert!(later.started_at.is_none());

    queue.assert_pushed_where::<SendBroadcastMessages>(|job| job.broadcast_id == due.id);
    workflows.assert_started_times::<ScheduledBroadcastWorkflow>(1);
    workflows.assert_started_where::<ScheduledBroadcastWorkflow>(|wf| wf.broadcast_id == upcoming.id);

    Ok(())
}

#[laravel::test(app = configured_app)]
async fn scheduled_broadcast_workflow_sleeps_until_due_and_skips_when_unscheduled(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2026-11-02T12:00:00+11:00".parse::<Timestamp>()?);
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);
    let queue = queue::fake();

    Subscriber::factory().create().await?;
    let scheduled_for = laravel::now().plus(30.minutes()).timestamp();
    let mut due_broadcast = SmsBroadcast::factory().scheduled(scheduled_for).create().await?;
    let mut cancelled_broadcast = SmsBroadcast::factory().scheduled(scheduled_for).create().await?;

    let due_run = app
        .workflow(ScheduledBroadcastWorkflow {
            broadcast_id: due_broadcast.id,
            scheduled_for,
        })
        .await;
    due_run.assert_sleeping();

    let cancelled_run = app
        .workflow(ScheduledBroadcastWorkflow {
            broadcast_id: cancelled_broadcast.id,
            scheduled_for,
        })
        .await;
    cancelled_run.assert_sleeping();

    cancelled_broadcast = broadcasts::unschedule(cancelled_broadcast).await?;
    assert_eq!(cancelled_broadcast.status(), BroadcastStatus::Draft);

    app.travel(31.minutes());
    due_run
        .advance()
        .await
        .assert_completed()
        .assert_step_ran("start broadcast");
    cancelled_run
        .advance()
        .await
        .assert_completed()
        .assert_step_ran("start broadcast");

    due_broadcast.refresh().await?;
    cancelled_broadcast.refresh().await?;
    assert!(due_broadcast.started_at.is_some());
    assert!(cancelled_broadcast.started_at.is_none());
    queue.assert_pushed_times::<SendBroadcastMessages>(1);
    queue.assert_pushed_where::<SendBroadcastMessages>(|job| job.broadcast_id == due_broadcast.id);

    Ok(())
}

#[laravel::test(app = single_confirmation_limit_app)]
async fn sign_up_confirmation_enforces_daily_limit_and_quiet_hours(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-11-02T10:00:00+11:00".parse::<Timestamp>()?);
    let workflows = workflow::fake();
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);

    let first = Subscriber::factory().create().await?;
    let second = Subscriber::factory().create().await?;

    assert!(SignUpConfirmationWorkflow::queue_for(&first, true).await?);
    assert!(!SignUpConfirmationWorkflow::queue_for(&second, true).await?); // daily limit 1 reached
    assert!(SignUpConfirmationWorkflow::queue_if_needed(&second).await?); // admin bypasses daily limit
    assert!(!SignUpConfirmationWorkflow::queue_if_needed(&second).await?); // duplicate prevented by DB unique index
    workflows.assert_started_times::<SignUpConfirmationWorkflow>(2);
    drop(workflows);

    // Quiet hours sleeps until morning
    app.travel_to("2026-11-02T22:00:00+11:00".parse::<Timestamp>()?);
    let morning = QuietHours::next_sending_time(laravel::now().timestamp())?;
    let run = app
        .workflow(SignUpConfirmationWorkflow {
            subscriber_id: first.id,
            send_at: Some(morning),
        })
        .await;
    run.assert_sleeping();
    assert!(sms.sent().is_empty());

    // Morning sends once & daily limit resets next day
    app.travel_to("2026-11-03T10:01:00+11:00".parse::<Timestamp>()?);
    run.advance().await.assert_completed().assert_step_ran("send sms");
    assert_eq!(sms.sent().len(), 1);

    let workflows_next_day = workflow::fake();
    let third = Subscriber::factory().create().await?;
    assert!(SignUpConfirmationWorkflow::queue_for(&third, true).await?);
    workflows_next_day.assert_started_where::<SignUpConfirmationWorkflow>(|wf| wf.subscriber_id == third.id);

    Ok(())
}

#[laravel::test(app = configured_app)]
async fn conversations_send_reply_list_and_subscriber_stats_work(app: Application) -> laravel::Result<()> {
    let sms = Arc::new(FakeSmsGateway::new());
    app.swap_as(Arc::clone(&sms) as Arc<dyn SmsGateway>);

    let sub = Subscriber::factory()
        .create()
        .first_name(Some("Jess".to_owned()))
        .phone("+61412345678")
        .postcode(Some("3350".to_owned()))
        .await?;
    let never_texted = Subscriber::factory().create().phone("+61499111222").await?;

    // Cannot reply if they never texted in
    let err = conversations::send_reply(&*sms, &never_texted.phone, "Hi")
        .await
        .expect_err("cannot reply");
    assert!(err.downcast_ref::<DomainError>().is_some());

    // Inbound message creates conversation
    create!(SmsMessage {
        subscriber_id: Some(sub.id),
        contact_phone: &sub.phone,
        direction: SmsDirection::Inbound,
        to: "+61400000000",
        from: &sub.phone,
        body: "Is Saturday still on?",
        status: SmsStatus::Received,
    })
    .await?;

    assert_eq!(ConversationList::attention_count().await?, 1);
    let counts = ConversationList::counts("").await?;
    assert_eq!(counts.all, 1);
    assert_eq!(counts.needs_reply, 1);
    assert_eq!(counts.unread, 1);

    let summaries = ConversationList::summaries("0412", ConversationFilter::NeedsReply).await?;
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].name.as_deref(), Some("Jess"));

    ConversationList::mark_read(&sub.phone).await?;
    assert_eq!(ConversationList::attention_count().await?, 0);

    let reply = conversations::send_reply(&*sms, &sub.phone, "  Yes, 9am sharp.  ").await?;
    assert_eq!(reply.status, SmsStatus::Sent);
    assert_eq!(reply.body, "Yes, 9am sharp.");

    let thread = ConversationList::thread(&sub.phone).await?;
    assert_eq!(thread.len(), 2);

    let stats = SubscriberStats::summary().await?;
    assert_eq!(stats.subscribed, 2);
    assert_eq!(stats.signups_per_week.len(), 12);
    assert_eq!(stats.top_postcodes[0].postcode, "3350");

    // Ensure non-empty DeliveryMethod import coverage
    let _ = DeliveryMethod::Pickup;
    let _ = OrderStatus::Paid;
    let _ = Product::query().count().await?;
    let _ = BroadcastAudience::default();

    Ok(())
}
