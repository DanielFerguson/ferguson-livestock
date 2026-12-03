use std::time::Duration;

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use laravel::cache;
use laravel::http::Method;
use laravel::http::client::{self, Backoff, Client, Error as HttpError, Response};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::config::services::StripeConfig;
use crate::services::payment_gateway::{CheckoutSession, NewCheckoutSession, PaymentGateway, Price, WebhookEndpoint};
use crate::support::errors::DomainError;

pub const STRIPE_API_BASE: &str = "https://api.stripe.com/v1";
pub const STRIPE_API_VERSION: &str = "2026-08-26.dahlia";
pub const WEBHOOK_TOLERANCE_SECONDS: i64 = 300;

fn stripe_api_base() -> String {
    std::env::var("STRIPE_API_BASE")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| STRIPE_API_BASE.to_owned())
}

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VerifiedStripeEvent {
    pub id: String,
    #[serde(rename = "type")]
    pub event_type: String,
}

#[derive(Debug, thiserror::Error)]
#[error("Invalid Stripe webhook signature")]
pub struct WebhookSignatureError;

pub struct StripePaymentGateway {
    secret: String,
    http: Client,
}

impl StripePaymentGateway {
    pub fn new(secret: impl Into<String>) -> Self {
        let http = Client::new()
            .timeout(15.seconds())
            .configure_transport(|t| t.connect_timeout(Duration::from_secs(5)));

        Self {
            secret: secret.into(),
            http,
        }
    }

    pub fn from_config() -> Self {
        let secret = laravel::config()
            .section::<StripeConfig>()
            .secret
            .clone()
            .unwrap_or_default();

        Self::new(secret)
    }

    pub fn verify_webhook_signature(
        payload: &[u8],
        signature_header: &str,
        webhook_secret: &str,
    ) -> Result<VerifiedStripeEvent, WebhookSignatureError> {
        let secret = webhook_secret.trim();
        if secret.is_empty() || signature_header.trim().is_empty() {
            return Err(WebhookSignatureError);
        }

        let mut timestamp: Option<i64> = None;
        let mut signatures: Vec<&str> = Vec::new();

        for part in signature_header.split(',') {
            let Some((key, value)) = part.trim().split_once('=') else {
                continue;
            };
            match key.trim() {
                "t" => {
                    if let Ok(ts) = value.trim().parse::<i64>() {
                        timestamp = Some(ts);
                    }
                }
                "v1" => {
                    let sig = value.trim();
                    if !sig.is_empty() {
                        signatures.push(sig);
                    }
                }
                _ => {}
            }
        }

        let Some(ts) = timestamp else {
            return Err(WebhookSignatureError);
        };

        if signatures.is_empty() {
            return Err(WebhookSignatureError);
        }

        let now_secs = laravel::now().timestamp().as_second();
        if (now_secs - ts).abs() > WEBHOOK_TOLERANCE_SECONDS {
            return Err(WebhookSignatureError);
        }

        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|_| WebhookSignatureError)?;
        mac.update(ts.to_string().as_bytes());
        mac.update(b".");
        mac.update(payload);
        let expected = mac.finalize().into_bytes();

        let matched = signatures.into_iter().any(|hex_sig| {
            let Ok(decoded) = hex::decode(hex_sig) else {
                return false;
            };
            decoded.len() == expected.len() && bool::from(decoded.ct_eq(&expected))
        });

        if !matched {
            return Err(WebhookSignatureError);
        }

        let event: VerifiedStripeEvent = serde_json::from_slice(payload).map_err(|_| WebhookSignatureError)?;
        if event.id.is_empty() || event.event_type.is_empty() {
            return Err(WebhookSignatureError);
        }

