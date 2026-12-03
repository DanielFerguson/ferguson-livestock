use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::broadcasts;
use crate::http::handlers::admin::sms_broadcasts;
use crate::models::SmsBroadcast;
use crate::support::errors::DomainError;
use crate::support::melbourne;

#[laravel::input]
#[validate(authenticated)]
pub struct ScheduleBroadcastRequest {
    #[validate(required)]
    pub scheduled_for: String,
    #[serde(default)]
    pub send_during_quiet_hours: bool,
}

pub async fn store(
    sms_broadcast: SmsBroadcast,
    Valid(input): Valid<ScheduleBroadcastRequest>,
) -> laravel::Result<Redirect> {
    let broadcast_id = sms_broadcast.id;
    let Some(at) = melbourne::parse_datetime(&input.scheduled_for) else {
        invalid!(scheduled_for => "Enter a valid date and time.");
    };

    match broadcasts::schedule(sms_broadcast, at, input.send_during_quiet_hours).await {
        Ok(saved) => {
            let formatted = saved
                .scheduled_for
                .map(melbourne::datetime_with_year)
                .unwrap_or_default();
            inertia::flash("toast", format!("Scheduled for {formatted}"))?;
        }
        Err(err) => {
            if let Some(DomainError::CannotChangeBroadcast { message, .. }) = err.downcast_ref::<DomainError>() {
                inertia::flash("toast_error", message.clone())?;
            } else {
                return Err(err);
            }
        }
    }

    Ok(redirect!(sms_broadcasts::show, broadcast_id))
}

pub async fn destroy(sms_broadcast: SmsBroadcast) -> laravel::Result<Redirect> {
    let broadcast_id = sms_broadcast.id;

    match broadcasts::unschedule(sms_broadcast).await {
        Ok(_) => {
            inertia::flash("toast", "Back to a draft")?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(redirect!(sms_broadcasts::show, broadcast_id))
}
