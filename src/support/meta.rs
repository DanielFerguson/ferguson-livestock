use std::collections::{BTreeMap, HashSet};

use laravel::http::Request;
use laravel::http::client;
use laravel::prelude::*;
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::config::services::MetaConfig;
use crate::config::shop::ShopConfig;
use crate::models::{Drop, MetaVisitorData, Order, OrderItem, OrderStatus, PaymentMethod, ProductType, Subscriber};
use crate::support::ad_campaign::AdCampaign;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaVisitor {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    pub fbp: Option<String>,
    pub fbc: Option<String>,
}

impl MetaVisitor {
    pub const BROWSER_COOKIE: &'static str = "_fbp";
    pub const CLICK_COOKIE: &'static str = "_fbc";

    pub fn from_request(request: &Request) -> Self {
        Self {
            ip: Some(request.ip().to_string()),
            user_agent: sanitize_text(request.header("user-agent")),
            fbp: sanitize_text(request.cookie(Self::BROWSER_COOKIE).as_deref()),
            fbc: sanitize_text(request.cookie(Self::CLICK_COOKIE).as_deref()),
        }
    }

    pub fn from_data(data: Option<&MetaVisitorData>) -> Self {
        match data {
            Some(d) => Self {
                ip: d.ip.clone(),
                user_agent: d.user_agent.clone(),
                fbp: d.fbp.clone(),
                fbc: d.fbc.clone(),
            },
            None => Self::default(),
        }
    }

    pub fn to_data(&self) -> MetaVisitorData {
        MetaVisitorData {
            ip: self.ip.clone(),
            user_agent: self.user_agent.clone(),
            fbp: self.fbp.clone(),
            fbc: self.fbc.clone(),
        }
    }

    pub fn user_data(&self) -> Map<String, Value> {
        let mut map = Map::new();

        if let Some(ip) = &self.ip {
            map.insert("client_ip_address".to_owned(), json!(ip));
        }
        if let Some(ua) = &self.user_agent {
            map.insert("client_user_agent".to_owned(), json!(ua));
        }
        if let Some(fbp) = &self.fbp {
            map.insert("fbp".to_owned(), json!(fbp));
        }
        if let Some(fbc) = &self.fbc {
            map.insert("fbc".to_owned(), json!(fbc));
        }

        map
    }
}

fn sanitize_text(value: Option<&str>) -> Option<String> {
    value.filter(|v| !v.is_empty() && v.len() <= 512).map(str::to_owned)
}

pub struct MetaEvents;

impl MetaEvents {
    const CURRENCY: &'static str = "AUD";
    const COUNTRY: &'static str = "au";

    pub fn lead(subscriber: &Subscriber, visitor: &MetaVisitor, event_id: &str, page_url: &str) -> Value {
        let mut user_data = hashed_fields([
            ("ph", normalize_phone(Some(&subscriber.phone))),
            ("fn", normalize_name(subscriber.first_name.as_deref())),
            ("zp", normalize_postcode(subscriber.postcode.as_deref())),
            ("country", Some(Self::COUNTRY.to_owned())),
        ]);

        for (k, v) in visitor.user_data() {
            user_data.entry(k).or_insert(v);
        }

        json!({
            "event_name": "Lead",
            "event_time": laravel::now().timestamp().as_second(),
            "event_id": event_id,
            "action_source": "website",
            "event_source_url": page_url,
            "user_data": Value::Object(user_data),
        })
    }

    pub async fn initiate_checkout(order: &Order, visitor: &MetaVisitor) -> laravel::Result<Value> {
        let basket = basket_for(order).await?;
        let order_url = format!("{}/order", laravel::config().section::<ShopConfig>().canonical_url());

        Ok(json!({
            "event_name": "InitiateCheckout",
            "event_time": laravel::now().timestamp().as_second(),
            "event_id": format!("checkout-{}", order.public_id),
            "action_source": "website",
            "event_source_url": order_url,
            "user_data": Value::Object(visitor.user_data()),
            "custom_data": basket,
        }))
    }