        Ok(event)
    }

    fn secret(&self) -> laravel::Result<&str> {
        let trimmed = self.secret.trim();
        if trimmed.is_empty() {
            return Err(
                DomainError::PaymentProviderUnavailable("Stripe secret key is not configured.".to_owned()).into(),
            );
        }
        Ok(trimmed)
    }

    fn request(&self, method: Method, path: &str) -> laravel::Result<client::PendingRequest> {
        let secret = self.secret()?;
        let base = stripe_api_base();
        let url = format!("{base}{path}");

        Ok(self
            .http
            .request(method, url)
            .token(secret)
            .header("Stripe-Version", STRIPE_API_VERSION)
            .retry(3, Backoff::exponential(100.milliseconds()))
            .retry_when(|err, _| match err {
                HttpError::Connection(_) => true,
                HttpError::Status(resp) => resp.server_error() || resp.status() == 429,
                _ => false,
            }))
    }

    async fn send_raw(&self, req: client::PendingRequest) -> laravel::Result<Response> {
        match req.await {
            Ok(response) => Ok(response),
            Err(HttpError::Status(response)) => Ok(*response),
            Err(error) => Err(map_http_error(error)),
        }
    }

    async fn send_json(&self, req: client::PendingRequest) -> laravel::Result<Value> {
        let response = self.send_raw(req).await?;
        parse_stripe_json(response)
    }

    async fn fetch_price(&self, price_id: &str) -> laravel::Result<Option<Price>> {
        let req = self
            .request(Method::GET, "/prices/{price_id}")?
            .url_parameters([("price_id", price_id)])
            .query([("expand[]", "product")]);

        let response = self.send_raw(req).await?;
        if response.status() == 404 {
            let body = response.json::<Value>().unwrap_or(Value::Null);
            let code = body.get("error").and_then(|e| e.get("code")).and_then(Value::as_str);
            if code == Some("resource_missing") {
                return Ok(None);
            }
            return Err(stripe_api_error(&body, response.status().as_u16()).into());
        }

        let value = parse_stripe_json(response)?;
        Ok(Some(price_from_json(&value)))
    }
}

#[async_trait]
impl PaymentGateway for StripePaymentGateway {
    async fn retrieve_price(&self, price_id: &str) -> laravel::Result<Option<Price>> {
        let cache_key = format!("stripe:price:{price_id}");
        if let Some(cached) = cache::get::<Option<Price>>(&cache_key).await? {
            return Ok(cached);
        }

        let price = self.fetch_price(price_id).await?;
        cache::put(&cache_key, &price, 5.minutes()).await?;
        Ok(price)
    }

    async fn active_prices(&self) -> laravel::Result<Vec<Price>> {
        let cache_key = "stripe:prices:active";
        if let Some(cached) = cache::get::<Vec<Price>>(cache_key).await? {
            return Ok(cached);
        }

        let mut prices = Vec::new();
        let mut starting_after: Option<String> = None;

        loop {
            let mut params = vec![
                ("active", "true".to_owned()),
                ("type", "one_time".to_owned()),
                ("currency", "aud".to_owned()),
                ("limit", "100".to_owned()),
                ("expand[]", "data.product".to_owned()),
            ];
            if let Some(after) = &starting_after {
                params.push(("starting_after", after.clone()));
            }

            let req = self.request(Method::GET, "/prices")?.query(&params);
            let list = self.send_json(req).await?;
            let data = list.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
            let last_id = data
                .last()
                .and_then(|item| item.get("id"))
                .and_then(Value::as_str)
                .map(str::to_owned);

            for item in &data {
                prices.push(price_from_json(item));
            }

            let has_more = list.get("has_more").and_then(Value::as_bool).unwrap_or(false);
            if !has_more || last_id.is_none() {
                break;
            }
            starting_after = last_id;
        }

        cache::put(cache_key, &prices, 5.minutes()).await?;
        Ok(prices)
    }

    async fn webhook_endpoints(&self) -> laravel::Result<Vec<WebhookEndpoint>> {
        let mut endpoints = Vec::new();
        let mut starting_after: Option<String> = None;

        loop {
            let mut params = vec![("limit", "100".to_owned())];
            if let Some(after) = &starting_after {
                params.push(("starting_after", after.clone()));
            }

            let req = self.request(Method::GET, "/webhook_endpoints")?.query(&params);
            let list = self.send_json(req).await?;
            let data = list.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
            let last_id = data
                .last()
                .and_then(|item| item.get("id"))
                .and_then(Value::as_str)
                .map(str::to_owned);

            for item in &data {
                let url = item.get("url").and_then(Value::as_str).unwrap_or_default().to_owned();
                let enabled = item.get("status").and_then(Value::as_str) == Some("enabled");
                let events = item
                    .get("enabled_events")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                    .unwrap_or_default();

                endpoints.push(WebhookEndpoint { url, enabled, events });
            }

            let has_more = list.get("has_more").and_then(Value::as_bool).unwrap_or(false);
            if !has_more || last_id.is_none() {
                break;
            }
            starting_after = last_id;
        }

        Ok(endpoints)
    }

