use laravel::container::Inject;
use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::queue::{Attempt, Queueable, job};

use crate::actions::conversations::{extract_twilio_error_code, is_opted_out_error};
use crate::models::{SmsMessage, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::quiet_hours::QuietHours;

#[derive(Queueable)]
pub struct SendOrderConfirmationText {
    pub message_id: i64,
    #[serde(default)]
    pub even_in_quiet_hours: bool,
}

#[job(retry_for = 24.hours(), max_errors = 5, backoff = [10.seconds(), 30.seconds(), 60.seconds(), 120.seconds()])]
impl SendOrderConfirmationText {
    const LONGEST_DELAY_SECONDS: i64 = 15 * 60;

    pub async fn handle(self, sms: Inject<dyn SmsGateway>, attempt: &Attempt) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let due_at = if self.even_in_quiet_hours {
            now
        } else {
            QuietHours::next_sending_time(now)?
        };

        if due_at > now {
            let delay_seconds = due_at
                .duration_since(now)
                .as_secs()
                .clamp(1, Self::LONGEST_DELAY_SECONDS);
            attempt.release(delay_seconds.seconds());
            return Ok(());
        }

        let message_id = self.message_id;
        let claimed = db::transaction(async |_| {
            let Some(mut message) = SmsMessage::query()
                .filter(
                    SmsMessage::id.eq(message_id)
                        & SmsMessage::is_order_confirmation.eq(true)
                        & SmsMessage::status.eq(SmsStatus::Queued),
                )
                .lock_for_update()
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

        let Some(mut message) = claimed else {
            return Ok(());
        };

        let subscriber = match message.subscriber_id {
            Some(subscriber_id) => Subscriber::find(subscriber_id).await?,
            None => None,
        };

        if let Some(ref sub) = subscriber
            && !sub.is_subscribed()
        {
            update!(message {
                status: SmsStatus::Skipped,
            })
            .await?;
            return Ok(());
        }

        match sms.send(&message.to, &message.body).await {
            Ok(sent) => {
                message.mark_sent(&sent.sid, sent.segments).await?;
            }
            Err(err) => {
                let error_code = extract_twilio_error_code(&err);
                message.mark_failed(error_code).await?;

                if is_opted_out_error(&err, error_code)
                    && let Some(mut sub) = subscriber
                {
                    sub.opt_out().await?;
                }
            }
        }

        Ok(())
    }

    pub async fn failed(self, _error: &laravel::Error) -> laravel::Result<()> {
        SmsMessage::query()
            .filter(
                SmsMessage::id.eq(self.message_id) & SmsMessage::status.is_in([SmsStatus::Queued, SmsStatus::Sending]),
            )
            .update()
            .status(SmsStatus::Failed)
            .await?;

        Ok(())
    }
}
