use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::orders::hand_over;
use crate::http::handlers::admin::orders;
use crate::models::Order;

#[laravel::input]
#[validate(authenticated)]
pub struct HandOverOrdersRequest {
    #[validate(required)]
    pub order_ids: Vec<i64>,
}

pub async fn store(order: Order, Valid(input): Valid<HandOverOrdersRequest>) -> laravel::Result<Redirect> {
    let orders = Order::query()
        .filter(Order::id.is_in(&input.order_ids))
        .order_by(Order::id)
        .get()
        .await?;

    let total_requested = orders.len();
    let not_handed_over = hand_over(orders).await?;
    let handed_over = total_requested.saturating_sub(not_handed_over.len());

    if not_handed_over.is_empty() {
        let msg = if handed_over == 1 {
            "Marked fulfilled".to_owned()
        } else {
            format!("{handed_over} orders marked fulfilled")
        };
        inertia::flash("toast", msg)?;
    } else {
        let refs: Vec<String> = not_handed_over.iter().map(Order::reference).collect();
        inertia::flash(
            "toast",
            format!(
                "{handed_over} of {total_requested} marked fulfilled ({} had changed).",
                refs.join(", ")
            ),
        )?;
    }

    Ok(redirect!(orders::show, &order))
}
