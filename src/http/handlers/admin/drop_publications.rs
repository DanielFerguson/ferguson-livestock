use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::drops::{publish as publish_drop, unpublish as unpublish_drop};
use crate::http::handlers::admin::drops;
use crate::models::Drop;

pub async fn store(mut drop: Drop) -> laravel::Result<Redirect> {
    if let Err(err) = publish_drop(&mut drop).await {
        inertia::flash("toast_error", err.to_string())?;
    } else {
        inertia::flash("toast", "Drop published")?;
    }

    Ok(redirect!(drops::edit, &drop))
}

pub async fn destroy(mut drop: Drop) -> laravel::Result<Redirect> {
    if let Err(err) = unpublish_drop(&mut drop).await {
        inertia::flash("toast_error", err.to_string())?;
    } else {
        inertia::flash("toast", "Drop moved back to draft")?;
    }

    Ok(redirect!(drops::edit, &drop))
}
