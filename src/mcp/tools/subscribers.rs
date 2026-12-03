use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{CallToolResult, ToolAnnotations};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::mcp::support::{
    McpAudit, Presenter, empty_tool_route, read_only_annotations, token_from_context, tool_error, tool_json, tool_route,
};
use crate::models::Subscriber;
use crate::sms::subscriber_stats::SubscriberStats;
use crate::support::australian_mobile;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubscriberStatusFilter {
    Subscribed,
    OptedOut,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListSubscribersInput {
    /// Part of a first name, or a phone number as people write it.
    pub search: Option<String>,
    /// Four-digit postcode.
    pub postcode: Option<String>,
    /// Only subscribed people, or only those who opted out.
    pub status: Option<SubscriberStatusFilter>,
    /// How many to return, 1 to 100. Defaults to 25.
    pub limit: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct OptOutSubscriberInput {
    /// From list-subscribers.
    pub subscriber_id: i64,
}

pub fn router<S: Send + Sync + 'static>() -> ToolRouter<S> {
    ToolRouter::new()
        .with_route(empty_tool_route(
            "get-subscriber-stats",
            "How the text list is doing: totals, opt-outs, the biggest postcodes, sign-ups per week for the last 12 weeks, and where consent was collected.",
            read_only_annotations(),
            get_subscriber_stats,
        ))
        .with_route(tool_route(
            "list-subscribers",
            "Search the text list. Filter by name or phone, postcode, or status (subscribed, opted_out).",
            read_only_annotations(),
            list_subscribers,
        ))
        .with_route(tool_route(
            "opt-out-subscriber",
            "Stop texting a subscriber: they are left out of every broadcast and cannot be replied to. Use only when they ask to stop. This cannot be reversed here; only they can opt back in, by texting START from their own phone.",
            ToolAnnotations::new().read_only(false).destructive(true),
            opt_out_subscriber,
        ))
}

async fn get_subscriber_stats(_ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
    let summary = SubscriberStats::summary()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    tool_json(&summary)
}

async fn list_subscribers(
    _ctx: RequestContext<RoleServer>,
    input: ListSubscribersInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let search = input
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    if search.chars().count() > 100 {
        return tool_error("search may not be greater than 100 characters.");
    }

    let postcode = input.postcode.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if let Some(pc) = postcode
        && pc.chars().count() != 4
    {
        return tool_error("postcode must be 4 characters.");
    }

    let limit = input.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return tool_error("limit must be between 1 and 100.");
    }

    let mut query = Subscriber::query();

    if !search.is_empty() {
        let digits = australian_mobile::search_digits(search);
        let cond = match digits {
            Some(d) => Subscriber::first_name.contains(search) | Subscriber::phone.contains(&d),
            None => Subscriber::first_name.contains(search),
        };
        query = query.filter(cond);
    }

    if let Some(pc) = postcode {
        query = query.filter(Subscriber::postcode.eq(pc));
    }

    match input.status {
        Some(SubscriberStatusFilter::Subscribed) => {
            query = query.filter(Subscriber::subscribed());
        }
        Some(SubscriberStatusFilter::OptedOut) => {
            query = query.filter(Subscriber::unsubscribed_at.is_not_null());
        }
        None => {}
    }

    let total_matching = query
        .clone()
        .count()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let rows = query
        .order_by(Subscriber::id.desc())
        .limit(limit)
        .get()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let subscribers: Vec<Value> = rows.iter().map(Presenter::subscriber).collect();

    tool_json(&json!({
        "total_matching": total_matching,
        "subscribers": subscribers,
    }))
}

async fn opt_out_subscriber(
    ctx: RequestContext<RoleServer>,
    input: OptOutSubscriberInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut subscriber) = Subscriber::find(input.subscriber_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no subscriber with id {}. Use list-subscribers to find them.",
            input.subscriber_id
        ));
    };

    subscriber
        .opt_out()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    subscriber
        .refresh()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let token = token_from_context(&ctx);
    McpAudit::record("opt-out-subscriber", &raw, "done", token.as_ref());

    tool_json(&json!({
        "opted_out": true,
        "subscriber": Presenter::subscriber(&subscriber),
    }))
}
