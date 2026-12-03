use std::fmt;

use laravel::container::singleton;
use laravel::event::Event;
use laravel::http::client;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use web_push::{
    ContentEncoding, SubscriptionInfo, Urgency, VapidSignatureBuilder, WebPushError, WebPushMessage,
    WebPushMessageBuilder,
};

use crate::config::services::VapidConfig;
use crate::models::{Order, PushSubscription, SmsMessage, Subscriber, User};
use crate::sms::conversation_list::ConversationList;
use crate::support::australian_mobile;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminPush {
    pub title: String,
    pub body: String,
    pub url: String,
}

impl AdminPush {
    pub fn for_text(text: &SmsMessage, subscriber: Option<&Subscriber>) -> Self {
        let title = subscriber
            .and_then(|sub| sub.first_name.as_deref())
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| australian_mobile::readable(&text.contact_phone));

        Self {
            title,
            body: text.body.limit(250),
            url: format!(
                "/admin/conversations?phone={}",
                urlencoding::encode(&text.contact_phone)
            ),
        }
    }

    pub fn for_arrival(order: &Order) -> Self {
        let customer = order.customer_name.as_deref().unwrap_or("A customer");
        Self {
            title: format!("{customer} is here"),
            body: order.reference(),
            url: format!("/admin/orders/{}", order.id),
        }
    }

    pub fn test() -> Self {
        Self {
            title: "Notifications are on".to_owned(),
            body: "New texts will show up like this.".to_owned(),
            url: "/admin/conversations".to_owned(),
        }
    }

    pub fn is_set_up() -> bool {
        laravel::config().section::<VapidConfig>().is_configured()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushSendReport {
    pub subscription_id: i64,
    pub endpoint: String,
    pub status: Option<u16>,
    pub success: bool,
    pub expired: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Event)]
pub struct PushNotificationFailed {
    pub user_id: i64,
    pub endpoint: String,
    pub status: Option<u16>,
    pub expired: bool,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
pub struct PushDeliveryError(pub String);

impl fmt::Display for PushDeliveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Default)]
pub struct WebPushService;

#[singleton]
async fn web_push_service() -> laravel::Result<WebPushService> {
    Ok(WebPushService::new())
}

impl WebPushService {
    pub const TTL_SECONDS: u32 = 86_400;

    pub fn new() -> Self {
        Self
    }

    pub async fn send_to_admin(&self, push: &AdminPush) -> laravel::Result<Vec<PushSendReport>> {
        let Some(admin) = User::admin().await? else {
            return Ok(Vec::new());
        };

        self.send_to_user(&admin, push).await
    }

    pub async fn send_to_user(&self, user: &User, push: &AdminPush) -> laravel::Result<Vec<PushSendReport>> {
        let config = laravel::config();
        let vapid = config.section::<VapidConfig>();
        let subscriptions = PushSubscription::for_user(user).await?;

        if subscriptions.is_empty() {
            return Ok(Vec::new());
        }

        let badge = ConversationList::attention_count().await?;
        let payload = serde_json::json!({
            "title": push.title,
            "body": push.body,
            "data": {
                "url": push.url,
                "badge": badge,
            },
        })
        .to_string();

        let mut reports = Vec::with_capacity(subscriptions.len());

        for subscription in &subscriptions {
            let report = self.send_one(user, subscription, &payload, vapid).await?;
            reports.push(report);
        }

        Ok(reports)
    }

    pub async fn handle_delivery_outcome(
        user_id: i64,
        endpoint: &str,
        status: Option<u16>,
        reason: impl Into<String>,
    ) -> laravel::Result<PushSendReport> {
        let reason = reason.into();
        let success = status.is_some_and(|code| (200..300).contains(&code));
        let expired = matches!(status, Some(404 | 410));

        if expired {
            PushSubscription::delete_by_endpoint(endpoint).await?;
        }

        if !success {
            PushNotificationFailed {
                user_id,
                endpoint: endpoint.to_owned(),
                status,
                expired,
                reason: reason.clone(),
            }
            .dispatch()
            .await?;
        }

        Ok(PushSendReport {
            subscription_id: 0,
            endpoint: endpoint.to_owned(),
            status,
            success,
            expired,
            reason,
        })
    }

