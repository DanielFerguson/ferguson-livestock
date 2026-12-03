use laravel::http::{Json, Response};
use laravel::prelude::*;

use crate::http::handlers::admin::sms_broadcasts;

#[laravel::input]
#[validate(authenticated)]
pub struct PreviewBroadcastRequest {
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub audience_scope: String,
    #[serde(default)]
    pub postcodes: Vec<String>,
    #[serde(default)]
    pub subscriber_ids: Vec<i64>,
}

pub async fn store(Valid(input): Valid<PreviewBroadcastRequest>) -> laravel::Result<Response> {
    let scope = if input.audience_scope.is_empty() {
        "everyone"
    } else {
        input.audience_scope.as_str()
    };

    let prop = sms_broadcasts::build_preview_prop(&input.body, scope, &input.postcodes, &input.subscriber_ids).await?;
    Ok(Json(prop).into_response())
}
