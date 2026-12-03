use laravel::http::{Json, Middleware, Next, Redirect, Request, Response};
use laravel::prelude::*;

use crate::models::{AdminPolicy, User};

#[derive(Clone, Copy, Debug, Default)]
pub struct RequireAdmin;

impl Middleware for RequireAdmin {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let user: Option<User> = request.user().await?;
        let Some(user) = user else {
            if request.wants_json() && request.header("x-inertia").is_none() {
                return Ok((
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "message": "Unauthenticated." })),
                )
                    .into_response());
            }

            if request.method() == laravel::http::Method::GET
                && let Ok(session) = request.session()
            {
                session.put("url.intended", request.full_url());
            }

            return Ok(Redirect::to("/admin/login").into_response());
        };

        if !user.can(AdminPolicy::access, ()).await? {
            laravel::abort!(403, "You are not authorized to access the admin panel.");
        }

        Ok(next.run(request).await)
    }
}
