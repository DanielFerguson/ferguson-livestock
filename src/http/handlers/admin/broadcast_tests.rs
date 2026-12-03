use laravel::container::Inject;
use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::broadcasts;
use crate::http::handlers::admin::sms_broadcasts;
use crate::models::SmsBroadcast;
use crate::services::sms_gateway::SmsGateway;
use crate::support::australian_mobile;

pub async fn store(sms: Inject<dyn SmsGateway>, sms_broadcast: SmsBroadcast) -> laravel::Result<Redirect> {
    match broadcasts::send_test(&*sms, &sms_broadcast).await {
        Ok(phone) => {
            inertia::flash("toast", format!("Test sent to {}", australian_mobile::format(&phone)))?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(redirect!(sms_broadcasts::show, &sms_broadcast))
}
