use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::ShippingAddress;
use crate::support::errors::DomainError;
use crate::support::money;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckoutSessionStatus {
    Open,
    Complete,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutSession {
    pub id: String,
    pub status: CheckoutSessionStatus,
    pub payment_status: String,
    pub url: Option<String>,
    pub order_public_id: Option<String>,
    pub payment_intent_id: Option<String>,
    pub customer_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub shipping_address: Option<ShippingAddress>,
}

impl CheckoutSession {
    pub fn from_stripe(session: &Value) -> Self {
        let customer = session.get("customer_details");
        let shipping = session
            .get("collected_information")
            .and_then(|c| c.get("shipping_details"));
        let address = shipping.and_then(|s| s.get("address"));

        let status = match json_text(session, "status").as_deref() {
            Some("complete") => CheckoutSessionStatus::Complete,
            Some("expired") => CheckoutSessionStatus::Expired,
            _ => CheckoutSessionStatus::Open,
        };

        let payment_intent_id = session.get("payment_intent").and_then(|pi| {
            pi.as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| json_text(pi, "id"))
        });

        let shipping_address = address.and_then(|addr| {
            addr.as_object().filter(|m| !m.is_empty()).map(|_| ShippingAddress {
                line1: json_text(addr, "line1"),
                line2: json_text(addr, "line2"),
                city: json_text(addr, "city"),
                state: json_text(addr, "state"),
                postal_code: json_text(addr, "postal_code"),
                country: json_text(addr, "country"),
            })
        });

        Self {
            id: json_text(session, "id").unwrap_or_default(),
            status,
            payment_status: json_text(session, "payment_status").unwrap_or_else(|| "unpaid".to_owned()),
            url: json_text(session, "url"),
            order_public_id: session.get("metadata").and_then(|m| json_text(m, "order_id")),
            payment_intent_id,
            customer_name: customer
                .and_then(|c| json_text(c, "name"))
                .or_else(|| shipping.and_then(|s| json_text(s, "name"))),
            email: customer.and_then(|c| json_text(c, "email")),
            phone: customer.and_then(|c| json_text(c, "phone")),
            shipping_address,
        }
    }

    pub fn is_paid(&self) -> bool {
        self.status == CheckoutSessionStatus::Complete
            && matches!(self.payment_status.as_str(), "paid" | "no_payment_required")
    }

    pub fn is_awaiting_payment(&self) -> bool {
        self.status == CheckoutSessionStatus::Complete && self.payment_status == "unpaid"
    }

    pub fn is_expired(&self) -> bool {
        self.status == CheckoutSessionStatus::Expired
    }
}

fn json_text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutLineItem {
    pub price: String,
    pub quantity: i32,
}

#[derive(Clone, Debug)]
pub struct NewCheckoutSession {
    pub order_public_id: String,
    pub line_items: Vec<CheckoutLineItem>,
    pub collect_shipping_address: bool,
    pub expires_at: Timestamp,
    pub success_url: String,
    pub cancel_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Price {
    pub id: String,
    pub active: bool,
    pub price_type: String,
    pub currency: String,
    pub unit_amount: Option<i32>,
    pub product_name: Option<String>,
}

pub struct PriceCheck;

impl PriceCheck {
    pub fn problems(price: Option<&Price>, expected_cents: i32) -> Vec<String> {
        let Some(price) = price else {
            return vec![
                "Stripe has no price with this ID. Check it was copied from the right Stripe account (test or live)."
                    .to_owned(),
            ];
        };

        let mut problems = Vec::new();

        if !price.active {
            problems.push("This Stripe price is archived. Unarchive it or use an active price.".to_owned());
        }

        if price.price_type != "one_time" {
            problems.push("This is a subscription price. Drops need a one-time price.".to_owned());
        }

        if price.currency != "aud" {
            problems.push(format!(
                "This price is in {}. Drops are charged in AUD.",
                price.currency.to_ascii_uppercase()
            ));
        }

        if price.unit_amount != Some(expected_cents) {
            match price.unit_amount {
                None => {
                    problems.push("This price doesn’t have a fixed amount. Use a standard, fixed price.".to_owned())
                }
                Some(actual) => problems.push(format!(
                    "Stripe charges {} for this price, but the drop says {}.",
                    money::format(actual),
                    money::format(expected_cents)
                )),
            }
        }

        problems
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookEndpoint {
    pub url: String,
    pub enabled: bool,
    pub events: Vec<String>,
}

pub struct StripeWebhookEvents;

impl StripeWebhookEvents {
    pub const REQUIRED: &'static [&'static str] = &[
        "checkout.session.completed",
        "checkout.session.expired",
        "checkout.session.async_payment_succeeded",
        "checkout.session.async_payment_failed",
        "charge.refunded",
    ];

    pub fn problems(endpoints: &[WebhookEndpoint], app_url: &str) -> Vec<String> {
        let expected_url = format!("{}/api/webhooks/stripe", app_url.trim_end_matches('/'));

        let Some(endpoint) = endpoints.iter().find(|e| e.enabled && e.url == expected_url) else {
            return vec![
                "Stripe isn’t set up to tell the site about payments. Add the webhook endpoint in Stripe.".to_owned(),
            ];
        };

        let missing: Vec<&str> = Self::REQUIRED
            .iter()
            .copied()
            .filter(|event| !endpoint.events.iter().any(|e| e == event))
            .collect();

        if missing.is_empty() {
            Vec::new()
        } else {
            vec![format!("The Stripe webhook doesn’t send {}.", missing.join(", "))]
        }
    }
}

#[async_trait]
pub trait PaymentGateway: Send + Sync {
    async fn retrieve_price(&self, price_id: &str) -> laravel::Result<Option<Price>>;
    async fn active_prices(&self) -> laravel::Result<Vec<Price>>;
    async fn webhook_endpoints(&self) -> laravel::Result<Vec<WebhookEndpoint>>;
    async fn create_checkout_session(&self, session: &NewCheckoutSession) -> laravel::Result<CheckoutSession>;
    async fn retrieve_checkout_session(&self, session_id: &str) -> laravel::Result<CheckoutSession>;
    async fn expire_checkout_session(&self, session_id: &str) -> laravel::Result<CheckoutSession>;
    async fn refund(&self, payment_intent_id: &str, idempotency_key: &str) -> laravel::Result<()>;
}

#[derive(Default)]
pub struct FakePaymentGateway {
    state: Mutex<FakePaymentState>,
}

#[derive(Default)]
struct FakePaymentState {
    prices: HashMap<String, Price>,
    endpoints: Vec<WebhookEndpoint>,
    sessions: HashMap<String, CheckoutSession>,
    created_requests: Vec<NewCheckoutSession>,
    refunds: Vec<(String, String)>,
    fail_next: Option<String>,
    counter: u64,
}

impl FakePaymentGateway {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_price(&self, price: Price) {
        self.state.lock().unwrap().prices.insert(price.id.clone(), price);
    }

