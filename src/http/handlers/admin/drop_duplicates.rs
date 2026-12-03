use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::drops::duplicate as duplicate_drop;
use crate::http::handlers::admin::drops;
use crate::models::Drop;

pub async fn store(drop: Drop) -> laravel::Result<Redirect> {
    let copy = duplicate_drop(&drop).await?;
    inertia::flash("toast", "Draft copy created")?;

    Ok(redirect!(drops::edit, &copy))
}
