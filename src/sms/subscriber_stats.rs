use std::collections::{BTreeMap, HashMap};

use laravel::prelude::*;
use laravel::time::civil;
use serde::Serialize;

use crate::config::shop;
use crate::models::Subscriber;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PostcodeCount {
    pub postcode: String,
    pub subscribers: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WeeklySignups {
    pub week_starting: String,
    pub signups: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SubscriberStatsSummary {
    pub subscribed: u64,
    pub opted_out: u64,
    pub total_ever: u64,
    pub top_postcodes: Vec<PostcodeCount>,
    pub signups_per_week: Vec<WeeklySignups>,
    pub consent_sources: BTreeMap<String, u64>,
}

pub struct SubscriberStats;

impl SubscriberStats {
    const WEEKS: usize = 12;

    pub async fn summary() -> laravel::Result<SubscriberStatsSummary> {
        let now_melbourne = laravel::now().in_tz(shop::TIMEZONE)?;
        let current_week_start = monday_of_week(now_melbourne.date());
        let first_week_start = current_week_start.minus((((Self::WEEKS - 1) * 7) as i64).days());
        let since = first_week_start.at(0, 0, 0, 0).in_tz(shop::TIMEZONE)?.timestamp();

        let recent_consents = Subscriber::query()
            .filter(Subscriber::consented_at.ge(since))
            .pluck(Subscriber::consented_at)
            .await?;

        let mut week_counts: HashMap<String, u64> = HashMap::new();
        for consented_at in recent_consents {
            if let Ok(local) = consented_at.in_tz(shop::TIMEZONE) {
                let week_start = monday_of_week(local.date()).format("%Y-%m-%d");
                *week_counts.entry(week_start).or_insert(0) += 1;
            }
        }

        let mut signups_per_week = Vec::with_capacity(Self::WEEKS);
        for week in 0..Self::WEEKS {
            let start = first_week_start.plus(((week * 7) as i64).days()).format("%Y-%m-%d");
            let signups = week_counts.get(&start).copied().unwrap_or(0);
            signups_per_week.push(WeeklySignups {
                week_starting: start,
                signups,
            });
        }

        let subscribed = Subscriber::query().filter(Subscriber::subscribed()).count().await?;
        let opted_out = Subscriber::query()
            .filter(Subscriber::unsubscribed_at.is_not_null())
            .count()
            .await?;
        let total_ever = Subscriber::query().count().await?;

        let postcodes = Subscriber::query()
            .filter(Subscriber::subscribed() & Subscriber::postcode.is_not_null())
            .pluck(Subscriber::postcode)
            .await?;

        let mut postcode_counts: HashMap<String, u64> = HashMap::new();
        for postcode in postcodes.into_iter().flatten() {
            *postcode_counts.entry(postcode).or_insert(0) += 1;
        }

        let mut top_postcodes: Vec<PostcodeCount> = postcode_counts
            .into_iter()
            .map(|(postcode, subscribers)| PostcodeCount { postcode, subscribers })
            .collect();
        top_postcodes.sort_by(|a, b| {
            b.subscribers
                .cmp(&a.subscribers)
                .then_with(|| a.postcode.cmp(&b.postcode))
        });
        top_postcodes.truncate(10);

        let sources = Subscriber::query()
            .filter(Subscriber::subscribed())
            .pluck(Subscriber::consent_source)
            .await?;

        let mut consent_sources: BTreeMap<String, u64> = BTreeMap::new();
        for source in sources {
            *consent_sources.entry(source).or_insert(0) += 1;
        }

        Ok(SubscriberStatsSummary {
            subscribed,
            opted_out,
            total_ever,
            top_postcodes,
            signups_per_week,
            consent_sources,
        })
    }
}

fn monday_of_week(date: civil::Date) -> civil::Date {
    let offset = match date.weekday() {
        civil::Weekday::Monday => 0,
        civil::Weekday::Tuesday => 1,
        civil::Weekday::Wednesday => 2,
        civil::Weekday::Thursday => 3,
        civil::Weekday::Friday => 4,
        civil::Weekday::Saturday => 5,
        civil::Weekday::Sunday => 6,
    };

    date.minus(offset.days())
}