    pub fn set_endpoints(&self, endpoints: Vec<WebhookEndpoint>) {
        self.state.lock().unwrap().endpoints = endpoints;
    }

    pub fn register_session(&self, session: CheckoutSession) {
        self.state.lock().unwrap().sessions.insert(session.id.clone(), session);
    }

    pub fn fail_next(&self, message: impl Into<String>) {
        self.state.lock().unwrap().fail_next = Some(message.into());
    }

    pub fn created_requests(&self) -> Vec<NewCheckoutSession> {
        self.state.lock().unwrap().created_requests.clone()
    }

    pub fn refunds(&self) -> Vec<(String, String)> {
        self.state.lock().unwrap().refunds.clone()
    }
}

#[async_trait]
impl PaymentGateway for FakePaymentGateway {
    async fn retrieve_price(&self, price_id: &str) -> laravel::Result<Option<Price>> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_next.take() {
            return Err(DomainError::PaymentProviderUnavailable(err).into());
        }
        Ok(state.prices.get(price_id).cloned())
    }

    async fn active_prices(&self) -> laravel::Result<Vec<Price>> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_next.take() {
            return Err(DomainError::PaymentProviderUnavailable(err).into());
        }
        Ok(state
            .prices
            .values()
            .filter(|p| p.active && p.price_type == "one_time" && p.currency == "aud")
            .cloned()
            .collect())
    }

    async fn webhook_endpoints(&self) -> laravel::Result<Vec<WebhookEndpoint>> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_next.take() {
            return Err(DomainError::PaymentProviderUnavailable(err).into());
        }
        Ok(state.endpoints.clone())
    }

    async fn create_checkout_session(&self, request: &NewCheckoutSession) -> laravel::Result<CheckoutSession> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_next.take() {
            return Err(DomainError::PaymentProviderUnavailable(err).into());
        }

        state.counter += 1;
        let id = format!("cs_test_fake_{}", state.counter);
        let session = CheckoutSession {
            id: id.clone(),
            status: CheckoutSessionStatus::Open,
            payment_status: "unpaid".to_owned(),
            url: Some(format!("https://checkout.stripe.test/c/pay/{id}")),
            order_public_id: Some(request.order_public_id.clone()),
            payment_intent_id: None,
            customer_name: None,
            email: None,
            phone: None,
            shipping_address: None,
        };

        state.created_requests.push(request.clone());
        state.sessions.insert(id, session.clone());

        Ok(session)
    }

    async fn retrieve_checkout_session(&self, session_id: &str) -> laravel::Result<CheckoutSession> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_next.take() {
            return Err(DomainError::PaymentProviderUnavailable(err).into());
        }

        state.sessions.get(session_id).cloned().ok_or_else(|| {
            DomainError::PaymentProviderUnavailable(format!("Unknown fake checkout session {session_id}")).into()
        })
    }

    async fn expire_checkout_session(&self, session_id: &str) -> laravel::Result<CheckoutSession> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_next.take() {
            return Err(DomainError::PaymentProviderUnavailable(err).into());
        }

        let session = state.sessions.get_mut(session_id).ok_or_else(|| {
            DomainError::PaymentProviderUnavailable(format!("Unknown fake checkout session {session_id}"))
        })?;

        if session.status == CheckoutSessionStatus::Open {
            session.status = CheckoutSessionStatus::Expired;
        }

        Ok(session.clone())
    }

    async fn refund(&self, payment_intent_id: &str, idempotency_key: &str) -> laravel::Result<()> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_next.take() {
            return Err(DomainError::PaymentProviderUnavailable(err).into());
        }

        state
            .refunds
            .push((payment_intent_id.to_owned(), idempotency_key.to_owned()));

        Ok(())
    }
}
