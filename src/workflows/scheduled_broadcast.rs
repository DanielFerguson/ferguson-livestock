use laravel::prelude::*;
use laravel::queue::Queueable;
use laravel::time::{Timestamp, ToSpan};
use laravel::workflow::{Run, workflow};

use crate::actions::broadcasts;
use crate::models::SmsBroadcast;

pub const LOOKAHEAD_MINUTES: i64 = 70;

#[derive(Queueable)]
pub struct ScheduledBroadcastWorkflow {
    pub broadcast_id: i64,
    pub scheduled_for: Timestamp,
}

impl ScheduledBroadcastWorkflow {
    /// Start a workflow for a broadcast scheduled within the lookahead window.
    /// Broadcasts further out are picked up by the hourly `sms:send-scheduled` command so Cloud Postgres can sleep.
    pub async fn time_for(broadcast: &SmsBroadcast) -> laravel::Result<()> {
        if broadcast.started_at.is_some() {
            return Ok(());
        }

        let Some(scheduled_for) = broadcast.scheduled_for else {
            return Ok(());
        };

        let now = laravel::now().timestamp();
        let cutoff = now.plus(LOOKAHEAD_MINUTES.minutes());

        if scheduled_for >= now && scheduled_for <= cutoff {
            Self {
                broadcast_id: broadcast.id,
                scheduled_for,
            }
            .start()
            .unique(format!(
                "sms.scheduled_broadcast.{}.{}",
                broadcast.id,
                scheduled_for.as_second()
            ))
            .attribute("broadcast_id", broadcast.id.to_string())
            .await?;
        }

        Ok(())
    }
}

#[workflow(name = "sms.scheduled_broadcast")]
impl ScheduledBroadcastWorkflow {
    pub async fn handle(self, run: &Run) -> laravel::Result<()> {
        run.sleep_until(self.scheduled_for).await?;
        run.step(
            "start broadcast",
            start_if_still_due(self.broadcast_id, self.scheduled_for),
        )
        .tries(5)
        .backoff([10.seconds(), 30.seconds(), 60.seconds(), 120.seconds()])
        .await?;

        Ok(())
    }
}

async fn start_if_still_due(broadcast_id: i64, expected_scheduled_for: Timestamp) -> laravel::Result<()> {
    let Some(mut broadcast) = SmsBroadcast::query()
        .filter(SmsBroadcast::id.eq(broadcast_id) & SmsBroadcast::started_at.is_null())
        .first()
        .await?
    else {
        return Ok(());
    };

    if broadcast.scheduled_for != Some(expected_scheduled_for) {
        return Ok(());
    }

    broadcasts::start(&mut broadcast).await?;

    Ok(())
}
