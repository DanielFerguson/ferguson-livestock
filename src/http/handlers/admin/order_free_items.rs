use std::collections::BTreeMap;

use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::orders::{give_free_items, take_back_free_item};
use crate::http::handlers::admin::orders;
use crate::models::{Order, OrderItem};

#[laravel::input]
#[validate(authenticated)]
pub struct GiveFreeItemRequest {
    #[validate(required)]
    pub drop_item_id: i64,
    #[validate(required, min_value(1))]
    pub quantity: i32,
}

#[laravel::input]
#[validate(authenticated)]
pub struct TakeBackFreeItemRequest {
    #[validate(required)]
    pub order_item_id: i64,
}

pub async fn store(mut order: Order, Valid(input): Valid<GiveFreeItemRequest>) -> laravel::Result<Redirect> {
    let mut quantities = BTreeMap::new();
    quantities.insert(input.drop_item_id, input.quantity);

    if let Err(err) = give_free_items(&mut order, quantities).await {
        inertia::flash("toast_error", err.to_string())?;
    } else {
        inertia::flash("toast", "Free item added. It’s come out of the drop’s stock.")?;
    }

    Ok(redirect!(orders::show, &order))
}

pub async fn destroy(order: Order, Valid(input): Valid<TakeBackFreeItemRequest>) -> laravel::Result<Redirect> {
    let line = OrderItem::query()
        .filter(OrderItem::id.eq(input.order_item_id) & OrderItem::order_id.eq(order.id))
        .first()
        .await?
        .or_abort(404)?;

    if let Err(err) = take_back_free_item(&line).await {
        inertia::flash("toast_error", err.to_string())?;
    } else {
        inertia::flash("toast", "Free item removed. It’s back on sale.")?;
    }

    Ok(redirect!(orders::show, &order))
}
