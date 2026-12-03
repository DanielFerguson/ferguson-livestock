use laravel::http::{Json, Response};
use laravel::prelude::*;

use crate::stock::snapshot::DropSnapshot;

pub async fn show() -> laravel::Result<Response> {
    let snapshot = DropSnapshot::current().await?;

    Ok(Json(snapshot)
        .with_header("cache-control", "public, max-age=1, s-maxage=1")
        .into_response())
}