    async fn create_checkout_session(&self, session: &NewCheckoutSession) -> laravel::Result<CheckoutSession> {
        let mut form: Vec<(String, String)> = vec![
            ("mode".to_owned(), "payment".to_owned()),
            ("client_reference_id".to_owned(), session.order_public_id.clone()),
            ("metadata[order_id]".to_owned(), session.order_public_id.clone()),
            (
                "payment_intent_data[metadata][order_id]".to_owned(),
                session.order_public_id.clone(),
            ),
            ("phone_number_collection[enabled]".to_owned(), "true".to_owned()),
            ("expires_at".to_owned(), session.expires_at.as_second().to_string()),
            ("success_url".to_owned(), session.success_url.clone()),
            ("cancel_url".to_owned(), session.cancel_url.clone()),
        ];

        for (index, item) in session.line_items.iter().enumerate() {
            form.push((format!("line_items[{index}][price]"), item.price.clone()));
            form.push((format!("line_items[{index}][quantity]"), item.quantity.to_string()));
        }

        if session.collect_shipping_address {
            form.push((
                "shipping_address_collection[allowed_countries][0]".to_owned(),
                "AU".to_owned(),
            ));
        }

        let req = self
            .request(Method::POST, "/checkout/sessions")?
            .header("Idempotency-Key", format!("checkout-{}", session.order_public_id))
            .form(&form);

        let value = self.send_json(req).await?;
        Ok(CheckoutSession::from_stripe(&value))
    }

    async fn retrieve_checkout_session(&self, session_id: &str) -> laravel::Result<CheckoutSession> {
        let req = self
            .request(Method::GET, "/checkout/sessions/{session_id}")?
            .url_parameters([("session_id", session_id)]);

        let value = self.send_json(req).await?;
        Ok(CheckoutSession::from_stripe(&value))
    }

    async fn expire_checkout_session(&self, session_id: &str) -> laravel::Result<CheckoutSession> {
        let current = self.retrieve_checkout_session(session_id).await?;
        if current.status != crate::services::CheckoutSessionStatus::Open {
            return Ok(current);
        }

        let req = self
            .request(Method::POST, "/checkout/sessions/{session_id}/expire")?
            .url_parameters([("session_id", session_id)]);

        let response = self.send_raw(req).await?;
        if response.status() == 400 {
            // The customer may have paid in the moment between reading and expiring it.
            return self.retrieve_checkout_session(session_id).await;
        }

        let value = parse_stripe_json(response)?;
        Ok(CheckoutSession::from_stripe(&value))
    }

    async fn refund(&self, payment_intent_id: &str, idempotency_key: &str) -> laravel::Result<()> {
        let req = self
            .request(Method::POST, "/refunds")?
            .header("Idempotency-Key", idempotency_key)
            .form([("payment_intent", payment_intent_id)]);

        self.send_json(req).await?;
        Ok(())
    }
}

fn price_from_json(value: &Value) -> Price {
    let product_name = value
        .get("product")
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);

    Price {
        id: value.get("id").and_then(Value::as_str).unwrap_or_default().to_owned(),
        active: value.get("active").and_then(Value::as_bool).unwrap_or(false),
        price_type: value.get("type").and_then(Value::as_str).unwrap_or_default().to_owned(),
        currency: value
            .get("currency")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        unit_amount: value
            .get("unit_amount")
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok()),
        product_name,
    }
}

fn map_http_error(error: HttpError) -> laravel::Error {
    DomainError::PaymentProviderUnavailable(error.to_string()).into()
}

fn parse_stripe_json(response: Response) -> laravel::Result<Value> {
    let status = response.status();
    let body = response.json::<Value>().map_err(|err| {
        laravel::Error::from(DomainError::PaymentProviderUnavailable(format!(
            "Invalid Stripe response ({status}): {err}"
        )))
    })?;

    if !status.is_success() {
        return Err(stripe_api_error(&body, status.as_u16()).into());
    }

    Ok(body)
}

fn stripe_api_error(body: &Value, status: u16) -> DomainError {
    let message = body
        .get("error")
        .and_then(|err| err.get("message"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Stripe returned HTTP {status}"));

    DomainError::PaymentProviderUnavailable(message)
}
