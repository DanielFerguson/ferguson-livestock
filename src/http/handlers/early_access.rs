use laravel::http::{Json, Request, Response};
use laravel::prelude::*;
use laravel::view::View;
use serde_json::json;

use crate::http::handlers::order_page;
use crate::models::{Drop, DropItem, DropStatus, Product};
use crate::stock::snapshot::DropSnapshot;

pub async fn show(Params(token): Params<String>, request: Request) -> laravel::Result<View> {
    let mut drop = Drop::query()
        .filter(Drop::early_access_token.eq(&token))
        .with(Drop::items.with(DropItem::product.with(Product::bundle)))
        .first()
        .await?
        .or_abort(404)?;

    drop.load_missing(Drop::items.with(DropItem::product.with(Product::bundle)))
        .await?;

    if !drop.accepts_early_orders().await? {
        laravel::abort!(404);
    }

    order_page::render_order_page(&request, Some(&drop), None, Some(&token)).await
}

pub async fn stock(Params(token): Params<String>) -> laravel::Result<Response> {
    let drop = Drop::query()
        .filter(Drop::early_access_token.eq(&token))
        .with(Drop::items.with(DropItem::product.with(Product::bundle)))
        .first()
        .await?
        .or_abort(404)?;

    let stock = DropSnapshot::stock_of(&drop).await?;
    let status = drop.status().await?;
    let accepts = drop.accepts_early_orders().await?;

    let state = if accepts {
        if status.is_open() { status } else { DropStatus::Live }
    } else {
        DropStatus::Closed
    };

    let opens_at = drop.opens_at.format("%Y-%m-%dT%H:%M:%SZ");
    let closes_at = drop
        .effective_closes_at()
        .await?
        .map(|ts| ts.format("%Y-%m-%dT%H:%M:%SZ"));

    let now = laravel::now().timestamp();
    let server_time = format!(
        "{}.{:03}Z",
        now.format("%Y-%m-%dT%H:%M:%S"),
        now.subsec_nanosecond() / 1_000_000
    );

    let payload = json!({
        "drop": {
            "id": drop.id,
            "name": drop.name,
            "state": state,
            "opens_at": opens_at,
            "closes_at": closes_at,
        },
        "announced": null,
        "server_time": server_time,
        "items": stock.items,
        "held": stock.held,
    });

    Ok(Json(payload)
        .with_header("cache-control", "private, no-store")
        .into_response())
}
