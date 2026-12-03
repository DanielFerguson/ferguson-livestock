use laravel::prelude::*;
use laravel::queue::{Attempt, Queueable, job};
use laravel::time::ToSpan;

use crate::actions::preflight::{CheckDropBeforeItOpens, MINUTES_BEFORE_OPENING};
use crate::models::Drop;
use crate::workflows::checkout::DropPreflightWorkflow;

pub const LOOKAHEAD_MINUTES: i64 = 60;

#[derive(Queueable)]
pub struct RunDropPreflightWhenDue {
    pub drop_id: i64,
}

impl RunDropPreflightWhenDue {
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
        DropPreflightWorkflow {
            drop_id: drop.id,
            due_at,
        }
        .start()
        .unique(format!("drops.preflight.{}.{}", drop.id, due_at.as_second()))
        .await?;

        Ok(())
    }
}

#[job]
impl RunDropPreflightWhenDue {
    pub async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let Some(mut drop) = Drop::query()
            .filter(
                Drop::id.eq(self.drop_id)
                    & Drop::published_at.is_not_null()
                    & Drop::preflight_ran_at.is_null()
                    & Drop::opens_at.gt(now),
            )
            .first()
            .await?
        else {
            return Ok(());
        };

        let due_at = drop.opens_at.minus(MINUTES_BEFORE_OPENING.minutes());
        if due_at > now {
            let remaining_secs = (due_at - now).as_secs().clamp(1, 15 * 60);
            attempt.release(remaining_secs.seconds());
            return Ok(());
        }

        CheckDropBeforeItOpens::run(&mut drop).await?;
        Ok(())
    }
}
