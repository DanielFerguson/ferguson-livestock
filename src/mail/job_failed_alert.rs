use laravel::mail::Mailable;

#[derive(Mailable)]
#[mail(
    subject = "A background job failed on the Ferguson Livestock site",
    view = "mail.job-failed-alert"
)]
pub struct JobFailedAlertMail {
    pub job_name: String,
    pub reason: String,
}

impl JobFailedAlertMail {
    pub fn new(job_name: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            job_name: job_name.into(),
            reason: reason.into(),
        }
    }
}
