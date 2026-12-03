use laravel::db;
use laravel::model::update;
use laravel::queue::{Queueable, job};

use crate::checkout::handle_stripe_event::HandleStripeEvent;
use crate::models::StripeEvent;

#[derive(Queueable)]
pub struct ProcessStripeEvent {
    pub event_id: String,
}

#[job(tries = 10, backoff = [10.seconds(), 30.seconds(), 60.seconds(), 300.seconds()])]
impl ProcessStripeEvent {
    pub async fn handle(self) -> laravel::Result<()> {
        let Some(mut event) = StripeEvent::find(&self.event_id).await? else {
            return Ok(());
        };

        if event.processed_at.is_some() {
            return Ok(());
        }

        let event_id = event.id.clone();
        db::query!("UPDATE stripe_events SET attempts = attempts + 1 WHERE id = {event_id}")
            .update()
            .await?;

        if let Err(err) = HandleStripeEvent::handle(&event).await {
            let message = err.to_string();
            let _ = update!(event {
                last_error: Some(message),
            })
            .await;
            return Err(err);
        }

        let now = laravel::now().timestamp();
        update!(event {
            processed_at: Some(now),
            last_error: None::<String>,
        })
        .await?;

        Ok(())
    }
}
