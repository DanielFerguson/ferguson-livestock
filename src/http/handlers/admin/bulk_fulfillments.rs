use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::checkout::order_payments;
use crate::models::Order;

#[laravel::input]
#[validate(authenticated)]
pub struct BulkFulfillRequest {
    #[validate(required)]
    pub order_ids: Vec<i64>,
}

pub async fn store(Valid(input): Valid<BulkFulfillRequest>) -> laravel::Result<Redirect> {
    let orders = Order::query().filter(Order::id.is_in(&input.order_ids)).get().await?;

    let mut fulfilled = 0usize;
    for mut order in orders {
        if order_payments::mark_fulfilled(&mut order).await? {
            fulfilled += 1;
        }
    }

    let noun = if fulfilled == 1 { "order" } else { "orders" };
    inertia::flash("toast", format!("{fulfilled} {noun} marked fulfilled"))?;

    Ok(Redirect::back())
}
