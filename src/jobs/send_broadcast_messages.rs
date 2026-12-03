use laravel::container::Inject;
use laravel::model::update;
use laravel::prelude::*;
use laravel::queue::{Queueable, job};

use crate::actions::conversations::{extract_twilio_error_code, is_opted_out_error};
use crate::models::{SmsBroadcast, SmsMessage, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;

#[derive(Queueable)]
pub struct SendBroadcastMessages {
    pub broadcast_id: i64,
}

#[job(tries = 5, backoff = [10.seconds(), 30.seconds(), 60.seconds(), 120.seconds()])]
impl SendBroadcastMessages {
    const SECONDS_PER_JOB: i64 = 45;

    pub async fn handle(self, sms: Inject<dyn SmsGateway>) -> laravel::Result<()> {
        let hand_over_at = laravel::now().plus(Self::SECONDS_PER_JOB.seconds()).timestamp();
        let sent_any = loop {
            let Some(mut message) = SmsMessage::claim_next(self.broadcast_id).await? else {
                break false;
            };

            send_claimed_broadcast_message(&mut message, &*sms).await?;

            if laravel::now().timestamp() >= hand_over_at {
                break true;
            }
        };

        if sent_any {
            Self {
                broadcast_id: self.broadcast_id,
            }
            .dispatch()
            .await?;
            return Ok(());
        }

        SmsBroadcast::query()
            .filter(SmsBroadcast::id.eq(self.broadcast_id) & SmsBroadcast::finished_at.is_null())
            .update()
            .finished_at(Some(laravel::now().timestamp()))
            .await?;

        Ok(())
    }
}

pub(crate) async fn send_claimed_broadcast_message(
    message: &mut SmsMessage,
    sms: &dyn SmsGateway,
) -> laravel::Result<()> {
    let subscriber = match message.subscriber_id {
        Some(subscriber_id) => Subscriber::find(subscriber_id).await?,
        None => None,
    };

    if subscriber.as_ref().is_none_or(|sub| !sub.is_subscribed()) {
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
