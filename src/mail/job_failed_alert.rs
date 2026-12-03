use laravel::mail::{Mailable, Message};
use laravel::view::{data, view};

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

impl Mailable for JobFailedAlertMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject("A background job failed on the Ferguson Livestock site")
            .view(view(
                "mail.job-failed-alert",
                data! {
                    job_name => self.job_name,
                    reason => self.reason,
                },
            )))
    }
}
