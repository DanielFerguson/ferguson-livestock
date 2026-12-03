use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::config::shop;
use crate::jobs::process_stripe_event::ProcessStripeEvent;
use crate::models::StripeEvent;

#[laravel::query]
pub struct StripeEventFilters {
    #[default]
    pub search: String,
    #[default = "all".to_string()]
    pub processed: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StripeEventRow {
    pub id: String,
    pub event_type: String,
    pub received_at: String,
    pub processed: bool,
    pub outcome: String,
    pub attempts: i32,
    pub last_error: Option<String>,
}

pub async fn index(Query(filters): Query<StripeEventFilters>) -> laravel::Result<Page> {
    let mut query = StripeEvent::query()
        .order_by(StripeEvent::received_at.desc())
        .order_by(StripeEvent::id.desc());

    match filters.processed.as_str() {
        "done" => query = query.filter(StripeEvent::processed_at.is_not_null()),
        "failed" | "pending" => query = query.filter(StripeEvent::processed_at.is_null()),
        _ => {}
    }

    let search = filters.search.trim().to_owned();
    if !search.is_empty() {
        query = query.filter(StripeEvent::event_type.contains(&search) | StripeEvent::id.contains(&search));
    }

    let events = query
        .paginate(25)
        .await?
        .with_query_string()
        .map(|event| StripeEventRow {
            id: event.id.clone(),
            event_type: event.event_type,
            received_at: format_melbourne_with_seconds(event.received_at),
            processed: event.processed_at.is_some(),
            outcome: if event.processed_at.is_some() {
                "Done".to_owned()
            } else {
                format!("Not done ({} tries)", event.attempts)
            },
            attempts: event.attempts,
            last_error: event.last_error,
        });

    Ok(inertia::render(
        "admin/StripeEvents/Index",
        props! {
            events => events,
            filters => serde_json::json!({
                "search": search,
                "processed": filters.processed,
            }),
        },
    ))
}

pub async fn retry(Params(event_id): Params<String>) -> laravel::Result<Redirect> {
    let event = StripeEvent::find(&event_id).await?.or_abort(404)?;

    if event.processed_at.is_none() {
        ProcessStripeEvent {
            event_id: event.id.clone(),
        }
        .dispatch()
        .await?;
        inertia::flash("toast", "Queued to try again")?;
    }

    Ok(Redirect::back())
}

fn format_melbourne_with_seconds(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b, %-I:%M:%S%P"))
        .unwrap_or_else(|_| ts.format("%a %-d %b, %-I:%M:%S%P"))
}
