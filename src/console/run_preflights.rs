use laravel::console::{Console, command};
use laravel::prelude::*;
use laravel::time::ToSpan;

use crate::actions::preflight::{self, MINUTES_BEFORE_OPENING};
use crate::models::Drop;
use crate::workflows::drop_preflight::{DropPreflightWorkflow, LOOKAHEAD_MINUTES};

/// Check drops opening in the next 10 minutes, and time a check for those opening within the hour.
#[command("drops:preflight")]
pub async fn run_preflights(console: &mut Console) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let lookahead_end = now.plus(LOOKAHEAD_MINUTES.minutes());
    let due_cutoff = now.plus(MINUTES_BEFORE_OPENING.minutes());

    let upcoming = Drop::query()
        .filter(
            Drop::is_published()
                & Drop::preflight_ran_at.is_null()
                & Drop::opens_at.ge(now)
                & Drop::opens_at.le(lookahead_end),
        )
        .get()
        .await?;

    for mut drop in upcoming {
        if drop.opens_at > due_cutoff {
            DropPreflightWorkflow::time_for(&drop).await?;
            continue;
        }

        if preflight::check_before_opening(&mut drop).await? {
            console.info(format!("Checked {}.", drop.name));
        }
    }

    Ok(())
}
