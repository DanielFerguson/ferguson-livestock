use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;

use crate::models::{AdminPolicy, User};

#[middleware]
pub async fn require_admin(
    Authenticated(user): Authenticated<User>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    user.authorize(AdminPolicy::access, ()).await?;

    Ok(next.run(request).await)
}
