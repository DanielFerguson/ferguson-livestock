use laravel::prelude::*;
use laravel::queue::Queueable;
use laravel::time::{Timestamp, ToSpan};
use laravel::workflow::{Run, workflow};

use crate::actions::preflight::{MINUTES_BEFORE_OPENING, run_scheduled_if_unopened};
use crate::models::Drop;

pub const LOOKAHEAD_MINUTES: i64 = 60;

#[derive(Queueable)]
pub struct DropPreflightWorkflow {
    pub drop_id: i64,
    pub due_at: Timestamp,
}

impl DropPreflightWorkflow {
    /// Start a preflight workflow for a published drop opening within the lookahead window.
    /// Drops further out are picked up by the hourly `drops:preflight` command so Cloud Postgres can sleep.
    pub async fn time_for(drop: &Drop) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let lookahead_end = now.plus(LOOKAHEAD_MINUTES.minutes());

        if drop.published_at.is_none()
            || drop.preflight_ran_at.is_some()
            || drop.opens_at < now
            || drop.opens_at > lookahead_end
        {
            return Ok(());
        }

        let due_at = drop.opens_at.minus(MINUTES_BEFORE_OPENING.minutes());
        Self {
            drop_id: drop.id,
            due_at,
        }
        .start()
        .unique(format!("drops.preflight.{}.{}", drop.id, due_at.as_second()))
        .attribute("drop_id", drop.id.to_string())
        .await?;

        Ok(())
    }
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
