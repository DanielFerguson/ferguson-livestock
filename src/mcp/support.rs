use laravel::cache;
use laravel::model::Relation;
use laravel::str::Ulid;
use laravel::time::{Dates, Timestamp, ToSpan, civil::DateTime, tz::TimeZone};
use rand::Rng;
use rand::distr::Alphanumeric;
use rmcp::handler::server::common::{schema_for_empty_input, schema_for_input};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::handler::server::tool::{ToolCallContext, parse_json_object};
use rmcp::model::{CallToolResult, ContentBlock, Tool, ToolAnnotations};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, schemars};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::config::shop;
use crate::models::{
    Drop, DropItem, McpToken, Order, OrderItem, SmsBroadcast, SmsDirection, SmsMessage, StripeEvent, Subscriber,
};
use crate::sms::conversation_list::ConversationSummary;
use crate::sms::twilio_errors::TwilioErrors;
use crate::support::australian_mobile;
use crate::support::delivery_run::DeliveryRun;
use crate::support::errors::DomainError;
use crate::support::money;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredConfirmation {
    action: String,
    subject: String,
    fingerprint: String,
    actor_hash: Option<String>,
}

/// Ties an irreversible action to the exact preview the owner was shown.
pub struct ConfirmationTokens;

impl ConfirmationTokens {
    pub const TTL_MINUTES: i64 = 15;

    pub async fn issue<T: Serialize>(
        action: &str,
        subject: &str,
        previewed: &T,
        actor_token: Option<&McpToken>,
    ) -> laravel::Result<String> {
        let token: String = rand::rng()
            .sample_iter(&Alphanumeric)
            .take(24)
            .map(char::from)
            .collect();

        let stored = StoredConfirmation {
            action: action.to_owned(),
            subject: subject.to_owned(),
            fingerprint: fingerprint(previewed)?,
            actor_hash: actor_token.map(|t| t.token_hash.clone()),
        };

        cache::put(&cache_key(&token), stored, Self::TTL_MINUTES.minutes()).await?;

        Ok(token)
    }

    pub async fn consume<T: Serialize>(
        token: &str,
        action: &str,
        subject: &str,
        previewed: &T,
        actor_token: Option<&McpToken>,
    ) -> laravel::Result<bool> {
        let hash = token_hash(token);
        let key = format!("mcp-confirmation:{hash}");
        let lock_key = format!("mcp-confirm-lock:{hash}");
        let expected = fingerprint(previewed)?;
        let actor_hash = actor_token.map(|t| t.token_hash.clone());
        let action = action.to_owned();
        let subject = subject.to_owned();

        cache::lock(&lock_key, 5.seconds())?
            .block(5.seconds())
            .get(async move || {
                let Some(stored) = cache::get::<StoredConfirmation>(&key).await? else {
                    return Ok(false);
                };

                let actor_matches = match (&stored.actor_hash, &actor_hash) {
                    (Some(expected_hash), Some(actual)) => constant_time_eq(expected_hash, actual),
                    (None, None) => true,
                    _ => false,
                };

                let matches = stored.action == action
                    && stored.subject == subject
                    && actor_matches
                    && constant_time_eq(&stored.fingerprint, &expected);

                if matches {
                    let _ = cache::forget(&key).await;
                }

                Ok(matches)
            })
            .await
    }
}

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn cache_key(token: &str) -> String {
    format!("mcp-confirmation:{}", token_hash(token))
}

fn fingerprint<T: Serialize>(previewed: &T) -> laravel::Result<String> {
    let json = serde_json::to_string(previewed)?;
    Ok(hex::encode(Sha256::digest(json.as_bytes())))
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

pub fn token_from_context(ctx: &RequestContext<RoleServer>) -> Option<McpToken> {
    ctx.extensions
        .get::<laravel::axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<McpToken>())
        .cloned()
}

pub fn laravel_context_from_request(ctx: &RequestContext<RoleServer>) -> Option<laravel::context::Context> {
    ctx.extensions
        .get::<laravel::axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<laravel::context::Context>())
        .cloned()
}

pub struct McpAudit;

impl McpAudit {
    pub fn record(tool: &str, arguments: &Value, outcome: &str, token: Option<&McpToken>) {
        Self::record_with_duration(tool, arguments, outcome, None, token);
    }

