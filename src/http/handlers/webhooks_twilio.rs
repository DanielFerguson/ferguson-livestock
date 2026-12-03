use std::collections::HashMap;

use laravel::db;
use laravel::http::{Response, StatusCode, header};
use laravel::model::create;
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::jobs::send_admin_push::SendAdminPushJob;
use crate::models::{ConversationState, SmsDirection, SmsMessage, SmsStatus, Subscriber, User};
use crate::sms::opt_keywords::{OptInKeywords, OptOutKeywords};
use crate::support::australian_mobile;
use crate::support::errors::TWILIO_RECIPIENT_OPTED_OUT;

fn parse_raw_form(request: &Request) -> HashMap<String, String> {
    let raw: &[u8] = request.content().map_or(&[], |bytes| bytes.as_ref());
    url::form_urlencoded::parse(raw)
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

pub async fn inbound(request: Request) -> laravel::Result<Response> {
    let params = parse_raw_form(&request);

    let raw_from = params.get("From").cloned().unwrap_or_default();
    let from = australian_mobile::to_e164(&raw_from).unwrap_or(raw_from);
    let to = params.get("To").cloned().unwrap_or_default();
    let body = params.get("Body").cloned().unwrap_or_default();
    let twilio_sid = params.get("MessageSid").cloned().unwrap_or_default();
    let segments = params
        .get("NumSegments")
        .and_then(|s| s.trim().parse::<i16>().ok())
        .unwrap_or(1);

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
                .or_abort(500)?;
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
    let params = parse_raw_form(&request);

    let sid = params.get("MessageSid").map(String::as_str).unwrap_or("");
    let raw_status = params.get("MessageStatus").map(String::as_str).unwrap_or("");
    let error_code = params.get("ErrorCode").and_then(|s| s.trim().parse::<i32>().ok());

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
