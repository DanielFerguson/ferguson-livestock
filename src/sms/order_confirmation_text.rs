use std::collections::HashSet;

use laravel::prelude::Dates;

use crate::config::shop;
use crate::models::{DeliveryMethod, Drop, Order};
use crate::sms::text::SmsText;

pub struct OrderConfirmationText;

impl OrderConfirmationText {
    const TITLES: &'static [&'static str] = &["mr", "mrs", "ms", "miss", "mx", "dr"];

    /// Compose the confirmation SMS for one person's orders (all pickups or all deliveries), with `drop` loaded.
    pub fn for_orders(orders: &[Order]) -> SmsText {
        assert!(
            !orders.is_empty(),
            "OrderConfirmationText::for_orders requires at least one order"
        );

        let name = Self::first_name(&orders[0]);
        let text = Self::compose(orders, name.as_deref());

        if name.is_some() && text.segments() > 1 {
            Self::compose(orders, None)
        } else {
            text
        }
    }

    fn compose(orders: &[Order], name: Option<&str>) -> SmsText {
        let first = &orders[0];
        let what = if orders.len() > 1 {
            format!("your {} orders", orders.len())
        } else {
            format!("order {}", first.reference())
        };

        let when = if first.delivery_method == DeliveryMethod::Delivery {
            format!(
                "We'll deliver {what} on {} after 4pm. Details:",
                Self::delivery_night(orders)
            )
        } else {
            let days = first
                .drop
                .delivery_weekdays()
                .unwrap_or_else(|| shop::PICKUP_DAYS.to_owned());
            format!("Pick up {what} {days}, {}. Address & map:", shop::PICKUP_HOURS)
        };

        let greeting = match name {
            Some(name) => format!("Thanks {name}!"),
            None => "Thanks!".to_owned(),
        };

        let body = format!("{greeting} {when} {}", first.short_link());
        SmsText::new(format!("{}{}", SmsText::SENDER, SmsText::tidy(&body)))
    }

    fn first_name(order: &Order) -> Option<String> {
        let raw = order.customer_name.as_deref().unwrap_or("");
        let name = raw.split_whitespace().find(|word| {
            let normalized = word.trim_end_matches('.').to_ascii_lowercase();
            !Self::TITLES.contains(&normalized.as_str())
        })?;

        let char_count = name.chars().count();
        if !(2..=20).contains(&char_count) || !name.chars().all(|ch| ch.is_alphabetic() || ch == '\'' || ch == '-') {
            return None;
        }

        let has_alpha = name.chars().any(char::is_alphabetic);
        let all_upper = has_alpha && name.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase);

        if all_upper {
            let mut chars = name.chars();
            let first = chars.next()?;
            let mut out = String::with_capacity(name.len());
            for ch in first.to_uppercase() {
                out.push(ch);
            }
            for ch in chars {
                for lower in ch.to_lowercase() {
                    out.push(lower);
                }
            }
            Some(out)
        } else {
            Some(name.to_owned())
        }
    }

    fn delivery_night(orders: &[Order]) -> String {
        let days: HashSet<Option<String>> = orders
            .iter()
            .map(|order| order.delivery_day.map(|d| d.format("%A")))
            .collect();

        if days.len() == 1
            && let Some(Some(day)) = days.into_iter().next()
        {
            return day;
        }

        Drop::delivery_weekdays(&orders[0].drop).unwrap_or_else(|| shop::PICKUP_DAYS.to_owned())
    }
}
