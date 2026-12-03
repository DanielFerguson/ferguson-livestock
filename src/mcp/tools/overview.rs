use rmcp::ErrorData;
use rmcp::RoleServer;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use serde_json::json;

use crate::mcp::support::{Presenter, empty_tool_route, read_only_annotations, tool_json};
use crate::models::{Drop, StripeEvent, Subscriber};
use crate::sms::conversation_list::ConversationList;
use crate::support::meta::MetaAdResults;

pub fn router<S: Send + Sync + 'static>() -> ToolRouter<S> {
    ToolRouter::new().with_route(empty_tool_route(
        "get-overview",
        "Start here. A snapshot of the business right now: the drop customers can order from (or the next one), how many conversations need attention, Stripe events that failed to process, the size of the text list, and what Meta ads have brought in by the shop’s own records: wait-list sign-ups from ads, and for the featured drop how many of those bought, plus the paid orders and revenue (after refunds) from ad customers.",
        read_only_annotations(),
        get_overview,
    ))
}

async fn get_overview(_ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
    let map_err = |e: laravel::Error| ErrorData::internal_error(e.to_string(), None);

    let now = laravel::now().timestamp();
    let featured = Drop::featured().await.map_err(map_err)?;
    let next_unpublished = Drop::query()
        .filter(Drop::published_at.is_null() & Drop::opens_at.gt(now))
        .order_by(Drop::opens_at)
        .first()
        .await
        .map_err(map_err)?;

    let conversations = ConversationList::counts("").await.map_err(map_err)?;
    let needing_attention = ConversationList::attention_count().await.map_err(map_err)?;

    let unprocessed = StripeEvent::query()
        .filter(StripeEvent::processed_at.is_null())
        .count()
        .await
        .map_err(map_err)?;
    let failing = StripeEvent::query()
        .filter(StripeEvent::processed_at.is_null() & StripeEvent::last_error.is_not_null())
        .count()
        .await
        .map_err(map_err)?;

    let subscribed = Subscriber::query()
        .filter(Subscriber::subscribed())
        .count()
        .await
        .map_err(map_err)?;
    let opted_out = Subscriber::query()
        .filter(Subscriber::unsubscribed_at.is_not_null())
        .count()
        .await
        .map_err(map_err)?;

    let sign_ups = MetaAdResults::sign_ups().await.map_err(map_err)?;
    let featured_drop_ads = match featured.as_ref() {
        Some(drop) => {
            let results = MetaAdResults::for_drop(drop).await.map_err(map_err)?;
            Some(json!({
                "sign_ups_before_drop": results.sign_ups_before_drop,
                "of_whom_bought": results.of_whom_bought,
                "orders": results.orders,
                "revenue": Presenter::money(results.revenue as i32),
            }))
        }
        None => None,
    };

    let featured_presented = match featured.as_ref() {
        Some(drop) => Some(Presenter::drop(drop, true).await.map_err(map_err)?),
        None => None,
    };
    let next_presented = match next_unpublished.as_ref() {
        Some(drop) => Some(Presenter::drop(drop, false).await.map_err(map_err)?),
        None => None,
    };

    tool_json(&json!({
        "now": Presenter::time(Some(now)),
        "featured_drop": featured_presented,
        "next_unpublished_drop": next_presented,
        "conversations": {
            "needing_attention": needing_attention,
            "total": conversations.all,
        },
        "stripe_events": {
            "unprocessed": unprocessed,
            "failing": failing,
        },
        "subscribers": {
            "subscribed": subscribed,
            "opted_out": opted_out,
        },
        "meta_ads": {
            "sign_ups": sign_ups.sign_ups,
            "sign_ups_last_30_days": sign_ups.sign_ups_last_30_days,
            "featured_drop": featured_drop_ads,
        },
    }))
}
