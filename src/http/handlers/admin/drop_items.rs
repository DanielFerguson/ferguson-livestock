use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::drops::{SetDropItemInput, remove_item as remove_drop_item, set_item as set_drop_item};
use crate::http::handlers::admin::drops;
use crate::models::{Drop, DropItem, Product};

#[laravel::input]
#[validate(authenticated)]
pub struct SetDropItemRequest {
    #[validate(required)]
    pub product_id: i64,
    #[validate(required)]
    pub stripe_price_id: String,
    #[validate(required, min_value(0))]
    pub price_cents: i32,
    pub quantity: Option<i32>,
    #[validate(min_value(1))]
    pub max_per_order: Option<i16>,
}

pub async fn store(drop: Drop, Valid(input): Valid<SetDropItemRequest>) -> laravel::Result<Redirect> {
    let product = Product::find_or_fail(input.product_id).await?;

    if let Err(err) = set_drop_item(
        &drop,
        &product,
        SetDropItemInput {
            stripe_price_id: Some(input.stripe_price_id.trim().to_owned()),
            price_cents: Some(input.price_cents),
            quantity: input.quantity,
            max_per_order: input.max_per_order,
        },
    )
    .await
    {
        inertia::flash("toast_error", err.to_string())?;
        return Ok(redirect!(drops::edit, &drop));
    }

    inertia::flash("toast", format!("Saved {} on drop", product.name))?;

    Ok(redirect!(drops::edit, &drop))
}

pub async fn destroy(drop: Drop, drop_item: DropItem) -> laravel::Result<Redirect> {
    if let Err(err) = remove_drop_item(&drop_item).await {
        inertia::flash("toast_error", err.to_string())?;
        return Ok(redirect!(drops::edit, &drop));
    }

    inertia::flash("toast", "Product removed from drop")?;

    Ok(redirect!(drops::edit, &drop))
}
