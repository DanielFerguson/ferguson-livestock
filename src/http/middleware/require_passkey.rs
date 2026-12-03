use laravel::http::{Json, Middleware, Next, Redirect, Request, Response};
use laravel::prelude::*;

pub const PASSKEY_VERIFIED_SESSION_KEY: &str = "admin_passkey_verified_at";

#[derive(Clone, Copy, Debug, Default)]
pub struct RequirePasskey;

impl Middleware for RequirePasskey {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if laravel::config().app.env.is_local() {
            return Ok(next.run(request).await);
        }

        let verified = request
            .session()
            .ok()
            .and_then(|session| session.get::<i64>(PASSKEY_VERIFIED_SESSION_KEY))
            .is_some();

        if !verified {
            if request.wants_json() && request.header("x-inertia").is_none() {
                return Ok((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({
                        "message": "Passkey or recovery code verification required."
                    })),
                )
                    .into_response());
            }

            return Ok(Redirect::to("/admin/auth/challenge").into_response());
        }

        Ok(next.run(request).await)
    }
}
