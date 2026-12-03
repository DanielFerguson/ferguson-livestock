use laravel::auth::Authenticated;
use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::drops::announce as announce_drop;
use crate::http::handlers::admin::sms_broadcasts;
use crate::models::{Drop, User};

pub async fn store(Authenticated(user): Authenticated<User>, drop: Drop) -> laravel::Result<Redirect> {
    let broadcast = announce_drop(&drop, Some(user.id)).await?;
    inertia::flash(
        "toast",
        "Announcement drafted. Check the wording, send yourself a test, then schedule it for when the drop opens.",
    )?;

    Ok(redirect!(sms_broadcasts::edit, &broadcast))
}