    async fn send_one(
        &self,
        user: &User,
        subscription: &PushSubscription,
        payload_json: &str,
        vapid: &VapidConfig,
    ) -> laravel::Result<PushSendReport> {
        let Some(sub_info) = subscription.subscription_info() else {
            return Self::record_failure(
                user.id,
                subscription,
                None,
                false,
                "Subscription is missing encryption keys.".to_owned(),
            )
            .await;
        };

        let message = match build_encrypted_message(&sub_info, payload_json, vapid) {
            Ok(msg) => msg,
            Err(err) => {
                return Self::record_failure(user.id, subscription, None, false, err.to_string()).await;
            }
        };

        let mut pending = client::post(&subscription.endpoint).header("TTL", message.ttl.to_string());

        if let Some(urgency) = message.urgency {
            pending = pending.header("Urgency", urgency.to_string());
        }

        if let Some(topic) = message.topic {
            pending = pending.header("Topic", topic);
        }

        let response = match message.payload {
            Some(payload) => {
                pending = pending.header("Content-Encoding", payload.content_encoding.to_str());
                for (name, value) in payload.crypto_headers {
                    pending = pending.header(name, value);
                }
                pending.body(payload.content, "application/octet-stream").await
            }
            None => pending.await,
        };

        let response = match response {
            Ok(resp) => resp,
            Err(err) => {
                return Self::record_failure(user.id, subscription, None, false, err.to_string()).await;
            }
        };

        let status_code = response.status().as_u16();
        if response.successful() {
            return Ok(PushSendReport {
                subscription_id: subscription.id,
                endpoint: subscription.endpoint.clone(),
                status: Some(status_code),
                success: true,
                expired: false,
                reason: String::new(),
            });
        }

        let expired = matches!(status_code, 404 | 410);
        if expired {
            PushSubscription::delete_by_endpoint(&subscription.endpoint).await?;
        }

        let body_text = response.text().trim().to_owned();
        let reason = if body_text.is_empty() {
            format!("HTTP {status_code}")
        } else {
            body_text
        };

        Self::record_failure(user.id, subscription, Some(status_code), expired, reason).await
    }

    async fn record_failure(
        user_id: i64,
        subscription: &PushSubscription,
        status: Option<u16>,
        expired: bool,
        reason: String,
    ) -> laravel::Result<PushSendReport> {
        PushNotificationFailed {
            user_id,
            endpoint: subscription.endpoint.clone(),
            status,
            expired,
            reason: reason.clone(),
        }
        .dispatch()
        .await?;

        Ok(PushSendReport {
            subscription_id: subscription.id,
            endpoint: subscription.endpoint.clone(),
            status,
            success: false,
            expired,
            reason,
        })
    }
}

fn build_encrypted_message(
    sub_info: &SubscriptionInfo,
    payload_json: &str,
    vapid: &VapidConfig,
) -> Result<WebPushMessage, WebPushError> {
    let private_key = vapid
        .private_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(WebPushError::MissingCryptoKeys)?;

    let mut sig_builder = if private_key.contains("-----BEGIN") {
        VapidSignatureBuilder::from_pem(private_key.as_bytes(), sub_info)?
    } else {
        VapidSignatureBuilder::from_base64(private_key, sub_info)?
    };

    sig_builder.add_claim("sub", vapid.effective_subject());
    let signature = sig_builder.build()?;

    let mut builder = WebPushMessageBuilder::new(sub_info);
    builder.set_ttl(WebPushService::TTL_SECONDS);
    builder.set_urgency(Urgency::High);
    builder.set_payload(ContentEncoding::Aes128Gcm, payload_json.as_bytes());
    builder.set_vapid_signature(signature);

    builder.build()
}