    pub async fn add_payment_info(order: &Order, visitor: &MetaVisitor) -> laravel::Result<Value> {
        let basket = basket_for(order).await?;
        let order_url = format!("{}/order", laravel::config().section::<ShopConfig>().canonical_url());

        Ok(json!({
            "event_name": "AddPaymentInfo",
            "event_time": laravel::now().timestamp().as_second(),
            "event_id": format!("payment-info-{}", order.public_id),
            "action_source": "website",
            "event_source_url": order_url,
            "user_data": Value::Object(visitor.user_data()),
            "custom_data": basket,
        }))
    }

    pub async fn purchase(order: &Order) -> laravel::Result<Value> {
        let mut basket = basket_for(order).await?;
        if let Some(obj) = basket.as_object_mut() {
            obj.insert("order_id".to_owned(), json!(order.reference()));
        }

        let names: Vec<&str> = order
            .customer_name
            .as_deref()
            .unwrap_or("")
            .split_whitespace()
            .collect();

        let address = order.shipping_address.as_ref();

        let mut user_data = hashed_fields([
            (
                "em",
                order
                    .email
                    .as_deref()
                    .map(|e| e.trim().to_lowercase())
                    .filter(|e| !e.is_empty()),
            ),
            ("ph", normalize_phone(order.phone.as_deref())),
            ("fn", normalize_name(names.first().copied())),
            (
                "ln",
                if names.len() > 1 {
                    normalize_name(names.last().copied())
                } else {
                    None
                },
            ),
            ("ct", squashed(address.and_then(|a| a.city.as_deref()))),
            ("st", squashed(address.and_then(|a| a.state.as_deref()))),
            ("zp", normalize_postcode(address.and_then(|a| a.postal_code.as_deref()))),
            ("country", Some(Self::COUNTRY.to_owned())),
        ]);

        for (k, v) in MetaVisitor::from_data(order.meta_visitor.as_ref()).user_data() {
            user_data.entry(k).or_insert(v);
        }

        let event_time = order.paid_at.unwrap_or_else(|| laravel::now().timestamp()).as_second();
        let order_url = format!("{}/order", laravel::config().section::<ShopConfig>().canonical_url());

        Ok(json!({
            "event_name": "Purchase",
            "event_time": event_time,
            "event_id": format!("purchase-{}", order.public_id),
            "action_source": "website",
            "event_source_url": order_url,
            "user_data": Value::Object(user_data),
            "custom_data": basket,
        }))
    }
}

async fn basket_for(order: &Order) -> laravel::Result<Value> {
    let mut loaded = order.clone();
    loaded.load_missing(Order::items.with(OrderItem::product)).await?;

    let mut contents = Vec::new();
    let mut num_items: i64 = 0;

    for item in loaded.items.iter() {
        if item.product.product_type == ProductType::Delivery {
            continue;
        }
        num_items += i64::from(item.quantity);
        contents.push(json!({
            "id": item.product_id.to_string(),
            "quantity": item.quantity,
        }));
    }

    let value = ((f64::from(order.total) / 100.0) * 100.0).round() / 100.0;

    Ok(json!({
        "value": value,
        "currency": MetaEvents::CURRENCY,
        "content_type": "product",
        "contents": contents,
        "num_items": num_items,
    }))
}

fn hashed_fields<'a>(fields: impl IntoIterator<Item = (&'a str, Option<String>)>) -> Map<String, Value> {
    let mut map = Map::new();

    for (key, value) in fields {
        let Some(val) = value.filter(|v| !v.is_empty()) else {
            continue;
        };
        let digest = hex::encode(Sha256::digest(val.as_bytes()));
        map.insert(key.to_owned(), json!(digest));
    }

    map
}

fn normalize_phone(phone: Option<&str>) -> Option<String> {
    let digits: String = phone.unwrap_or("").chars().filter(char::is_ascii_digit).collect();
    if digits.len() == 10 && digits.starts_with('0') {
        Some(format!("61{}", &digits[1..]))
    } else if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

fn normalize_name(name: Option<&str>) -> Option<String> {
    let trimmed = name?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_lowercase())
    }
}

