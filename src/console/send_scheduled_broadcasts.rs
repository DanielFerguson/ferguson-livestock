use laravel::console::{Console, command};
use laravel::prelude::*;

use crate::actions::broadcasts;
use crate::models::SmsBroadcast;
use crate::workflows::scheduled_broadcast::{LOOKAHEAD_MINUTES, ScheduledBroadcastWorkflow};

/// Start broadcasts whose scheduled time has come, and time the start of those due within the hour.
#[command("sms:send-scheduled")]
pub async fn send_scheduled_broadcasts(console: &mut Console) -> laravel::Result<()> {
    let due = SmsBroadcast::query()
        .filter(SmsBroadcast::due())
        .order_by(SmsBroadcast::id)
        .get()
        .await?;

    for mut broadcast in due {
        if let Some(queued) = broadcasts::start(&mut broadcast).await? {
            console.info(format!("Queued {queued} texts for broadcast {}.", broadcast.id));
        }
    }

    let now = laravel::now();
    let now_ts = now.timestamp();
    let cutoff_ts = now.plus(LOOKAHEAD_MINUTES.minutes()).timestamp();

    let upcoming = SmsBroadcast::query()
        .filter(SmsBroadcast::started_at.is_null() & SmsBroadcast::scheduled_for.between(now_ts, cutoff_ts))
        .order_by(SmsBroadcast::id)
        .get()
        .await?;

    for broadcast in upcoming {
        ScheduledBroadcastWorkflow::time_for(&broadcast).await?;
    }

    Ok(())
}
