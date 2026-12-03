use laravel::mail::{Mailable, Message};
use laravel::prelude::*;
use laravel::view::{data, view};

use crate::config::shop::{self, ShopConfig};
use crate::models::{Drop, PreflightReport};

pub struct DropPreflightFinishedMail {
    pub drop: Drop,
    pub report: PreflightReport,
}

impl DropPreflightFinishedMail {
    pub fn new(drop: Drop, report: PreflightReport) -> Self {
        Self { drop, report }
    }
}

impl Mailable for DropPreflightFinishedMail {
    fn build(&self) -> laravel::Result<Message> {
        let subject = if self.report.passed {
            format!("Ready to open: {}", self.drop.name)
        } else {
            format!("Fix before opening: {}", self.drop.name)
        };

        let opens_label = self
            .drop
            .opens_at
            .in_tz(shop::TIMEZONE)
            .map(|z| z.format("%-I:%M%P %A %-d %B"))
            .unwrap_or_else(|_| self.drop.opens_at.format("%-I:%M%P %A %-d %B"));

        let config = laravel::config();
        let shop = config.section::<ShopConfig>();
        let drop_url = format!("{}/admin/drops/{}/edit", shop.canonical_url(), self.drop.id);

        Ok(Message::new().subject(subject).view(view(
            "mail.drop-preflight-finished",
            data! {
                passed => self.report.passed,
                problems => self.report.problems,
                drop_name => self.drop.name,
                opens_label,
                drop_url,
            },
        )))
    }
}
