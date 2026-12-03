use laravel::container::Inject;
use laravel::queue::{Queueable, job};

use crate::models::{Order, SmsMessage, Subscriber};
use crate::services::web_push::{AdminPush, WebPushService};

#[derive(Queueable)]
pub struct SendAdminPushJob {
    pub title: String,
    pub body: String,
    pub url: String,
}

impl SendAdminPushJob {
    pub fn from_push(push: AdminPush) -> Self {
        Self {
            title: push.title,
            body: push.body,
            url: push.url,
        }
    }

    pub fn for_text(text: &SmsMessage, subscriber: Option<&Subscriber>) -> Self {
        Self::from_push(AdminPush::for_text(text, subscriber))
    }

    pub fn for_arrival(order: &Order) -> Self {
        Self::from_push(AdminPush::for_arrival(order))
    }

    pub fn test() -> Self {
        Self::from_push(AdminPush::test())
    }
}

#[job]
impl SendAdminPushJob {
    pub async fn handle(self, web_push: Inject<WebPushService>) -> laravel::Result<()> {
        let push = AdminPush {
            title: self.title,
            body: self.body,
            url: self.url,
        };

        web_push.send_to_admin(&push).await?;

        Ok(())
    }
}
