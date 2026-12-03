use laravel::model::create;

use crate::config::services::TwilioConfig;
use crate::models::{SmsDirection, SmsMessage, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::text::SmsText;
use crate::support::errors::DomainError;

pub const MAX_CHARACTERS: usize = 640;

pub async fn send_reply(sms: &dyn SmsGateway, phone: &str, body: &str) -> laravel::Result<SmsMessage> {
    let text = SmsText::tidy(body);
    let subscriber = Subscriber::first_where(Subscriber::phone.eq(phone)).await?;

    guard(phone, &text, subscriber.as_ref()).await?;

    let from = laravel::config()
        .section::<TwilioConfig>()
        .from()
        .unwrap_or_default()
        .to_owned();

    let mut message = create!(SmsMessage {
        subscriber_id: subscriber.as_ref().map(|s| s.id),
        contact_phone: phone,
        direction: SmsDirection::Outbound,
        to: phone,
        from: &from,
        body: &text,
        status: SmsStatus::Sending,
    })
    .await?;

    match sms.send(phone, &text).await {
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

    Ok(message)
}

pub async fn reply_blocker(phone: &str, body: &str) -> laravel::Result<Option<DomainError>> {
    let text = SmsText::tidy(body);
    let subscriber = Subscriber::first_where(Subscriber::phone.eq(phone)).await?;

    match guard(phone, &text, subscriber.as_ref()).await {
        Ok(()) => Ok(None),
        Err(err) => Ok(Some(err)),
    }
}

async fn guard(phone: &str, text: &str, subscriber: Option<&Subscriber>) -> Result<(), DomainError> {
    if text.is_empty() {
        return Err(DomainError::reply_empty());
    }

    if text.chars().count() > MAX_CHARACTERS {
        return Err(DomainError::reply_too_long(MAX_CHARACTERS));
    }

    if subscriber.is_some_and(|s| !s.is_subscribed()) {
        return Err(DomainError::reply_opted_out());
    }

    let has_inbound = SmsMessage::query()
        .filter(SmsMessage::contact_phone.eq(phone) & SmsMessage::direction.eq(SmsDirection::Inbound))
        .exists()
        .await
        .unwrap_or(false);

    if !has_inbound {
        return Err(DomainError::reply_never_texted_in());
    }

    Ok(())
}

pub(crate) fn extract_twilio_error_code(error: &laravel::Error) -> Option<i32> {
    error.downcast_ref::<DomainError>().and_then(|domain| match domain {
        DomainError::SmsNotSent { error_code, .. } => *error_code,
        _ => None,
    })
}

pub(crate) fn is_opted_out_error(error: &laravel::Error, error_code: Option<i32>) -> bool {
    error_code == Some(crate::support::errors::TWILIO_RECIPIENT_OPTED_OUT)
        || error
            .downcast_ref::<DomainError>()
            .is_some_and(DomainError::recipient_opted_out)
}
