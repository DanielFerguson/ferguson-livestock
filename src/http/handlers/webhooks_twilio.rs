use laravel::db;
use laravel::http::{Response, StatusCode, header};
use laravel::model::create;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::de::DeserializeOwned;

use crate::jobs::send_admin_push::SendAdminPushJob;
use crate::models::{ConversationState, SmsDirection, SmsMessage, SmsStatus, Subscriber, User};
use crate::sms::opt_keywords::{OptInKeywords, OptOutKeywords};
use crate::support::australian_mobile;
use crate::support::errors::TWILIO_RECIPIENT_OPTED_OUT;

#[laravel::input]
#[derive(Default)]
pub struct TwilioInboundInput {
    #[serde(default, rename = "From")]
    pub from: String,
    #[serde(default, rename = "To")]
    pub to: String,
    #[serde(default, rename = "Body")]
    pub body: String,
    #[serde(default, rename = "MessageSid")]
    pub message_sid: String,
    #[serde(default, rename = "NumSegments")]
    pub num_segments: String,
}

#[laravel::input]
#[derive(Default)]
pub struct TwilioStatusInput {
    #[serde(default, rename = "MessageSid")]
    pub message_sid: Option<String>,
    #[serde(default, rename = "MessageStatus")]
    pub message_status: Option<String>,
    #[serde(default, rename = "ErrorCode")]
    pub error_code: Option<String>,
}

// Reads `request.content()` directly so `TrimStrings` does not strip meaningful whitespace from inbound SMS bodies...
fn parse_raw_form<T: DeserializeOwned>(request: &Request) -> laravel::Result<T> {
    let raw: &[u8] = request.content().map_or(&[], |bytes| bytes.as_ref());
    let mut map = serde_json::Map::new();
    for (key, value) in url::form_urlencoded::parse(raw) {
        map.insert(key.into_owned(), serde_json::Value::String(value.into_owned()));
    }
    serde_json::from_value(serde_json::Value::Object(map))
        .map_err(|err| laravel::abort_with(StatusCode::UNPROCESSABLE_ENTITY, format!("Invalid form payload: {err}")))
}

pub async fn inbound(request: Request) -> laravel::Result<Response> {
    let input: TwilioInboundInput = parse_raw_form(&request)?;

    let from = australian_mobile::to_e164(&input.from).unwrap_or(input.from);
    let to = input.to;
    let body = input.body;
    let twilio_sid = input.message_sid;
    let segments = input.num_segments.trim().parse::<i16>().unwrap_or(1);

    let subscriber = Subscriber::first_where(Subscriber::phone.eq(&from)).await?;
    let subscriber_id = subscriber.as_ref().map(|s| s.id);

    let (text, recently_created) = if twilio_sid.is_empty() {
        let created = create!(SmsMessage {
            subscriber_id,
            contact_phone: &from,
            direction: SmsDirection::Inbound,
            to: &to,
            from: &from,
            body: &body,
            status: SmsStatus::Received,
            segments: Some(segments),
        })
        .await?;
        (created, true)
    } else {
        let now = laravel::now().timestamp();
        let inserted_id: Option<i64> = db::query!(
            "INSERT INTO sms_messages (subscriber_id, contact_phone, direction, \"to\", \"from\", body, status, twilio_sid, segments, is_sign_up_confirmation, is_order_confirmation, created_at, updated_at)
             VALUES ({subscriber_id}, {from}, 'inbound', {to}, {from}, {body}, 'received', {twilio_sid}, {segments}, false, false, {now}, {now})
             ON CONFLICT (twilio_sid) DO NOTHING
             RETURNING id"
        )
        .scalar()
        .await?;

        if let Some(id) = inserted_id {
            (SmsMessage::find_or_fail(id).await?, true)
        } else {
            let existing = SmsMessage::first_where(SmsMessage::twilio_sid.eq(&twilio_sid))
                .await?
                .ok_or_else(|| {
                    laravel::Error::msg(format!(
                        "missing inbound sms_message after conflict on twilio_sid `{twilio_sid}`"
                    ))
                })?;
            (existing, false)
        }
    };

    if OptOutKeywords::matches(&body) {
        if let Some(mut sub) = subscriber {
            sub.opt_out().await?;
        }
    } else if OptInKeywords::matches(&body) {
        if let Some(mut sub) = subscriber {
            sub.opt_back_in().await?;
        }
    } else if recently_created {
        ConversationState::query()
            .filter(ConversationState::contact_phone.eq(&from))
            .update()
            .done_at(None::<Timestamp>)
            .await?;

        if let Err(err) = notify_admin_of_inbound(&text, subscriber.as_ref()).await {
            laravel::report(err);
        }
    }

    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/xml; charset=UTF-8")],
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response/>",
    )
        .into_response())
}

async fn notify_admin_of_inbound(text: &SmsMessage, subscriber: Option<&Subscriber>) -> laravel::Result<()> {
    if User::admin().await?.is_some() {
        SendAdminPushJob::for_text(text, subscriber).dispatch().await?;
    }
    Ok(())
}

pub async fn status(request: Request) -> laravel::Result<Response> {
    let input: TwilioStatusInput = request.parse()?;

    let sid = input.message_sid.as_deref().unwrap_or("");
    let raw_status = input.message_status.as_deref().unwrap_or("");
    let error_code = input.error_code.as_deref().and_then(|s| s.trim().parse::<i32>().ok());

    if !sid.is_empty()
        && let Some(message) = SmsMessage::first_where(SmsMessage::twilio_sid.eq(sid)).await?
    {
        if let Some(next_status) = SmsStatus::from_twilio(raw_status) {
            message.record_status(next_status, error_code).await?;
        }

        if error_code == Some(TWILIO_RECIPIENT_OPTED_OUT) {
            let subscriber = match message.subscriber_id {
                Some(sub_id) => Subscriber::find(sub_id).await?,
                None => Subscriber::first_where(Subscriber::phone.eq(&message.contact_phone)).await?,
            };
            if let Some(mut sub) = subscriber {
                sub.opt_out().await?;
            }
        }
    }

    Ok(StatusCode::NO_CONTENT.into_response())
}
