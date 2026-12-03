use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;

use crate::http::handlers::admin::auth;

pub const PASSKEY_VERIFIED_SESSION_KEY: &str = "admin_passkey_verified_at";

#[middleware]
pub async fn require_passkey(request: Request, next: Next) -> Response {
    if laravel::config().app.env.is_local() {
        return next.run(request).await;
    }

    let verified = request
        .session()
        .ok()
        .and_then(|session| session.get::<i64>(PASSKEY_VERIFIED_SESSION_KEY))
        .is_some();

    if !verified {
        if request.wants_json() && request.header("x-inertia").is_none() {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "message": "Passkey or recovery code verification required."
                })),
            )
                .into_response();
        }

        return redirect!(auth::show_challenge).into_response();
    }

    next.run(request).await
}
