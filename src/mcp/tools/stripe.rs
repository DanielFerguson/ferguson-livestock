use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::jobs::process_stripe_event::ProcessStripeEvent;
use crate::mcp::support::{
    McpAudit, Presenter, empty_tool_route, non_destructive_annotations, parse_melbourne_datetime,
    read_only_annotations, token_from_context, tool_error, tool_json, tool_route,
};
use crate::models::{Order, StripeEvent};
use crate::services::{PaymentGateway, StripeWebhookEvents};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StripeEventState {
    All,
    Unprocessed,
    Failing,
    Processed,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListStripeEventsInput {
    /// Event type, e.g. checkout.session.completed.
    #[serde(rename = "type")]
    pub event_type: Option<String>,
    /// Defaults to all.
    pub state: Option<StripeEventState>,
    /// Only events received at or after this time (ISO-8601).
    pub since: Option<String>,
    /// How many to return, 1 to 100. Defaults to 25.
    pub limit: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct StripeEventIdInput {
    /// The Stripe event id, evt_…
    pub event_id: String,
}

pub fn router<S: Send + Sync + 'static>() -> ToolRouter<S> {
    ToolRouter::new()
        .with_route(tool_route(
            "list-stripe-events",
            "Stripe webhook events the site received, newest first. Filter by type, or by state: all, unprocessed, failing (unprocessed with an error), processed.",
            read_only_annotations(),
            list_stripe_events,
        ))
        .with_route(tool_route(
            "get-stripe-event",
            "One Stripe event with its processing state and a summary of the object it is about (checkout session, charge). Includes the order it matched, if any.",
            read_only_annotations(),
            get_stripe_event,
        ))
        .with_route(tool_route(
            "retry-stripe-event",
            "Process a Stripe webhook event again. Only for an event that has not been processed (see list-stripe-events with state failing). It runs in the background; check get-stripe-event afterwards.",
            non_destructive_annotations(true),
            retry_stripe_event,
        ))
        .with_route(empty_tool_route(
            "list-stripe-prices",
            "The active one-time AUD prices in Stripe, for choosing a stripe_price_id when adding an item to a drop. Cached for five minutes.",
            read_only_annotations(),
            list_stripe_prices,
        ))
        .with_route(empty_tool_route(
            "check-stripe-setup",
            "Is Stripe wired up to this site? Checks the webhook endpoint exists, is enabled and sends every event the site needs, and counts events that failed to process.",
            read_only_annotations(),
            check_stripe_setup,
        ))
}

async fn list_stripe_events(
    _ctx: RequestContext<RoleServer>,
    input: ListStripeEventsInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let limit = input.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return tool_error("limit must be between 1 and 100.");
    }

    let mut query = StripeEvent::query();

    if let Some(event_type) = input.event_type.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if event_type.chars().count() > 100 {
            return tool_error("type may not be greater than 100 characters.");
        }
        query = query.filter(StripeEvent::event_type.eq(event_type));
    }

    if let Some(since_raw) = input.since.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let since = match parse_melbourne_datetime(since_raw, "since") {
            Ok(ts) => ts,
            Err(msg) => return tool_error(msg),
        };
        query = query.filter(StripeEvent::received_at.ge(since));
    }

    match input.state.unwrap_or(StripeEventState::All) {
        StripeEventState::All => {}
        StripeEventState::Unprocessed => {
            query = query.filter(StripeEvent::processed_at.is_null());
        }
        StripeEventState::Failing => {
            query = query.filter(StripeEvent::processed_at.is_null() & StripeEvent::last_error.is_not_null());
        }
        StripeEventState::Processed => {
            query = query.filter(StripeEvent::processed_at.is_not_null());
        }
    }

    let events = query
        .order_by(StripeEvent::received_at.desc())
        .limit(limit)
        .get()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let presented: Vec<Value> = events.iter().map(Presenter::stripe_event).collect();
    tool_json(&json!({ "events": presented }))
}

