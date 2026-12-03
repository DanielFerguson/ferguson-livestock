use laravel::mail::Mailable;
use laravel::prelude::*;

use crate::config::shop::ShopConfig;
use crate::http::handlers::admin::conversations;

#[derive(Mailable)]
#[mail(
    subject = "Your phone has stopped getting notifications for new texts",
    view = "mail.pushes-stopped"
)]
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
        let conversations_url = route!(conversations::index).unwrap_or_else(|_| {
            let config = laravel::config();
            let url = config.section::<ShopConfig>().canonical_url();
            format!("{url}/admin/conversations")
        });

        Self { conversations_url }
    }
}