    pub fn record_with_duration(
        tool: &str,
        arguments: &Value,
        outcome: &str,
        duration_ms: Option<u64>,
        token: Option<&McpToken>,
    ) {
        let token_id = token.map(|t| t.id);
        let redacted = redact_value(arguments);
        tracing::info!(
            target: "mcp_audit",
            tool = tool,
            token_id = ?token_id,
            outcome = outcome,
            duration_ms = ?duration_ms,
            arguments = %redacted,
            "MCP tool audit"
        );
    }
}

fn redact_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if k == "confirmation_token" {
                    out.insert(k.clone(), json!("[redacted]"));
                } else if let Value::String(s) = v
                    && s.chars().count() > 200
                {
                    let truncated: String = s.chars().take(200).collect();
                    out.insert(k.clone(), json!(format!("{truncated}…")));
                } else {
                    out.insert(k.clone(), v.clone());
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn tool_route<S, P, F, Fut>(
    name: &'static str,
    description: &'static str,
    annotations: ToolAnnotations,
    handler: F,
) -> ToolRoute<S>
where
    S: Send + Sync + 'static,
    P: DeserializeOwned + schemars::JsonSchema + Send + 'static,
    F: Fn(RequestContext<RoleServer>, P, Value) -> Fut + Send + Sync + Clone + 'static,
    Fut: std::future::Future<Output = Result<CallToolResult, ErrorData>> + Send + 'static,
{
    let schema = schema_for_input::<P>()
        .unwrap_or_else(|err| panic!("Invalid input schema for `{}`: {err}", std::any::type_name::<P>()));
    let mut tool = Tool::new(name, description, schema);
    tool.annotations = Some(annotations);

    ToolRoute::new_dyn(tool, move |mut ctx: ToolCallContext<'_, S>| {
        let handler = handler.clone();
        Box::pin(async move {
            let arguments = ctx.arguments.take().unwrap_or_default();
            let raw_args = Value::Object(arguments.clone());
            let params: P = match parse_json_object(arguments) {
                Ok(parsed) => parsed,
                Err(err) => return Ok(CallToolResult::error(vec![ContentBlock::text(err.message)]).into()),
            };
            let result = handler(ctx.request_context, params, raw_args).await?;
            Ok(result.into())
        })
    })
}

pub fn empty_tool_route<S, F, Fut>(
    name: &'static str,
    description: &'static str,
    annotations: ToolAnnotations,
    handler: F,
) -> ToolRoute<S>
where
    S: Send + Sync + 'static,
    F: Fn(RequestContext<RoleServer>) -> Fut + Send + Sync + Clone + 'static,
    Fut: std::future::Future<Output = Result<CallToolResult, ErrorData>> + Send + 'static,
{
    let mut tool = Tool::new(name, description, schema_for_empty_input());
    tool.annotations = Some(annotations);

    ToolRoute::new_dyn(tool, move |ctx: ToolCallContext<'_, S>| {
        let handler = handler.clone();
        Box::pin(async move {
            let result = handler(ctx.request_context).await?;
            Ok(result.into())
        })
    })
}

pub fn read_only_annotations() -> ToolAnnotations {
    ToolAnnotations::new().read_only(true).idempotent(true)
}

pub fn non_destructive_annotations(idempotent: bool) -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(false)
        .destructive(false)
        .idempotent(idempotent)
}

pub fn destructive_annotations(idempotent: bool, open_world: bool) -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(false)
        .destructive(true)
        .idempotent(idempotent)
        .open_world(open_world)
}

pub fn tool_json<T: Serialize>(value: &T) -> Result<CallToolResult, ErrorData> {
    let serialized = serde_json::to_value(value).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let text = serde_json::to_string(&serialized).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = Some(serialized);
    Ok(result)
}

pub fn tool_error(message: impl Into<String>) -> Result<CallToolResult, ErrorData> {
    Ok(CallToolResult::error(vec![ContentBlock::text(message.into())]))
}

pub fn domain_error_message(err: &laravel::Error) -> Option<String> {
    if let Some(domain) = err.downcast_ref::<DomainError>() {
        return Some(domain.to_string());
    }
    None
}

pub async fn run_audited_change<F, Fut, T>(
    tool: &str,
    arguments: &Value,
    token: Option<&McpToken>,
    action: F,
) -> Result<CallToolResult, ErrorData>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = laravel::Result<T>>,
    T: Serialize,
{
    match action().await {
        Ok(output) => {
            McpAudit::record(tool, arguments, "done", token);
            tool_json(&output)
        }
        Err(err) => {
            if let Some(message) = domain_error_message(&err) {
                McpAudit::record(tool, arguments, &format!("refused: {message}"), token);
                tool_error(message)
            } else {
                McpAudit::record(tool, arguments, &format!("error: {err}"), token);
                Err(ErrorData::internal_error(err.to_string(), None))
            }
        }
    }
}