async fn get_stripe_event(
    _ctx: RequestContext<RoleServer>,
    input: StripeEventIdInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let event_id = input.event_id.trim();
    if event_id.is_empty() || event_id.chars().count() > 100 {
        return tool_error("event_id is required (max 100 chars).");
    }

    let Some(event) = StripeEvent::find(event_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "No Stripe event with id {event_id}. Use list-stripe-events to find one."
        ));
    };

    let object = event.object();
    let obj_id = object.and_then(|o| o.get("id")).and_then(Value::as_str);
    let session_id = obj_id.filter(|id| id.starts_with("cs_"));
    let intent_id = object.and_then(|o| o.get("payment_intent")).and_then(Value::as_str);

    let matched_order = match (session_id, intent_id) {
        (Some(sid), Some(iid)) => Order::query()
            .filter(Order::stripe_checkout_session_id.eq(sid) | Order::stripe_payment_intent_id.eq(iid))
            .first()
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        (Some(sid), None) => Order::query()
            .filter(Order::stripe_checkout_session_id.eq(sid))
            .first()
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        (None, Some(iid)) => Order::query()
            .filter(Order::stripe_payment_intent_id.eq(iid))
            .first()
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        (None, None) => None,
    };

    let mut base = Presenter::stripe_event(&event);
    if let Some(map) = base.as_object_mut() {
        map.insert(
            "object".to_owned(),
            json!({
                "id": obj_id,
                "object": object.and_then(|o| o.get("object")).and_then(Value::as_str),
                "status": object
                    .and_then(|o| o.get("status").or_else(|| o.get("payment_status")))
                    .and_then(Value::as_str),
                "amount": object.and_then(|o| o.get("amount_total").or_else(|| o.get("amount"))),
                "amount_refunded": object.and_then(|o| o.get("amount_refunded")),
                "currency": object.and_then(|o| o.get("currency")).and_then(Value::as_str),
                "payment_intent": intent_id,
            }),
        );
        map.insert(
            "matched_order".to_owned(),
            json!(matched_order.as_ref().map(Order::reference)),
        );
    }

    tool_json(&base)
}

async fn retry_stripe_event(
    ctx: RequestContext<RoleServer>,
    input: StripeEventIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let event_id = input.event_id.trim();
    if event_id.is_empty() || event_id.chars().count() > 100 {
        return tool_error("event_id is required (max 100 chars).");
    }

    let Some(event) = StripeEvent::find(event_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!("No Stripe event with id {event_id}."));
    };

    if event.processed_at.is_some() {
        return tool_error("That event was already processed, so there is nothing to retry.");
    }

    ProcessStripeEvent {
        event_id: event.id.clone(),
    }
    .dispatch()
    .await
    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let token = token_from_context(&ctx);
    McpAudit::record("retry-stripe-event", &raw, "queued", token.as_ref());

    tool_json(&json!({
        "queued": true,
        "event_id": event.id,
        "type": event.event_type,
    }))
}

async fn list_stripe_prices(_ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
    let gateway = laravel::resolve::<dyn PaymentGateway>()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let prices = match gateway.active_prices().await {
        Ok(prices) => prices,
        Err(err) => return tool_error(format!("Could not reach Stripe: {err}")),
    };

    let presented: Vec<Value> = prices
        .into_iter()
        .map(|price| {
            json!({
                "id": price.id,
                "product_name": price.product_name,
                "amount": price.unit_amount.map(Presenter::money),
            })
        })
        .collect();

    tool_json(&json!({ "prices": presented }))
}

async fn check_stripe_setup(_ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
    let gateway = laravel::resolve::<dyn PaymentGateway>()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let endpoints = match gateway.webhook_endpoints().await {
        Ok(endpoints) => endpoints,
        Err(err) => return tool_error(format!("Could not reach Stripe: {err}")),
    };

    let app_url = laravel::config().app.url.clone();
    let problems = StripeWebhookEvents::problems(&endpoints, &app_url);

    let unprocessed = StripeEvent::query()
        .filter(StripeEvent::processed_at.is_null())
        .count()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let failing = StripeEvent::query()
        .filter(StripeEvent::processed_at.is_null() & StripeEvent::last_error.is_not_null())
        .count()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "webhook_ok": problems.is_empty(),
        "problems": problems,
        "required_events": StripeWebhookEvents::REQUIRED,
        "unprocessed_events": unprocessed,
        "failing_events": failing,
    }))
}