fn normalize_postcode(postcode: Option<&str>) -> Option<String> {
    let cleaned: String = postcode?
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn squashed(value: Option<&str>) -> Option<String> {
    let cleaned: String = value?.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MetaSignUpsSummary {
    pub sign_ups: u64,
    pub sign_ups_last_30_days: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MetaDropSummary {
    pub sign_ups_before_drop: u64,
    pub of_whom_bought: u64,
    pub orders: usize,
    pub revenue: i64,
}

pub struct MetaAdResults;

impl MetaAdResults {
    pub async fn sign_ups() -> laravel::Result<MetaSignUpsSummary> {
        let cutoff = laravel::now().minus(30.days()).timestamp();

        let sign_ups = Subscriber::query()
            .filter(Subscriber::utm_source.eq(AdCampaign::META))
            .count()
            .await?;

        let sign_ups_last_30_days = Subscriber::query()
            .filter(Subscriber::utm_source.eq(AdCampaign::META) & Subscriber::created_at.ge(cutoff))
            .count()
            .await?;

        Ok(MetaSignUpsSummary {
            sign_ups,
            sign_ups_last_30_days,
        })
    }

    pub async fn for_drop(drop: &Drop) -> laravel::Result<MetaDropSummary> {
        let ad_sub_phones = Subscriber::query()
            .filter(Subscriber::utm_source.eq(AdCampaign::META))
            .select_column(Subscriber::phone);

        let orders = Order::query()
            .filter(Order::drop_id.eq(drop.id))
            .filter(Order::status.is_in([OrderStatus::Paid, OrderStatus::Fulfilled]))
            .filter(Order::payment_method.eq(PaymentMethod::Stripe))
            .filter(Order::utm_source.eq(AdCampaign::META) | Order::phone.is_in(ad_sub_phones))
            .get()
            .await?;

        let sign_ups_before_drop = Subscriber::query()
            .filter(Subscriber::utm_source.eq(AdCampaign::META) & Subscriber::created_at.lt(drop.opens_at))
            .count()
            .await?;

        let order_phones: HashSet<String> = orders
            .iter()
            .filter_map(|o| o.phone.clone())
            .filter(|p| !p.is_empty())
            .collect();

        let of_whom_bought = if order_phones.is_empty() {
            0
        } else {
            Subscriber::query()
                .filter(
                    Subscriber::utm_source.eq(AdCampaign::META)
                        & Subscriber::created_at.lt(drop.opens_at)
                        & Subscriber::phone.is_in(order_phones.into_iter().collect::<Vec<_>>()),
                )
                .count()
                .await?
        };

        let revenue = orders.iter().map(|o| i64::from(o.total - o.amount_refunded)).sum();

        Ok(MetaDropSummary {
            sign_ups_before_drop,
            of_whom_bought,
            orders: orders.len(),
            revenue,
        })
    }
}

pub struct MetaConversions;

impl MetaConversions {
    pub fn is_enabled() -> bool {
        laravel::config().section::<MetaConfig>().capi_enabled()
    }

    pub fn endpoint() -> String {
        let config = laravel::config();
        let meta = config.section::<MetaConfig>();
        let pixel_id = meta.pixel_id.as_deref().unwrap_or_default().trim();
        format!(
            "https://graph.facebook.com/{}/{pixel_id}/events",
            meta.graph_api_version
        )
    }

    pub async fn send(event: &Value) -> laravel::Result<()> {
        let config = laravel::config();
        let meta = config.section::<MetaConfig>();
        let mut body: BTreeMap<&str, Value> = BTreeMap::new();
        body.insert("data", json!([event]));

        if let Some(token) = meta.access_token() {
            body.insert("access_token", json!(token));
        }

        if let Some(code) = meta.test_event_code.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            body.insert("test_event_code", json!(code));
        }

        client::post(Self::endpoint())
            .configure_transport(|t| t.connect_timeout(std::time::Duration::from_secs(3)))
            .timeout(10.seconds())
            .json(&body)
            .ensure_successful()
            .await?;

        Ok(())
    }
}
