use laravel::db;
use laravel::model::{BelongsTo, Draft, Faker, HasMany, HasOne, Hooks, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Ulid;
use laravel::time::{Timestamp, ToSpan, civil::Date};
use rand::Rng;
use rand::distr::Alphanumeric;
use serde::{Deserialize, Serialize};

use crate::config::shop::{self, ShopConfig};
use crate::models::{Drop, OrderFeedback, OrderItem, SmsMessage};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    Pending,
    Processing,
    Paid,
    Fulfilled,
    Expired,
    Failed,
    CashOwed,
}

impl OrderStatus {
    pub const PLACED: [Self; 4] = [Self::Paid, Self::Processing, Self::Fulfilled, Self::CashOwed];
    pub const TO_FULFIL: [Self; 2] = [Self::Paid, Self::CashOwed];
    pub const NOT_PAID: [Self; 3] = [Self::Pending, Self::Expired, Self::Failed];

    pub fn is_placed(self) -> bool {
        Self::PLACED.contains(&self)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "At checkout",
            Self::Processing => "Payment clearing",
            Self::Paid => "Paid",
            Self::Fulfilled => "Fulfilled",
            Self::Expired => "Abandoned",
            Self::Failed => "Payment failed",
            Self::CashOwed => "Cash owed",
        }
    }

    pub fn color(self) -> &'static str {
        match self {
            Self::Pending | Self::Expired => "gray",
            Self::Processing | Self::CashOwed => "warning",
            Self::Paid => "success",
            Self::Fulfilled => "info",
            Self::Failed => "danger",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum PaymentMethod {
    Stripe,
    Cash,
}

impl PaymentMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stripe => "Stripe",
            Self::Cash => "Cash",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum DeliveryMethod {
    Delivery,
    Pickup,
}

impl DeliveryMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Delivery => "Delivery",
            Self::Pickup => "Farm pickup",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, db::Json)]
pub struct ShippingAddress {
    pub line1: Option<String>,
    pub line2: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub postal_code: Option<String>,
    pub country: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, db::Json)]
pub struct MetaVisitorData {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    pub fbp: Option<String>,
    pub fbc: Option<String>,
}

#[model(hooks)]
pub struct Order {
    pub id: i64,
    pub public_id: Ulid,
    #[default]
    pub access_token: String,
    pub drop_id: i64,
    pub status: OrderStatus,
    #[default]
    pub payment_method: PaymentMethod,
    pub delivery_method: DeliveryMethod,
    pub delivery_day: Option<Date>,
    pub customer_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub shipping_address: Option<ShippingAddress>,
    pub total: i32,
    #[default]
    pub amount_refunded: i32,
    pub stripe_checkout_session_id: Option<String>,
    pub stripe_payment_intent_id: Option<String>,
    pub session_fingerprint: Option<String>,
    #[default]
    pub via_early_access: bool,
    pub meta_visitor: Option<MetaVisitorData>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
    pub expires_at: Option<Timestamp>,
    pub paid_at: Option<Timestamp>,
    pub confirmation_sms_message_id: Option<i64>,
    pub released_at: Option<Timestamp>,
    pub fulfilled_at: Option<Timestamp>,
    pub refunded_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub drop: BelongsTo<Drop>,
    #[belongs_to(foreign_key = "confirmation_sms_message_id")]
    pub confirmation_text: BelongsTo<Option<SmsMessage>>,
    #[has_many]
    pub items: HasMany<OrderItem>,
    #[has_one]
    pub feedback: HasOne<Option<OrderFeedback>>,
}

impl Hooks for Order {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        if draft.get(Order::access_token).is_none() {
            draft.set(Order::access_token, Order::generate_access_token());
        }

        Ok(())
    }
}

impl Order {
    pub const ACCESS_TOKEN_LENGTH: usize = 16;
    pub const ACCESS_TOKEN_PATTERN: &'static str = "[A-Za-z0-9]{16}";

