use laravel::container::Inject;
use laravel::db;
use laravel::model::update;
use laravel::queue::Queueable;
use laravel::time::{Timestamp, ToSpan};
use laravel::workflow::{self, Resumed, Run, Token, workflow};
use serde::{Deserialize, Serialize};

use crate::actions::conversations::{extract_twilio_error_code, is_opted_out_error};
use crate::models::{SmsMessage, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::quiet_hours::QuietHours;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendNow;

pub fn send_now_token(message_id: i64) -> Token<SendNow> {
    Token::new(format!("sms.order_confirmation.{message_id}.send_now"))
}

#[derive(Queueable)]
pub struct OrderConfirmationTextWorkflow {
    pub message_id: i64,
    #[serde(default)]
    pub send_at: Option<Timestamp>,
}

impl OrderConfirmationTextWorkflow {
    pub async fn start_for(message_id: i64, even_in_quiet_hours: bool) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let send_at = if even_in_quiet_hours {
            None
        } else {
            let next = QuietHours::next_sending_time(now)?;
            (next > now).then_some(next)
        };

        if send_at.is_some() {
            Self { message_id, send_at }
                .start()
                .unique(format!("sms.order_confirmation.{message_id}"))
                .claim(send_now_token(message_id))
                .attribute("message_id", message_id.to_string())
                .await?;
        } else {
            Self { message_id, send_at }
                .start()
                .unique(format!("sms.order_confirmation.{message_id}"))
                .attribute("message_id", message_id.to_string())
                .await?;
        }

        Ok(())
    }

    /// Wake a workflow sleeping for quiet hours, or start an immediate send if none is waiting.
    pub async fn resume_or_send_now(message_id: i64) -> laravel::Result<()> {
        let resumed = workflow::resume(send_now_token(message_id), SendNow).await?;
        if resumed == Resumed::NotFound {
            Self::start_for(message_id, true).await?;
        }

        Ok(())
    }
}

#[workflow(name = "sms.order_confirmation_text")]
impl OrderConfirmationTextWorkflow {
    pub async fn handle(self, run: &Run, sms: Inject<dyn SmsGateway>) -> laravel::Result<()> {
        if let Some(send_at) = self.send_at {
            let remaining = send_at.duration_since(run.started_at());
            let wait_secs = remaining.as_secs() + i64::from(remaining.subsec_nanos() > 0);
            if wait_secs > 0 {
                let _ = run
                    .wait_for(send_now_token(self.message_id))
                    .timeout(wait_secs.seconds())
                    .await?;
            }
        }

        run.step("send sms", deliver_order_confirmation(self.message_id, &*sms))
            .tries(5)
            .backoff([10.seconds(), 30.seconds(), 60.seconds(), 120.seconds()])
            .await?;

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

async fn deliver_order_confirmation(message_id: i64, sms: &dyn SmsGateway) -> laravel::Result<()> {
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
