use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::broadcasts;
use crate::http::handlers::admin::sms_broadcasts;
use crate::models::SmsBroadcast;
use crate::support::errors::DomainError;

#[laravel::input]
#[validate(authenticated)]
pub struct SendBroadcastNowRequest {
    #[serde(default)]
    pub send_during_quiet_hours: bool,
}

pub async fn store(
    mut sms_broadcast: SmsBroadcast,
    Valid(input): Valid<SendBroadcastNowRequest>,
) -> laravel::Result<Redirect> {
    match broadcasts::send_now(&mut sms_broadcast, input.send_during_quiet_hours).await {
        Ok(queued) => {
            let noun = if queued == 1 { "subscriber" } else { "subscribers" };
            inertia::flash("toast", format!("Sending to {queued} {noun}"))?;
        }
        Err(err) => {
            if let Some(DomainError::CannotChangeBroadcast { message, .. }) = err.downcast_ref::<DomainError>() {
                inertia::flash("toast_error", message.clone())?;
            } else {
                return Err(err);
            }
        }
    }

    Ok(redirect!(sms_broadcasts::show, &sms_broadcast))
}
