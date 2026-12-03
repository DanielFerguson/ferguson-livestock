use laravel::prelude::*;
use laravel::queue::{Attempt, Queueable, job};

use crate::actions::broadcasts::StartBroadcast;
use crate::models::SmsBroadcast;

#[derive(Queueable)]
pub struct StartBroadcastWhenDue {
    pub broadcast_id: i64,
}

#[job(retry_for = 2.hours(), max_errors = 5)]
impl StartBroadcastWhenDue {
    pub const LOOKAHEAD_MINUTES: i64 = 70;
    const LONGEST_DELAY_SECONDS: i64 = 15 * 60;

    pub async fn time_for(broadcast: &SmsBroadcast) -> laravel::Result<()> {
        if broadcast.started_at.is_some() {
            return Ok(());
        }

        let Some(scheduled_for) = broadcast.scheduled_for else {
            return Ok(());
        };

        let now = laravel::now();
        let cutoff = now.plus(Self::LOOKAHEAD_MINUTES.minutes()).timestamp();
        let now_ts = now.timestamp();

        if scheduled_for >= now_ts && scheduled_for <= cutoff {
            Self {
                broadcast_id: broadcast.id,
            }
            .dispatch()
            .await?;
        }

        Ok(())
    }

    pub async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let Some(mut broadcast) = SmsBroadcast::query()
            .filter(SmsBroadcast::id.eq(self.broadcast_id) & SmsBroadcast::started_at.is_null())
            .first()
            .await?
        else {
            return Ok(());
        };

        let Some(scheduled_for) = broadcast.scheduled_for else {
            return Ok(());
        };

        let now = laravel::now().timestamp();
        if scheduled_for > now {
            let delay_seconds = scheduled_for
                .duration_since(now)
                .as_secs()
                .clamp(1, Self::LONGEST_DELAY_SECONDS);
            attempt.release(delay_seconds.seconds());
            return Ok(());
        }

        StartBroadcast::run(&mut broadcast).await?;

        Ok(())
    }
}
