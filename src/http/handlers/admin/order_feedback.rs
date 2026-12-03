use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::config::shop;
use crate::models::OrderFeedback;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderFeedbackRow {
    pub id: i64,
    pub order_id: i64,
    pub order_reference: String,
    pub customer_name: Option<String>,
    pub rating: i16,
    pub stars: String,
    pub comment: Option<String>,
    pub updated_at: String,
}

pub async fn index() -> laravel::Result<Page> {
    let feedback = OrderFeedback::query()
        .with(OrderFeedback::order)
        .order_by(OrderFeedback::updated_at.desc())
        .order_by(OrderFeedback::id.desc())
        .paginate(25)
        .await?
        .with_query_string()
        .map(|row| OrderFeedbackRow {
            id: row.id,
            order_id: row.order_id,
            order_reference: row.order.reference(),
            customer_name: row.order.customer_name.clone(),
            rating: row.rating,
            stars: row.stars(),
            comment: row.comment,
            updated_at: format_melbourne(row.updated_at),
        });

    Ok(inertia::render(
        "admin/OrderFeedback/Index",
        props! {
            feedback => feedback,
        },
    ))
}

fn format_melbourne(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b, %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%a %-d %b, %-I:%M%P"))
}
