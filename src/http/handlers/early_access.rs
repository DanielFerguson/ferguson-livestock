use laravel::http::{Json, Request, Response};
use laravel::prelude::*;
use laravel::view::View;
use serde_json::json;

use crate::http::handlers::order_page;
use crate::models::{Drop, DropItem, DropStatus, Product};
use crate::stock::snapshot::{self, DropSnapshot};
use crate::support::fonts::FontAssets;
use crate::support::responsive_images::ResponsiveImages;

pub async fn show(
    mut drop: Drop,
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    drop.load(Drop::items.with(DropItem::product.with(Product::bundle)))
        .await?;

    if !drop.accepts_early_orders().await? {
        laravel::abort!(404);
    }

    let token = drop.early_access_token.clone().or_abort(404)?;

    order_page::render_order_page(&request, &fonts, &images, Some(&drop), None, Some(&token)).await
}

pub async fn stock(mut drop: Drop) -> laravel::Result<Response> {
    drop.load(Drop::items.with(DropItem::product.with(Product::bundle)))
        .await?;

    let stock = DropSnapshot::stock_of(&drop).await?;
    let status = drop.status().await?;
    let accepts = drop.accepts_early_orders().await?;

    let state = if accepts {
        if status.is_open() { status } else { DropStatus::Live }
    } else {
        DropStatus::Closed
    };

    let opens_at = snapshot::format_iso8601_zulu(drop.opens_at);
    let closes_at = drop.effective_closes_at().await?.map(snapshot::format_iso8601_zulu);
    let server_time = snapshot::format_iso8601_zulu_ms(laravel::now().timestamp());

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
