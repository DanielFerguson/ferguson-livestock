use laravel::container::Inject;
use laravel::db;
use laravel::model::update;
use laravel::queue::Queueable;
use laravel::rate_limit::{self, Limit};
use laravel::time::{Timestamp, ToSpan};
use laravel::workflow::{Run, workflow};

use crate::config::services::TwilioConfig;
use crate::jobs::send_broadcast_messages::send_claimed_broadcast_message;
use crate::models::{SmsMessage, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::text::SmsText;

#[derive(Queueable)]
pub struct SignUpConfirmationWorkflow {
    pub subscriber_id: i64,
    #[serde(default)]
    pub send_at: Option<Timestamp>,
}

impl SignUpConfirmationWorkflow {
    pub const BODY: &'static str = "You're on the wait list. We'll text you from this number when the next drop opens.";
    const DAILY_LIMIT_KEY: &'static str = "sign-up-confirmations";

    /// Queue the confirmation text for a newly created waitlist subscriber.
    pub async fn queue_for(subscriber: &Subscriber, is_new: bool) -> laravel::Result<bool> {
        let config = laravel::config();
        let twilio = config.section::<TwilioConfig>();
        if !is_new || twilio.sid().is_none() {
            return Ok(false);
        }

        if twilio.confirmations_per_day == 0 {
            tracing::warn!(
                subscriber_id = subscriber.id,
                "The daily limit on sign-up confirmation texts was reached, so one was skipped."
            );
            return Ok(false);
        }

        if rate_limit::attempt(Self::DAILY_LIMIT_KEY, Limit::per_day(twilio.confirmations_per_day))
            .await?
            .is_err()
        {
            tracing::warn!(
                subscriber_id = subscriber.id,
                "The daily limit on sign-up confirmation texts was reached, so one was skipped."
            );
            return Ok(false);
        }

        Self::queue_if_needed(subscriber).await
    }

    /// Queue the confirmation text unless they've opted out or already have one, sent or waiting.
    pub async fn queue_if_needed(subscriber: &Subscriber) -> laravel::Result<bool> {
        if !subscriber.is_subscribed() {
            return Ok(false);
        }

        let subscriber_id = subscriber.id;
        let phone = subscriber.phone.as_str();
        let from = laravel::config()
            .section::<TwilioConfig>()
            .from()
            .unwrap_or_default()
            .to_owned();
        let body = SmsText::for_broadcast(Self::BODY).text;
        let now = laravel::now().timestamp();

        let inserted: Option<i64> = db::query!(
            "INSERT INTO sms_messages (subscriber_id, contact_phone, direction, \"to\", \"from\", body, status, is_sign_up_confirmation, is_order_confirmation, created_at, updated_at)
             VALUES ({subscriber_id}, {phone}, 'outbound', {phone}, {from}, {body}, 'queued', true, false, {now}, {now})
             ON CONFLICT (subscriber_id) WHERE is_sign_up_confirmation DO NOTHING
             RETURNING id"
        )
        .scalar()
        .await?;

        if inserted.is_none() {
            return Ok(false);
        }

        let next = QuietHours::next_sending_time(now)?;
        let send_at = (next > now).then_some(next);

        Self { subscriber_id, send_at }
            .start()
            .unique(format!("sms.sign_up_confirmation.{subscriber_id}"))
            .attribute("subscriber_id", subscriber_id.to_string())
            .await?;

        Ok(true)
    }
}

#[workflow(name = "sms.sign_up_confirmation")]
impl SignUpConfirmationWorkflow {
    pub async fn handle(self, run: &Run, sms: Inject<dyn SmsGateway>) -> laravel::Result<()> {
        if let Some(send_at) = self.send_at {
            run.sleep_until(send_at).await?;
        }

        run.step("send sms", deliver_sign_up_confirmation(self.subscriber_id, &*sms))
            .tries(5)
            .backoff([10.seconds(), 30.seconds(), 60.seconds(), 120.seconds()])
            .await?;

        Ok(())
    }

    pub async fn failed(self, _error: &laravel::Error) -> laravel::Result<()> {
        SmsMessage::query()
            .filter(
                SmsMessage::subscriber_id.eq(self.subscriber_id)
                    & SmsMessage::is_sign_up_confirmation.eq(true)
                    & SmsMessage::status.is_in([SmsStatus::Queued, SmsStatus::Sending]),
            )
            .update()
            .status(SmsStatus::Failed)
            .await?;

        Ok(())
    }
}

async fn deliver_sign_up_confirmation(subscriber_id: i64, sms: &dyn SmsGateway) -> laravel::Result<()> {
    let claimed = db::transaction(async |_| {
        let Some(mut message) = SmsMessage::query()
            .filter(
                SmsMessage::subscriber_id.eq(subscriber_id)
                    & SmsMessage::is_sign_up_confirmation.eq(true)
                    & SmsMessage::status.eq(SmsStatus::Queued),
            )
            .lock_for_update()
            .skip_locked()
            .first()
            .await?
        else {
            return Ok(None);
        };

        update!(message {
            status: SmsStatus::Sending,
        })
        .await?;

        Ok(Some(message))
    })
    .await?;

    if let Some(mut message) = claimed {
        send_claimed_broadcast_message(&mut message, sms).await?;
    }

    Ok(())
}
