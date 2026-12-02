use laravel::db::{self, Condition};
use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{Drop, SmsMessage, Subscriber, User};
use crate::support::sms_text::SmsText;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum BroadcastStatus {
    Draft,
    Scheduled,
    Sending,
    Sent,
}

impl BroadcastStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Scheduled => "Scheduled",
            Self::Sending => "Sending",
            Self::Sent => "Sent",
        }
    }

    pub fn color(self) -> &'static str {
        match self {
            Self::Draft => "gray",
            Self::Scheduled => "info",
            Self::Sending => "warning",
            Self::Sent => "success",
        }
    }

    pub fn is_editable(self) -> bool {
        matches!(self, Self::Draft | Self::Scheduled)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, db::Json)]
pub struct BroadcastAudience {
    #[serde(default)]
    pub postcodes: Vec<String>,
    #[serde(default)]
    pub subscribers: Vec<i64>,
}

#[model]
pub struct SmsBroadcast {
    pub id: i64,
    pub body: String,
    #[default]
    pub audience: BroadcastAudience,
    pub drop_id: Option<i64>,
    pub scheduled_for: Option<Timestamp>,
    pub started_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
    pub created_by: Option<i64>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub messages: HasMany<SmsMessage>,
    #[belongs_to]
    pub drop: BelongsTo<Option<Drop>>,
    #[belongs_to(foreign_key = "created_by")]
    pub creator: BelongsTo<Option<User>>,
}

impl SmsBroadcast {
    pub fn due() -> Condition {
        Self::started_at.is_null() & Self::scheduled_for.le(laravel::now().timestamp())
    }

    pub fn status(&self) -> BroadcastStatus {
        if self.finished_at.is_some() {
            BroadcastStatus::Sent
        } else if self.started_at.is_some() {
            BroadcastStatus::Sending
        } else if self.scheduled_for.is_some() {
            BroadcastStatus::Scheduled
        } else {
            BroadcastStatus::Draft
        }
    }

    pub fn postcodes(&self) -> &[String] {
        &self.audience.postcodes
    }

    pub fn subscriber_ids(&self) -> &[i64] {
        &self.audience.subscribers
    }

    pub fn recipients(&self) -> laravel::db::Builder<Subscriber> {
        let mut query = Subscriber::query().filter(Subscriber::subscribed());

        if !self.audience.subscribers.is_empty() {
            query = query.filter(Subscriber::id.is_in(self.audience.subscribers.clone()));
        } else if !self.audience.postcodes.is_empty() {
            query = query.filter(Subscriber::postcode.is_in(self.audience.postcodes.clone()));
        }

        query
    }

    pub fn audience_label(&self) -> String {
        if !self.audience.subscribers.is_empty() {
            let count = self.audience.subscribers.len();
            let noun = if count == 1 { "subscriber" } else { "subscribers" };
            format!("{count} chosen {noun}")
        } else if !self.audience.postcodes.is_empty() {
            format!("Postcodes {}", self.audience.postcodes.join(", "))
        } else {
            "Everyone subscribed".to_owned()
        }
    }

    pub fn text(&self) -> SmsText {
        SmsText::for_broadcast(&self.body)
    }
}

#[factory(SmsBroadcast)]
pub struct SmsBroadcastFactory;

impl SmsBroadcastFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<SmsBroadcast> {
        create!(SmsBroadcast {
            body: "Our next beef drop opens Saturday at 9am.",
            audience: BroadcastAudience::default(),
        })
    }

    pub fn scheduled(self, at: Timestamp) -> Self {
        self.state(move |b, _| b.scheduled_for(Some(at)))
    }

    pub fn sent(self) -> Self {
        self.state(|b, _| {
            let now = laravel::now();
            b.started_at(&now).finished_at(now)
        })
    }
}
