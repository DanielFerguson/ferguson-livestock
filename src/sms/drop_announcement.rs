use laravel::prelude::Dates;

use crate::config::shop::{self, ShopConfig};
use crate::models::Drop;

pub struct DropAnnouncement;

impl DropAnnouncement {
    /// "Our next beef drop opens Saturday 10 October at 9am. Order at fergusonlivestock.com.au/order"
    pub fn body_for(drop: &Drop) -> String {
        let melbourne = drop.opens_at.in_tz(shop::TIMEZONE);
        let (date, hour24, minute) = match melbourne {
            Ok(z) => (z.format("%A %-d %B"), z.hour(), z.minute()),
            Err(_) => {
                let dt = drop.opens_at.format("%A %-d %B");
                (dt, 0, 0)
            }
        };

        let ampm = if hour24 < 12 { "am" } else { "pm" };
        let hour12 = match hour24 % 12 {
            0 => 12,
            h => h,
        };
        let time = if minute == 0 {
            format!("{hour12}{ampm}")
        } else {
            format!("{hour12}:{minute:02}{ampm}")
        };

        let config = laravel::config();
        let url = config.section::<ShopConfig>().canonical_url();
        let without_scheme = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .unwrap_or(url);
        let site = without_scheme.strip_prefix("www.").unwrap_or(without_scheme);

        format!("Our next beef drop opens {date} at {time}. Order at {site}/order")
    }
}
