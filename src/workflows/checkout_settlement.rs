use laravel::queue::Queueable;
use laravel::time::{Timestamp, ToSpan};
use laravel::workflow::{self, Run, Token, workflow};
use serde::{Deserialize, Serialize};

use crate::checkout::settle::{self, SettlementCheck};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckoutSettled {
    Paid,
    Processing,
    Expired,
    Failed,
}

pub fn settled_token(order_id: i64) -> Token<CheckoutSettled> {
    Token::new(format!("orders.{order_id}.settled"))
}

pub async fn notify_checkout_settled(order_id: i64, outcome: CheckoutSettled) {
    // Best-effort wake-up: if no workflow is waiting (e.g. already finished or cash order), ignore.
    let _ = workflow::resume(settled_token(order_id), outcome).await;
}

#[derive(Queueable)]
pub struct CheckoutSettlementWorkflow {
    pub order_id: i64,
    pub due_at: Timestamp,
}

impl CheckoutSettlementWorkflow {
    pub async fn start_for(order_id: i64, due_at: Timestamp) -> laravel::Result<()> {
        Self { order_id, due_at }
            .start()
            .unique(format!("checkout.settlement.{order_id}"))
            .claim(settled_token(order_id))
            .attribute("order_id", order_id.to_string())
            .await?;

        Ok(())
    }
}

#[workflow(name = "checkout.settlement")]
impl CheckoutSettlementWorkflow {
    pub async fn handle(self, run: &Run) -> laravel::Result<()> {
        let mut settled = run.inbox_for(settled_token(self.order_id));

        let remaining = self.due_at.duration_since(run.started_at());
        let initial_wait_secs = remaining.as_secs() + i64::from(remaining.subsec_nanos() > 0);
        if initial_wait_secs > 0 && settled.next().timeout(initial_wait_secs.seconds()).await?.is_some() {
            return Ok(());
        }

        match run.step("check due", settle::check_due(self.order_id)).await? {
            SettlementCheck::AlreadySettled => return Ok(()),
            SettlementCheck::WaitSeconds(remaining_secs) => {
                if settled.next().timeout(remaining_secs.seconds()).await?.is_some() {
                    return Ok(());
                }
            }
            SettlementCheck::DueNow => {}
        }

        run.step("settle", Box::pin(settle::settle_order(self.order_id)))
            .tries(5)
            .backoff([60.seconds(), 120.seconds(), 300.seconds(), 600.seconds()])
            .await?;

        Ok(())
    }
}
