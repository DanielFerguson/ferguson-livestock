use laravel::queue::{Attempt, Queueable, job};
use laravel::time::ToSpan;

use crate::checkout::settle::SettleClosedCheckout;
use crate::models::{Order, OrderStatus};

#[derive(Queueable)]
pub struct SettleOrderWhenPaymentPageCloses {
    pub order_id: i64,
}

#[job(tries = 5, backoff = [60.seconds(), 120.seconds(), 300.seconds(), 600.seconds()])]
impl SettleOrderWhenPaymentPageCloses {
    pub async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let Some(mut order) = Order::query()
            .filter(Order::id.eq(self.order_id) & Order::status.eq(OrderStatus::Pending))
            .first()
            .await?
        else {
            return Ok(());
        };

        let due_at = SettleClosedCheckout::due_at(&order);
        let now = laravel::now().timestamp();
        if due_at > now {
            let remaining_secs = (due_at - now).as_secs().clamp(1, 15 * 60);
            attempt.release(remaining_secs.seconds());
            return Ok(());
        }

        SettleClosedCheckout::settle(&mut order).await
    }
}
