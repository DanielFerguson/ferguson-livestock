use laravel::db;
use laravel::http::{Request, Response, StatusCode};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::config::services::StripeConfig;
use crate::jobs::process_stripe_event::ProcessStripeEvent;
use crate::models::StripeEvent;
use crate::services::stripe_gateway::StripePaymentGateway;

pub async fn handle(request: Request) -> laravel::Result<Response> {
    let payload = request.content().map(|bytes| bytes.as_ref()).unwrap_or(&[]);
    let signature = request.header("stripe-signature").unwrap_or("");
    let secret = laravel::config()
        .section::<StripeConfig>()
        .webhook_secret
        .clone()
        .unwrap_or_default();

    if StripePaymentGateway::verify_webhook_signature(payload, signature, &secret).is_err() {
        return Ok(Json(json!({ "error": "Invalid signature" }))
            .with_status(StatusCode::BAD_REQUEST)
            .into_response());
    }

    let Ok(parsed): Result<Value, _> = serde_json::from_slice(payload) else {
        return Ok(Json(json!({ "error": "Invalid signature" }))
            .with_status(StatusCode::BAD_REQUEST)
            .into_response());
    };

    let Some(event_id) = parsed.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Ok(Json(json!({ "error": "Invalid signature" }))
            .with_status(StatusCode::BAD_REQUEST)
            .into_response());
    };
    let Some(event_type) = parsed.get("type").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Ok(Json(json!({ "error": "Invalid signature" }))
            .with_status(StatusCode::BAD_REQUEST)
            .into_response());
    };

    let received_at = laravel::now().timestamp();
    db::query!(
        "INSERT INTO stripe_events (id, type, payload, received_at) VALUES ({event_id}, {event_type}, {parsed}, {received_at}) ON CONFLICT (id) DO NOTHING"
    )
    .insert()
    .await?;

    if StripeEvent::query()
        .filter(StripeEvent::id.eq(event_id) & StripeEvent::processed_at.is_null())
        .exists()
        .await?
    {
        ProcessStripeEvent {
            event_id: event_id.to_owned(),
        }
        .dispatch()
        .await?;
    }

    Ok(Json(json!({ "received": true })).into_response())
}