pub fn parse_melbourne_datetime(raw: &str, _field: &str) -> Result<Timestamp, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "\"{raw}\" is not a date and time. Use ISO-8601, e.g. 2026-11-14T09:00:00."
        ));
    }

    if has_tz_offset(trimmed) {
        return trimmed
            .parse::<Timestamp>()
            .map_err(|_| format!("\"{trimmed}\" is not a date and time. Use ISO-8601, e.g. 2026-11-14T09:00:00."));
    }

    let civil: DateTime = trimmed
        .parse()
        .map_err(|_| format!("\"{trimmed}\" is not a date and time. Use ISO-8601, e.g. 2026-11-14T09:00:00."))?;

    let tz = TimeZone::get(shop::TIMEZONE).map_err(|_| "Shop timezone is misconfigured.".to_owned())?;

    // Disambiguate strictly so skipped or ambiguous DST times are refused.
    let zoned = tz.to_ambiguous_zoned_datetime(civil).unambiguous().map_err(|_| {
        format!(
            "\"{trimmed}\" does not exist or happens twice in {} (daylight saving change).",
            shop::TIMEZONE
        )
    })?;

    Ok(zoned.timestamp())
}

fn has_tz_offset(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.last().is_some_and(|b| *b == b'Z' || *b == b'z') {
        return true;
    }
    if let Some(t_pos) = s.find(['T', 't', ' ']) {
        let time_part = &s[t_pos + 1..];
        return time_part.contains('+') || time_part.contains('-');
    }
    false
}

pub struct OrderReference;

impl OrderReference {
    pub async fn matches(reference: &str) -> laravel::Result<Vec<Order>> {
        let trimmed = reference.trim();
        let code = trimmed
            .strip_prefix("FL-")
            .or_else(|| trimmed.strip_prefix("fl-"))
            .unwrap_or(trimmed)
            .trim_start_matches('-');

        let mut cond: Option<laravel::db::Condition> = None;

        if let Ok(ulid) = code.parse::<Ulid>() {
            cond = Some(Order::public_id.eq(ulid));
        }

        if code.len() == 6 {
            let upper = code.to_ascii_uppercase();
            let suffix_cond: laravel::db::Condition = laravel::db::raw!("upper(right(public_id, 6)) = {upper}").into();
            cond = Some(match cond {
                Some(existing) => existing | suffix_cond,
                None => suffix_cond,
            });
        }

        let Some(filter) = cond else {
            return Ok(Vec::new());
        };

        Order::query()
            .with((Order::items.with(OrderItem::product), Order::drop))
            .filter(filter)
            .limit(2)
            .get()
            .await
    }

    pub async fn matches_flexible(reference: &str) -> laravel::Result<Vec<Order>> {
        let trimmed = reference.trim();
        let code = trimmed
            .strip_prefix("FL-")
            .or_else(|| trimmed.strip_prefix("fl-"))
            .unwrap_or(trimmed)
            .trim_start_matches('-');

        let mut cond: Option<laravel::db::Condition> = None;

        if let Ok(ulid) = code.parse::<Ulid>() {
            cond = Some(Order::public_id.eq(ulid));
        }

        if code.len() == 6 {
            let upper = code.to_ascii_uppercase();
            let suffix_cond: laravel::db::Condition = laravel::db::raw!("upper(right(public_id, 6)) = {upper}").into();
            cond = Some(match cond {
                Some(existing) => existing | suffix_cond,
                None => suffix_cond,
            });
        }

        if let Ok(numeric_id) = trimmed.parse::<i64>() {
            let id_cond = Order::id.eq(numeric_id);
            cond = Some(match cond {
                Some(existing) => existing | id_cond,
                None => id_cond,
            });
        }

        let Some(filter) = cond else {
            return Ok(Vec::new());
        };

        Order::query()
            .with((Order::items.with(OrderItem::product), Order::drop, Order::feedback))
            .filter(filter)
            .limit(2)
            .get()
            .await
    }
}

pub struct BroadcastFingerprint;

