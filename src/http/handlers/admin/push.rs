use laravel::auth::Authenticated;
use laravel::container::Inject;
use laravel::http::{Json, Request, Response};
use laravel::prelude::*;
use serde::Deserialize;

use crate::models::{PushSubscription, User};
use crate::services::web_push::{AdminPush, WebPushService};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushKeysInput {
    pub p256dh: Option<String>,
    pub auth: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorePushSubscriptionInput {
    pub endpoint: Option<String>,
    pub keys: Option<PushKeysInput>,
    pub content_encoding: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DeletePushSubscriptionInput {
    pub endpoint: Option<String>,
}

pub async fn store(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    let Ok(payload) =
        serde_json::from_slice::<StorePushSubscriptionInput>(request.content().map(AsRef::as_ref).unwrap_or(&[]))
    else {
        return Ok(saved_false());
    };

    let Some(endpoint) = payload.endpoint.as_deref().map(str::trim) else {
        return Ok(saved_false());
    };

    if !is_valid_endpoint(endpoint) {
        return Ok(saved_false());
    }

    let Some(keys) = payload.keys.as_ref() else {
        return Ok(saved_false());
    };

    let p256dh = keys.p256dh.as_deref().map(str::trim).unwrap_or("");
    let auth = keys.auth.as_deref().map(str::trim).unwrap_or("");
    let content_encoding = payload
        .content_encoding
        .as_deref()
        .map(str::trim)
        .unwrap_or("aes128gcm");

    if !is_valid_p256dh(p256dh) || !is_valid_auth(auth) || !matches!(content_encoding, "aes128gcm" | "aesgcm") {
        tracing::warn!(host = endpoint_host(endpoint), "A phone's push sign-up was refused.");
        return Ok(saved_false());
    }

    PushSubscription::upsert_for_user(&user, endpoint, Some(p256dh), Some(auth), Some(content_encoding)).await?;

    Ok(Json(serde_json::json!({ "saved": true })).into_response())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    let payload: DeletePushSubscriptionInput =
        serde_json::from_slice(request.content().map(AsRef::as_ref).unwrap_or(&[]))
            .unwrap_or(DeletePushSubscriptionInput { endpoint: None });
    if let Some(endpoint) = payload.endpoint.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
        PushSubscription::delete_for_user_by_endpoint(&user, endpoint).await?;
    }

    Ok(Json(serde_json::json!({ "removed": true })).into_response())
}

fn saved_false() -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(serde_json::json!({ "saved": false })),
    )
        .into_response()
}

pub async fn test(
    Authenticated(user): Authenticated<User>,
    web_push: Inject<WebPushService>,
) -> laravel::Result<Response> {
    let reports = web_push.send_to_user(&user, &AdminPush::test()).await?;

    if reports.is_empty() {
        return Ok(Json(serde_json::json!({
            "status": "no_subscriptions",
            "title": "No phone is signed up",
            "body": "Open Ferguson Livestock from your phone’s home screen and tap Turn on notifications in Conversations.",
        }))
        .into_response());
    }

    if let Some(refused) = reports.iter().find(|r| !r.success) {
        let body = match refused.status {
            Some(code) => format!("Apple answered {code} ({}).", refused.reason),
            None => format!("Apple didn’t answer: {}", refused.reason),
        };
        return Ok(Json(serde_json::json!({
            "status": "failed",
            "title": "Apple didn’t take the test",
            "body": body,
        }))
        .into_response());
    }

    Ok(Json(serde_json::json!({
        "status": "sent",
        "title": "Test sent",
        "body": "It should show up on your phone in a few seconds. If it doesn’t, turn notifications off and on again.",
    }))
    .into_response())
}

fn is_valid_endpoint(endpoint: &str) -> bool {
    if endpoint.len() > PushSubscription::ENDPOINT_MAX_LENGTH {
        return false;
    }

    let Ok(parsed) = url::Url::parse(endpoint) else {
        return false;
    };

    parsed.scheme() == "https" && parsed.host_str().is_some()
}

fn is_valid_p256dh(key: &str) -> bool {
    let trimmed = key.strip_suffix('=').unwrap_or(key);
    trimmed.starts_with('B') && trimmed.len() == 87 && trimmed.bytes().all(is_base64url_byte)
}

fn is_valid_auth(key: &str) -> bool {
    let trimmed = key.strip_suffix("==").unwrap_or(key);
    trimmed.len() == 22 && trimmed.bytes().all(is_base64url_byte)
}

fn is_base64url_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

fn endpoint_host(endpoint: &str) -> Option<String> {
    url::Url::parse(endpoint)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
}
