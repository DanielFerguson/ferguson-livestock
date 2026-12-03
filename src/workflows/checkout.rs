use laravel::queue::Queueable;
use laravel::time::Timestamp;
use laravel::workflow::{Run, workflow};

use crate::actions::preflight::run_scheduled_if_unopened;
use crate::checkout::settle::SettleClosedCheckout;

#[derive(Queueable)]
pub struct CheckoutSettlementWorkflow {
    pub order_id: i64,
    pub due_at: Timestamp,
}

#[workflow(name = "checkout.settlement")]
impl CheckoutSettlementWorkflow {
    pub async fn handle(self, run: &Run) -> laravel::Result<()> {
        run.sleep_until(self.due_at).await?;
        if let Some(until) = run
            .step("check due", SettleClosedCheckout::remaining_due_at(self.order_id))
            .await?
        {
            run.sleep_until(until).named("wait until expiry").await?;
        }
        run.step("settle", Box::pin(SettleClosedCheckout::settle_order(self.order_id)))
            .await?;

        Ok(())
    }
}

#[derive(Queueable)]
pub struct DropPreflightWorkflow {
    pub drop_id: i64,
    pub due_at: Timestamp,
}

#[workflow(name = "drops.preflight")]
impl DropPreflightWorkflow {
    pub async fn handle(self, run: &Run) -> laravel::Result<()> {
        run.sleep_until(self.due_at).await?;
        run.step("preflight", Box::pin(run_scheduled_if_unopened(self.drop_id)))
            .await?;

        Ok(())
    }
}