    pub fn placed_statuses() -> &'static [OrderStatus] {
        &OrderStatus::PLACED
    }

    pub fn generate_access_token() -> String {
        rand::rng()
            .sample_iter(&Alphanumeric)
            .take(Self::ACCESS_TOKEN_LENGTH)
            .map(char::from)
            .collect()
    }

    pub fn is_valid_access_token(token: &str) -> bool {
        token.len() == Self::ACCESS_TOKEN_LENGTH && token.bytes().all(|b| b.is_ascii_alphanumeric())
    }

    pub fn reference(&self) -> String {
        let id = self.public_id.to_string();
        let suffix = &id[id.len().saturating_sub(6)..];
        format!("FL-{}", suffix.to_ascii_uppercase())
    }

    pub fn page_path(&self) -> String {
        format!("/orders/{}", self.access_token)
    }

    pub fn page_url(&self) -> String {
        let config = laravel::config();
        let app_url = config.app.url.trim_end_matches('/');
        format!("{app_url}{}", self.page_path())
    }

    pub fn short_link(&self) -> String {
        if let Some(short) = laravel::config().section::<ShopConfig>().short_domain() {
            format!("https://{short}/{}", self.access_token)
        } else {
            self.page_url()
        }
    }

    pub fn delivery_night(&self, drop: Option<&Drop>) -> Option<String> {
        if self.delivery_method != DeliveryMethod::Delivery {
            return None;
        }

        if let Some(day) = self.delivery_day {
            return Some(format!("{} night, {}", day.format("%A"), day.format("%-d %B")));
        }

        let weekdays = drop.and_then(Drop::delivery_weekdays);
        Some(format!("{} night", weekdays.as_deref().unwrap_or("Either")))
    }

    pub fn delivery_night_short(&self) -> Option<String> {
        if self.delivery_method != DeliveryMethod::Delivery {
            return None;
        }

        Some(
            self.delivery_day
                .map(|d| d.format("%a %-d %b"))
                .unwrap_or_else(|| "Either night".to_owned()),
        )
    }

    pub fn delivery_summary(&self) -> String {
        match self.delivery_night_short() {
            None => "Farm pickup".to_owned(),
            Some(night) => format!("Delivery, {night}"),
        }
    }

    pub fn fulfilled_day(&self) -> Option<String> {
        let fulfilled = self.fulfilled_at?;
        Some(
            fulfilled
                .in_tz(shop::TIMEZONE)
                .map(|z| z.format("%a %-d %b"))
                .unwrap_or_else(|_| fulfilled.format("%a %-d %b")),
        )
    }

    pub fn is_refunded_in_full(&self) -> bool {
        self.total > 0 && self.amount_refunded >= self.total
    }

    pub fn first_name(&self) -> Option<&str> {
        self.customer_name
            .as_deref()
            .and_then(|name| name.trim().split(' ').next())
            .filter(|part| !part.is_empty())
    }

    pub fn email_hint(&self) -> Option<String> {
        let email = self.email.as_deref()?;
        let (name, domain) = email.split_once('@')?;
        let first = name.chars().next().map(|c| c.to_string()).unwrap_or_default();
        Some(format!("{first}•••@{domain}"))
    }
}

#[factory(Order)]
pub struct OrderFactory;

impl OrderFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Order> {
        create!(Order {
            public_id: laravel::str::ulid(),
            drop: Drop::factory(),
            status: OrderStatus::Pending,
            payment_method: PaymentMethod::Stripe,
            delivery_method: DeliveryMethod::Pickup,
            total: 16000_i32,
            session_fingerprint: Some(fake.alphanumeric(32)),
            expires_at: Some(laravel::now().plus(15.minutes()).timestamp()),
        })
    }

    pub fn paid(self) -> Self {
        self.state(|order, fake| {
            order
                .status(OrderStatus::Paid)
                .paid_at(laravel::now())
                .customer_name(Some(fake.name()))
                .email(Some(fake.email()))
                .phone(Some("+61412345678".to_owned()))
        })
    }

    pub fn fulfilled(self) -> Self {
        self.paid()
            .state(|order, _| order.status(OrderStatus::Fulfilled).fulfilled_at(laravel::now()))
    }

    pub fn processing(self) -> Self {
        self.state(|order, _| order.status(OrderStatus::Processing))
    }

    pub fn expired(self) -> Self {
        self.state(|order, _| order.status(OrderStatus::Expired).released_at(laravel::now()))
    }

    pub fn failed(self) -> Self {
        self.state(|order, _| order.status(OrderStatus::Failed).released_at(laravel::now()))
    }

    pub fn cash_owed(self) -> Self {
        self.state(|order, fake| {
            order
                .status(OrderStatus::CashOwed)
                .payment_method(PaymentMethod::Cash)
                .customer_name(Some(fake.name()))
                .session_fingerprint(None::<String>)
                .expires_at(None::<Timestamp>)
        })
    }

    pub fn delivery(self, day: Option<Date>) -> Self {
        self.state(move |order, _| {
            order
                .delivery_method(DeliveryMethod::Delivery)
                .delivery_day(day)
                .shipping_address(Some(ShippingAddress {
                    line1: Some("10 Main St".to_owned()),
                    line2: None,
                    city: Some("Ballarat".to_owned()),
                    state: Some("VIC".to_owned()),
                    postal_code: Some("3350".to_owned()),
                    country: Some("AU".to_owned()),
                }))
        })
    }
}
