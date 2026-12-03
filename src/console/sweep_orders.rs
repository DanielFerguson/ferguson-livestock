use laravel::console::{Console, command};

use crate::checkout::settle::SettleClosedCheckout;
use crate::models::Order;
use crate::support::errors::DomainError;

/// Settle orders whose payment page has closed, so a lost webhook never leaves stock held.
#[command("orders:sweep")]
pub async fn sweep_orders(console: &mut Console) -> laravel::Result<()> {
    let stale = SettleClosedCheckout::due().order_by(Order::id).get().await?;
    let count = stale.len();

    for mut order in stale {
        let reference = order.reference();
        if let Err(err) = SettleClosedCheckout::settle(&mut order).await {
            if matches!(
                err.downcast_ref::<DomainError>(),
                Some(DomainError::PaymentProviderUnavailable(_))
            ) {
                console.warn(format!("Couldn’t check order {reference} with Stripe: {err}"));
            } else {
                return Err(err);
            }
        }
    }

    console.info(format!("Swept {count} orders."));

    Ok(())
}
