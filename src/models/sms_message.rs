use laravel::db;
use laravel::model::{BelongsTo, Draft, Faker, HasMany, Hooks, IntoCreate, create, factory, model, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{Order, SmsBroadcast, Subscriber};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SmsDirection {
    Outbound,
    Inbound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SmsStatus {
    Queued,
    Sending,
    Sent,
    Delivered,
    Undelivered,
    Failed,
    Skipped,
    Received,
}

impl SmsStatus {
    pub const ALL: [Self; 8] = [
        Self::Queued,
        Self::Sending,
        Self::Sent,
        Self::Delivered,
        Self::Undelivered,
        Self::Failed,
        Self::Skipped,
        Self::Received,
    ];

    pub fn from_twilio(status: &str) -> Option<Self> {
        match status {
            "accepted" | "scheduled" | "queued" | "sending" | "sent" => Some(Self::Sent),
            "delivered" | "read" => Some(Self::Delivered),
            "undelivered" => Some(Self::Undelivered),
            "failed" | "canceled" => Some(Self::Failed),
            _ => None,
        }
    }

    fn stage(self) -> u8 {
        match self {
            Self::Queued => 0,
            Self::Sending => 1,
            Self::Sent => 2,
            Self::Delivered | Self::Undelivered | Self::Failed | Self::Skipped | Self::Received => 3,
        }
    }

    pub fn is_after(self, other: Self) -> bool {
        self.stage() > other.stage()
    }

    pub fn is_final(self) -> bool {
        self.stage() == 3
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Waiting",
            Self::Sending => "Sending",
            Self::Sent => "Sent",
            Self::Delivered => "Delivered",
            Self::Undelivered => "Not delivered",
            Self::Failed => "Failed",
            Self::Skipped => "Opted out first",
            Self::Received => "Received",
        }
    }

    pub fn color(self) -> &'static str {
        match self {
            Self::Queued | Self::Sending | Self::Skipped => "gray",
            Self::Sent => "info",
            Self::Delivered | Self::Received => "success",
            Self::Undelivered | Self::Failed => "danger",
        }
    }
}

#[model(hooks)]
pub struct SmsMessage {
    pub id: i64,
    pub subscriber_id: Option<i64>,
    pub contact_phone: String,
    pub sms_broadcast_id: Option<i64>,
    pub direction: SmsDirection,
    pub to: String,
    pub from: String,
    pub body: String,
    pub status: SmsStatus,
    pub twilio_sid: Option<String>,
    pub segments: Option<i16>,
    pub error_code: Option<i32>,
    #[default]
    pub is_sign_up_confirmation: bool,
    #[default]
    pub is_order_confirmation: bool,
    pub sent_at: Option<Timestamp>,
    pub delivered_at: Option<Timestamp>,
    pub read_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub subscriber: BelongsTo<Option<Subscriber>>,
    #[belongs_to(foreign_key = "sms_broadcast_id")]
    pub broadcast: BelongsTo<Option<SmsBroadcast>>,
    #[has_many(foreign_key = "confirmation_sms_message_id")]
    pub orders: HasMany<Order>,
}

impl Hooks for SmsMessage {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        if draft.get(SmsMessage::contact_phone).is_none()
            && let Some(&direction) = draft.get(SmsMessage::direction)
        {
            let phone = match direction {
                SmsDirection::Inbound => draft.get(SmsMessage::from).cloned(),
                SmsDirection::Outbound => draft.get(SmsMessage::to).cloned(),
            };

            if let Some(phone) = phone {
                draft.set(SmsMessage::contact_phone, phone);
            }
        }

        Ok(())
    }
}

impl SmsMessage {
    pub async fn claim_next(broadcast_id: i64) -> laravel::Result<Option<Self>> {
        db::transaction(async |_| {
            let Some(mut message) = Self::query()
                .with(Self::subscriber)
                .filter(Self::sms_broadcast_id.eq(broadcast_id) & Self::status.eq(SmsStatus::Queued))
                .order_by(Self::id)
                .skip_locked()
                .first()
                .await?
            else {
                return Ok(None);
            };

            update!(message {
                status: SmsStatus::Sending
            })
            .await?;

            Ok(Some(message))
        })
        .await
    }

    pub async fn record_status(&self, status: SmsStatus, error_code: Option<i32>) -> laravel::Result<()> {
        let earlier: Vec<SmsStatus> = SmsStatus::ALL.into_iter().filter(|s| status.is_after(*s)).collect();

        if earlier.is_empty() {
            return Ok(());
        }

        let mut query = Self::query()
            .filter(Self::id.eq(self.id) & Self::status.is_in(earlier))
            .update()
            .status(status);

        if let Some(code) = error_code {
            query = query.error_code(Some(code));
        }

        if status == SmsStatus::Delivered {
            query = query.delivered_at(laravel::now());
        }

        query.await?;

        Ok(())
    }

    pub async fn mark_sent(&mut self, sid: &str, segments: i16) -> laravel::Result<()> {
        update!(self {
            status: SmsStatus::Sent,
            twilio_sid: Some(sid.to_owned()),
            segments: Some(segments),
            sent_at: Some(laravel::now().timestamp()),
        })
        .await?;

        Ok(())
    }

    pub async fn mark_failed(&mut self, error_code: Option<i32>) -> laravel::Result<()> {
        update!(self {
            status: SmsStatus::Failed,
            error_code,
        })
        .await?;

        Ok(())
    }
}

#[factory(SmsMessage)]
pub struct SmsMessageFactory;

impl SmsMessageFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<SmsMessage> {
        let to = format!("+614{:08}", fake.number(10_000_000..=99_999_999));

        create!(SmsMessage {
            contact_phone: &to,
            direction: SmsDirection::Outbound,
            to,
            from: "+61485048980",
            body: "Ferguson Livestock: Hello!",
            status: SmsStatus::Sent,
        })
    }

    pub fn inbound(self, from: impl Into<String>) -> Self {
        let from = from.into();
        self.state(move |msg, _| {
            msg.direction(SmsDirection::Inbound)
                .from(&from)
                .contact_phone(&from)
                .to("+61485048980")
                .status(SmsStatus::Received)
        })
    }

    pub fn queued(self) -> Self {
        self.state(|msg, _| msg.status(SmsStatus::Queued))
    }
}
