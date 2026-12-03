use laravel::mail::{Mailable, Message};
use laravel::view::{data, view};

use crate::config::shop::ShopConfig;

pub struct PushesStoppedMail {
    pub conversations_url: String,
}

impl PushesStoppedMail {
    pub fn new(conversations_url: impl Into<String>) -> Self {
        Self {
            conversations_url: conversations_url.into(),
        }
    }
}

impl Default for PushesStoppedMail {
    fn default() -> Self {
        let config = laravel::config();
        let url = config.section::<ShopConfig>().canonical_url();
        Self {
            conversations_url: format!("{url}/admin/conversations"),
        }
    }
}

impl Mailable for PushesStoppedMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject("Your phone has stopped getting notifications for new texts")
            .view(view(
                "mail.pushes-stopped",
                data! {
                    conversations_url => self.conversations_url,
                },
            )))
    }
}
