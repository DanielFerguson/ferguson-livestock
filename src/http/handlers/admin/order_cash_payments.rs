use laravel::http::Redirect;
use laravel::inertia;

use crate::checkout::order_payments;
use crate::models::Order;

pub async fn store(mut order: Order) -> laravel::Result<Redirect> {
    order_payments::mark_cash_received(&mut order).await?;
    inertia::flash("toast", "Marked paid")?;

    Ok(Redirect::back())
}

pub async fn destroy(mut order: Order) -> laravel::Result<Redirect> {
    order_payments::cancel_cash_order(&mut order).await?;
    inertia::flash("toast", "Order cancelled. Its stock is back on sale.")?;

    Ok(Redirect::back())
}
