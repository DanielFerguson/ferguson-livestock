use laravel::cache;
use laravel::event::{Event, listener};
use laravel::prelude::*;
use laravel::queue::events::JobFailed;
use laravel::workflow::events::RunFailed;

use crate::config::shop::ShopConfig;
use crate::mail::in_house;
use crate::mail::job_failed_alert::JobFailedAlertMail;

const QUIET_MINUTES: i64 = 15;
const ALERT_CACHE_KEY: &str = "failed-job-alert-sent";

#[listener]
pub async fn alert_admin_of_failed_job(event: Event<JobFailed>) -> laravel::Result<()> {
    notify_failed_job(&event.job.name, &event.error.to_string()).await
}

#[listener]
pub async fn alert_admin_of_failed_workflow(event: Event<RunFailed>) -> laravel::Result<()> {
    notify_failed_job(&event.workflow, &event.error.to_string()).await
}

pub async fn notify_failed_job(job_name: &str, reason: &str) -> laravel::Result<()> {
    let admin_email = laravel::config()
        .section::<ShopConfig>()
        .admin_email
        .as_deref()
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(str::to_owned);

    let Some(email) = admin_email else {
        return Ok(());
    };

    tracing::error!(job = %job_name, reason = %reason, "A background job failed.");

    if !cache::add(ALERT_CACHE_KEY, true, QUIET_MINUTES.minutes()).await? {
        return Ok(());
    }

    if let Err(err) = in_house::to(&email)
        .send(JobFailedAlertMail::new(job_name, reason))
        .await
    {
        // The alert is a courtesy: it must never become a second failure.
        tracing::error!(error = %err, "Couldn’t email the admin about a failed job.");
    }

    Ok(())
}
