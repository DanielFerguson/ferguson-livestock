use laravel::auth::RequestGuard;
use laravel::container::singleton;
use laravel::http::middleware::Throttle;
use laravel::http::{Next, StatusCode, middleware};
use laravel::prelude::*;
use serde_json::json;

use crate::config::services::McpConfig;
use crate::models::{McpToken, User};

#[singleton]
pub struct McpTokenGuard;

impl RequestGuard for McpTokenGuard {
    type User = User;

    async fn user(&self, request: &Request) -> laravel::Result<Option<User>> {
        let Some(token) = authenticate_bearer(request).await? else {
            return Ok(None);
        };

        Ok(Some((*token.user).clone()))
    }
}

#[middleware]
pub async fn authenticate_mcp_token(mut request: Request, next: Next) -> laravel::Result<Response> {
    let Some(mut token) = authenticate_bearer(&request).await? else {
        return Ok(unauthorized_response());
    };

    let now = laravel::now().timestamp();
    let should_touch = token
        .last_used_at
        .is_none_or(|last| now.as_second().abs_diff(last.as_second()) >= 60);

    if should_touch {
        token.touch_last_used().await?;
    }

    request.extensions_mut().insert(token);

    Ok(next.run(request).await)
}

#[middleware]
pub async fn throttle_mcp(request: Request, next: Next) -> laravel::Result<Response> {
    let rate_limit = laravel::config().section::<McpConfig>().rate_limit.max(1);
    let key = match request.extension::<McpToken>() {
        Some(token) => format!("mcp:{}", token.token_hash),
        None => format!("mcp:ip:{}", request.ip()),
    };

    Throttle::per_minute(rate_limit)
        .bucket("mcp")
        .by(key)
        .handle(request, next)
        .await
}

async fn authenticate_bearer(request: &Request) -> laravel::Result<Option<McpToken>> {
    let Some(plain_text) = request.bearer_token() else {
        return Ok(None);
    };

    let Some(mut token) = McpToken::find_usable(plain_text).await? else {
        return Ok(None);
    };

    token.load_missing(McpToken::user).await?;

    if !token.user.can_access_admin() {
        return Ok(None);
    }

    Ok(Some(token))
}

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(laravel::http::header::WWW_AUTHENTICATE, "Bearer")],
        Json(json!({ "error": "Unauthenticated." })),
    )
        .into_response()
}