impl BroadcastFingerprint {
    pub async fn build(
        broadcast: &SmsBroadcast,
        recipients: u64,
        send_at: Option<Timestamp>,
        acknowledged_quiet_hours: bool,
    ) -> Value {
        json!({
            "broadcast": broadcast.id,
            "message": broadcast.text().text,
            "audience": {
                "postcodes": broadcast.audience.postcodes,
                "subscribers": broadcast.audience.subscribers,
            },
            "recipients": recipients,
            "send_at": send_at.map(|ts| ts.to_string()),
            "acknowledged_quiet_hours": acknowledged_quiet_hours,
        })
    }
}

pub struct Presenter;

impl Presenter {
    pub fn time(ts: Option<Timestamp>) -> Option<String> {
        let ts = ts?;
        Some(
            ts.in_tz(shop::TIMEZONE)
                .map(|z| z.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
                .unwrap_or_else(|_| ts.to_string()),
        )
    }

    pub fn money(cents: i32) -> Value {
        json!({
            "cents": cents,
            "formatted": money::format(cents),
        })
    }

    pub async fn drop(drop: &Drop, with_items: bool) -> laravel::Result<Value> {
        let mut drop = drop.clone();
        drop.load_missing(
            Drop::items
                .with(DropItem::product.with(crate::models::Product::bundle.with(crate::models::Bundle::component))),
        )
        .await?;

        let status = drop.status().await?;
        let effective_closes_at = drop.effective_closes_at().await?;
        let accepts_early = drop.accepts_early_orders().await?;
        let early_url = if accepts_early {
            drop.early_access_token.as_ref().map(|token| {
                let config = laravel::config();
                let base = config.app.url.trim_end_matches('/');
                format!("{base}/early/{token}")
            })
        } else {
            None
        };

        let preflight = drop.preflight_report.as_ref().map(|report| {
            json!({
                "ran_at": Self::time(drop.preflight_ran_at),
                "passed": report.passed,
                "problems": report.problems,
            })
        });

        let mut presented = json!({
            "id": drop.id,
            "name": drop.name,
            "status": status,
            "status_label": status.label(),
            "published": drop.published_at.is_some(),
            "opens_at": Self::time(Some(drop.opens_at)),
            "closes_at": Self::time(drop.closes_at),
            "closed_by_hand_at": Self::time(drop.closed_at),
            "effective_closes_at": Self::time(effective_closes_at),
            "announced_at": Self::time(drop.announced_at),
            "early_access": {
                "enabled": accepts_early,
                "url": early_url,
            },
            "delivery_days": drop.delivery_days.0,
            "preflight": preflight,
        });

        if with_items {
            let items: Vec<Value> = drop.items.iter().map(Self::item).collect();
            if let Some(obj) = presented.as_object_mut() {
                obj.insert("items".to_owned(), Value::Array(items));
            }
        }

        Ok(presented)
    }

    pub fn item(item: &DropItem) -> Value {
        let bundle = item.product.bundle.as_ref().map(|b| {
            json!({
                "of": b.component.name,
                "units": b.units,
            })
        });

        json!({
            "id": item.id,
            "product_id": item.product_id,
            "product": item.product.name,
            "product_slug": item.product.slug,
            "product_type": item.product.product_type,
            "price": Self::money(item.price),
            "stripe_price_id": item.stripe_price_id,
            "has_own_stock": item.has_own_stock(),
            "bundle": bundle,
            "quantity": item.quantity,
            "available": item.available,
            "committed": if item.has_own_stock() { Some(item.committed()) } else { None },
            "max_per_order": item.max_per_order,
        })
    }

    pub async fn order(order: &Order, detailed: bool) -> laravel::Result<Value> {
        let mut order = order.clone();
        order
            .load_missing((Order::items.with(OrderItem::product), Order::drop))
            .await?;

        let mut presented = json!({
            "reference": order.reference(),
            "id": order.id,
            "status": order.status,
            "status_label": order.status.label(),
            "payment_method": order.payment_method,
            "drop": {
                "id": order.drop_id,
                "name": order.drop.name,
            },
            "customer": order.customer_name,
            "email": order.email,
            "phone": order.phone.as_deref().map(australian_mobile::readable),
            "delivery_method": order.delivery_method,
            "delivery_day": order.delivery_day.map(|d| d.format("%Y-%m-%d")),
            "delivery_night": order.delivery_night_short(),
            "total": Self::money(order.total),
            "amount_refunded": Self::money(order.amount_refunded),
            "paid_at": Self::time(order.paid_at),
            "fulfilled_at": Self::time(order.fulfilled_at),
            "items": DeliveryRun::items(&order),
        });

        if detailed {
            order.load_missing(Order::feedback).await?;
            let feedback = order.feedback.as_ref().map(|fb| {
                json!({
                    "rating": fb.rating,
                    "comment": fb.comment,
                    "left_at": Self::time(Some(fb.updated_at)),
                })
            });

            let lines: Vec<Value> = order
                .items
                .iter()
                .map(|line| {
                    json!({
                        "product_id": line.product_id,
                        "product": line.product.name,
                        "quantity": line.quantity,
                        "unit_price": Self::money(line.unit_price),
                        "line_total": Self::money(line.line_total()),
                        "free": line.free,
                    })
                })
                .collect();

            if let Some(obj) = presented.as_object_mut() {
                obj.insert("shipping_address".to_owned(), json!(order.shipping_address));
                obj.insert("created_at".to_owned(), json!(Self::time(Some(order.created_at))));
                obj.insert("expires_at".to_owned(), json!(Self::time(order.expires_at)));
                obj.insert("released_at".to_owned(), json!(Self::time(order.released_at)));
                obj.insert("refunded_at".to_owned(), json!(Self::time(order.refunded_at)));
                obj.insert(
                    "stripe_checkout_session_id".to_owned(),
                    json!(order.stripe_checkout_session_id),
                );
                obj.insert(
                    "stripe_payment_intent_id".to_owned(),
                    json!(order.stripe_payment_intent_id),
                );
                obj.insert("page_url".to_owned(), json!(order.page_url()));
                obj.insert("feedback".to_owned(), json!(feedback));
                obj.insert("lines".to_owned(), Value::Array(lines));
            }
        }

        Ok(presented)
    }

    pub fn subscriber(subscriber: &Subscriber) -> Value {
        let joined_from_ad = subscriber.utm_source.as_ref().map(|source| {
            json!({
                "source": source,
                "medium": subscriber.utm_medium,
                "campaign": subscriber.utm_campaign,
            })
        });

        json!({
            "id": subscriber.id,
            "first_name": subscriber.first_name,
            "phone": subscriber.phone,
            "phone_readable": australian_mobile::readable(&subscriber.phone),
            "postcode": subscriber.postcode,
            "subscribed": subscriber.is_subscribed(),
            "consented_at": Self::time(Some(subscriber.consented_at)),
            "consent_source": subscriber.consent_source,
            "unsubscribed_at": Self::time(subscriber.unsubscribed_at),
            "joined_from_ad": joined_from_ad,
        })
    }

    pub async fn broadcast(broadcast: &SmsBroadcast) -> laravel::Result<Value> {
        let statuses = broadcast.messages().pluck(SmsMessage::status).await?;

        let mut counts: Map<String, Value> = Map::new();
        let mut tally: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for status in statuses {
            let key = serde_json::to_value(status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            *tally.entry(key).or_insert(0) += 1;
        }
        for (k, v) in tally {
            counts.insert(k, json!(v));
        }

        Ok(json!({
            "id": broadcast.id,
            "status": broadcast.status(),
            "body": broadcast.body,
            "audience": broadcast.audience_label(),
            "drop_id": broadcast.drop_id,
            "scheduled_for": Self::time(broadcast.scheduled_for),
            "started_at": Self::time(broadcast.started_at),
            "finished_at": Self::time(broadcast.finished_at),
            "messages": Value::Object(counts),
        }))
    }

    pub fn message(message: &SmsMessage) -> Value {
        let read = if message.direction == SmsDirection::Outbound {
            None
        } else {
            Some(message.read_at.is_some())
        };

        json!({
            "id": message.id,
            "direction": message.direction,
            "body": message.body,
            "status": message.status,
            "at": Self::time(Some(message.created_at)),
            "read": read,
            "from_broadcast": message.sms_broadcast_id,
            "error": TwilioErrors::explain(message.error_code),
        })
    }

    pub fn conversation(summary: &ConversationSummary) -> Value {
        json!({
            "phone": summary.phone,
            "phone_readable": australian_mobile::readable(&summary.phone),
            "name": summary.name,
            "last_message": Self::message(&summary.last),
            "unread": summary.unread,
            "needs_reply": summary.needs_reply,
            "flagged_for_follow_up": summary.follow_up,
            "opted_out": summary.opted_out,
        })
    }

    pub fn stripe_event(event: &StripeEvent) -> Value {
        json!({
            "id": event.id,
            "type": event.event_type,
            "received_at": Self::time(Some(event.received_at)),
            "processed_at": Self::time(event.processed_at),
            "attempts": event.attempts,
            "last_error": event.last_error,
        })
    }
}
