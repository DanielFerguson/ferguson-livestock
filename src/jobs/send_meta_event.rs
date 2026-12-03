use laravel::http::client::Error as ClientError;
use laravel::queue::{Attempt, Queueable, job};
use serde_json::Value;

use crate::support::meta::MetaConversions;

#[derive(Queueable)]
pub struct SendMetaEvent {
    pub event: Value,
}

#[job(tries = 5, backoff = [60.seconds(), 300.seconds(), 900.seconds(), 3600.seconds()])]
impl SendMetaEvent {
    pub async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        if let Err(err) = MetaConversions::send(&self.event).await {
            if let Some(ClientError::Status(response)) = err.downcast_ref::<ClientError>()
                && response.client_error()
                && response.status() != 429
            {
                attempt.fail(err);
                return Ok(());
            }

            return Err(err);
        }

        Ok(())
    }
}
