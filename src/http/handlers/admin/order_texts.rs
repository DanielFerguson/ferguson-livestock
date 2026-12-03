use laravel::http::{Json, Redirect, Response};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::conversations::OrderConfirmationTexts;
use crate::config::shop;
use crate::models::{Drop, SmsMessage, SmsStatus};
use crate::sms::quiet_hours::QuietHours;
use crate::sms::twilio_errors::TwilioErrors;
use crate::support::australian_mobile;

#[laravel::query]
pub struct OrderTextFilters {
    #[default = "all".to_string()]
    pub status: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct SendDropTextsInput {
    #[validate(required)]
    pub drop_id: i64,
    #[serde(default)]
    pub quiet_hours_confirmed: bool,
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkSendOrderTextsInput {
    #[validate(required)]
    pub message_ids: Vec<i64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderTextRow {
    pub id: i64,
    pub created_at: String,
    pub sent_at: Option<String>,
    pub orders: Vec<OrderLinkItem>,
    pub customer_name: Option<String>,
    pub to_formatted: String,
    pub status: SmsStatus,
    pub status_label: String,
    pub status_color: String,
    pub status_description: Option<String>,
    pub body: String,
    pub can_send_now: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderLinkItem {
    pub id: i64,
    pub reference: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropOption {
    pub id: i64,
    pub name: String,
}

pub async fn index(Query(filters): Query<OrderTextFilters>) -> laravel::Result<Page> {
    let mut query = SmsMessage::query()
        .with(SmsMessage::orders)
        .filter(SmsMessage::is_order_confirmation.eq(true))
        .order_by(SmsMessage::id.desc());

    if filters.status != "all"
        && let Ok(parsed) = serde_json::from_value::<SmsStatus>(serde_json::Value::String(filters.status.clone()))
    {
        query = query.filter(SmsMessage::status.eq(parsed));
    }

    let in_quiet_hours = QuietHours::contains(laravel::now().timestamp());

    let texts = query.paginate(25).await?.with_query_string().map(|msg| {
        let status_description = if msg.status == SmsStatus::Queued {
            Some(if in_quiet_hours {
                "Sends at 8am".to_owned()
            } else {
                "Sending now".to_owned()
            })
        } else {
            TwilioErrors::explain(msg.error_code)
        };

        let orders = msg
            .orders
            .iter()
            .map(|o| OrderLinkItem {
                id: o.id,
                reference: o.reference(),
            })
            .collect();
        let customer_name = msg.orders.first().and_then(|o| o.customer_name.clone());

        OrderTextRow {
            id: msg.id,
            created_at: format_melbourne(msg.created_at),
            sent_at: msg.sent_at.map(format_melbourne),
            orders,
            customer_name,
            to_formatted: australian_mobile::readable(&msg.to),
            status: msg.status,
            status_label: msg.status.label().to_owned(),
            status_color: msg.status.color().to_owned(),
            status_description,
            body: msg.body,
            can_send_now: msg.status == SmsStatus::Queued,
        }
    });

    let drops: Vec<DropOption> = Drop::query()
        .order_by(Drop::opens_at.desc())
        .limit(12)
        .get()
        .await?
        .into_iter()
        .map(|d| DropOption { id: d.id, name: d.name })
        .collect();

    let default_drop_id = Drop::featured()
        .await?
        .map(|d| d.id)
        .or_else(|| drops.first().map(|d| d.id));

    let status_options: Vec<serde_json::Value> = SmsStatus::ALL
        .iter()
        .filter(|s| **s != SmsStatus::Received)
        .map(|s| {
            serde_json::json!({
                "value": s,
                "label": s.label(),
            })
        })
        .collect();

    Ok(inertia::render(
        "admin/OrderTexts/Index",
        props! {
            orderTexts => texts,
            drops => drops,
            defaultDropId => default_drop_id,
            inQuietHours => in_quiet_hours,
            statusOptions => status_options,
            filters => serde_json::json!({
                "status": filters.status,
            }),
        },
    ))
}

pub async fn preview_drop(Params(drop_id): Params<i64>) -> laravel::Result<Response> {
    let drop = Drop::find_or_fail(drop_id).await?;
    let preview = OrderConfirmationTexts::preview(&drop).await?;
    Ok(Json(preview).into_response())
}

pub async fn send_drop(Valid(input): Valid<SendDropTextsInput>) -> laravel::Result<Redirect> {
    if QuietHours::contains(laravel::now().timestamp()) && !input.quiet_hours_confirmed {
        invalid!(quiet_hours_confirmed => "Tick the box to confirm sending during quiet hours (8pm to 8am Melbourne).");
    }

    let drop = Drop::find_or_fail(input.drop_id).await?;
    let sent = OrderConfirmationTexts::send_now(&drop).await?;

    let message = if sent == 0 {
        "Nobody is waiting for a text".to_owned()
    } else if sent == 1 {
        "Texting 1 person".to_owned()
    } else {
        format!("Texting {sent} people")
    };
    inertia::flash("toast", message)?;

    Ok(Redirect::to("/admin/order-texts"))
}

pub async fn send_one(Params(message_id): Params<i64>) -> laravel::Result<Redirect> {
    let message = SmsMessage::find_or_fail(message_id).await?;
    OrderConfirmationTexts::send_waiting_now(&message).await?;
    inertia::flash("toast", "Sending now")?;

    Ok(Redirect::back())
}

pub async fn send_bulk(Valid(input): Valid<BulkSendOrderTextsInput>) -> laravel::Result<Redirect> {
    let messages = SmsMessage::query()
        .filter(SmsMessage::id.is_in(&input.message_ids))
        .get()
        .await?;

    let mut sent = 0usize;
    for msg in &messages {
        if OrderConfirmationTexts::send_waiting_now(msg).await? {
            sent += 1;
        }
    }

    let noun = if sent == 1 { "text" } else { "texts" };
    inertia::flash("toast", format!("{sent} {noun} sending now"))?;

    Ok(Redirect::to("/admin/order-texts"))
}

fn format_melbourne(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b, %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%a %-d %b, %-I:%M%P"))
}
