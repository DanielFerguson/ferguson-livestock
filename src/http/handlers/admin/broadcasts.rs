use std::collections::HashMap;

use laravel::auth::Authenticated;
use laravel::container::Inject;
use laravel::http::{Json, Redirect, Response};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::actions::broadcasts::{
    SaveBroadcast, SaveBroadcastInput, ScheduleBroadcast, SendBroadcastNow, SendBroadcastTest, UnscheduleBroadcast,
};
use crate::config::shop;
use crate::http::handlers::admin::drops::parse_melbourne_datetime;
use crate::models::{BroadcastStatus, Drop, SmsBroadcast, SmsMessage, SmsStatus, Subscriber, User};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::broadcast_preview::BroadcastPreview;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::text::SmsText;
use crate::sms::twilio_errors::TwilioErrors;
use crate::support::australian_mobile;
use crate::support::errors::DomainError;
use crate::support::money;

#[laravel::query]
pub struct BroadcastListFilters {
    #[default]
    pub search: String,
}

#[laravel::query]
pub struct BroadcastShowFilters {
    #[default = "all".to_string()]
    pub recipient_status: String,
}

fn default_everyone() -> String {
    "everyone".to_owned()
}

#[laravel::input]
#[validate(authenticated)]
pub struct SaveBroadcastRequest {
    #[validate(required, max_length(640))]
    pub body: String,
    #[serde(default = "default_everyone")]
    pub audience_scope: String,
    #[serde(default)]
    pub postcodes: Vec<String>,
    #[serde(default)]
    pub subscriber_ids: Vec<i64>,
    pub drop_id: Option<i64>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct PreviewBroadcastRequest {
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub audience_scope: String,
    #[serde(default)]
    pub postcodes: Vec<String>,
    #[serde(default)]
    pub subscriber_ids: Vec<i64>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ScheduleBroadcastRequest {
    #[validate(required)]
    pub scheduled_for: String,
    #[serde(default)]
    pub send_during_quiet_hours: bool,
}

#[laravel::input]
#[validate(authenticated)]
pub struct SendBroadcastNowRequest {
    #[serde(default)]
    pub send_during_quiet_hours: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BroadcastRow {
    pub id: i64,
    pub body: String,
    pub status: BroadcastStatus,
    pub status_label: String,
    pub status_color: String,
    pub audience_label: String,
    pub when_label: Option<String>,
    pub messages_count: u64,
}

pub async fn index(Query(filters): Query<BroadcastListFilters>) -> laravel::Result<Page> {
    let mut query = SmsBroadcast::query()
        .with_count(SmsBroadcast::messages)
        .order_by(SmsBroadcast::created_at.desc())
        .order_by(SmsBroadcast::id.desc());

    let search = filters.search.trim().to_owned();
    if !search.is_empty() {
        query = query.filter(SmsBroadcast::body.contains(&search));
    }

    let broadcasts = query.paginate(25).await?.with_query_string().map(|b| {
        let status = b.status();
        let when_label = b.started_at.or(b.scheduled_for).map(format_melbourne);
        let messages_count = b.messages.count();
        BroadcastRow {
            id: b.id,
            body: b.body.clone(),
            status,
            status_label: status.label().to_owned(),
            status_color: status.color().to_owned(),
            audience_label: b.audience_label(),
            when_label,
            messages_count,
        }
    });

    Ok(inertia::render(
        "admin/Broadcasts/Index",
        props! {
            broadcasts => broadcasts,
            filters => json!({ "search": search }),
        },
    ))
}

pub async fn create() -> laravel::Result<Page> {
    let (postcode_options, subscriber_options, drop_options) = form_options(&[]).await?;
    let initial_preview = build_preview_prop("", "everyone", &[], &[]).await?;

    Ok(inertia::render(
        "admin/Broadcasts/Create",
        props! {
            postcodeOptions => postcode_options,
            subscriberOptions => subscriber_options,
            dropOptions => drop_options,
            initialPreview => initial_preview,
        },
    ))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<SaveBroadcastRequest>,
) -> laravel::Result<Redirect> {
    let (postcodes, subscriber_ids) = resolve_audience(&input.audience_scope, &input.postcodes, &input.subscriber_ids);

    let saved = match SaveBroadcast::run(
        None,
        SaveBroadcastInput {
            body: Some(input.body),
            postcodes: Some(postcodes),
            subscriber_ids: Some(subscriber_ids),
            drop_id: Some(input.drop_id),
        },
        Some(user.id),
    )
    .await
    {
        Ok(b) => b,
        Err(err) => return handle_broadcast_validation_error(err),
    };

    inertia::flash("toast", "Broadcast drafted")?;

    Ok(Redirect::to(format!("/admin/sms-broadcasts/{}", saved.id)))
}

pub async fn show(
    Params(broadcast_id): Params<i64>,
    Query(filters): Query<BroadcastShowFilters>,
) -> laravel::Result<Page> {
    let broadcast = SmsBroadcast::query()
        .filter(SmsBroadcast::id.eq(broadcast_id))
        .with(SmsBroadcast::drop)
        .first()
        .await?
        .or_abort(404)?;

    let status = broadcast.status();
    let preview = BroadcastPreview::of(&broadcast).await?;

    let mut recipients_query = SmsMessage::query()
        .with(SmsMessage::subscriber)
        .filter(SmsMessage::sms_broadcast_id.eq(broadcast.id))
        .order_by(SmsMessage::id);

    if filters.recipient_status != "all"
        && let Ok(parsed) =
            serde_json::from_value::<SmsStatus>(serde_json::Value::String(filters.recipient_status.clone()))
    {
        recipients_query = recipients_query.filter(SmsMessage::status.eq(parsed));
    }

    let recipients = recipients_query.paginate(25).await?.with_query_string().map(|msg| {
        json!({
            "id": msg.id,
            "name": msg.subscriber.as_ref().and_then(|s| s.first_name.clone()),
            "toFormatted": australian_mobile::format(&msg.to),
            "status": msg.status,
            "statusLabel": msg.status.label(),
            "statusColor": msg.status.color(),
            "errorReason": TwilioErrors::explain(msg.error_code),
            "sentAt": msg.sent_at.map(format_time_only),
            "deliveredAt": msg.delivered_at.map(format_time_only),
        })
    });

    let results_summary = if broadcast.started_at.is_some() {
        Some(summarize_results(broadcast.id).await?)
    } else {
        None
    };

    let default_schedule = broadcast
        .scheduled_for
        .or_else(|| broadcast.drop.as_ref().map(|d| d.opens_at))
        .map(format_melbourne_input);

    let in_quiet_hours_now = QuietHours::contains(laravel::now().timestamp());

    Ok(inertia::render(
        "admin/Broadcasts/Show",
        props! {
            broadcast => json!({
                "id": broadcast.id,
                "body": broadcast.body,
                "fullText": preview.text.text,
                "lengthSummary": preview.length(),
                "alphabetWarning": preview.alphabet_warning(),
                "reachSummary": preview.reach(),
                "confirmationSummary": preview.confirmation(),
                "status": status,
                "statusLabel": status.label(),
                "statusColor": status.color(),
                "isEditable": status.is_editable(),
                "isScheduled": status == BroadcastStatus::Scheduled,
                "hasStarted": broadcast.started_at.is_some(),
                "audienceLabel": broadcast.audience_label(),
                "whenLabel": broadcast.started_at.or(broadcast.scheduled_for).map(format_melbourne_with_tz),
                "dropName": broadcast.drop.as_ref().map(|d| d.name.clone()),
                "defaultScheduleFor": default_schedule,
                "resultsSummary": results_summary,
            }),
            recipients => recipients,
            recipientStatus => filters.recipient_status,
            inQuietHoursNow => in_quiet_hours_now,
        },
    ))
}

pub async fn edit(Params(broadcast_id): Params<i64>) -> laravel::Result<Page> {
    let broadcast = SmsBroadcast::find_or_fail(broadcast_id).await?;
    let (postcode_options, subscriber_options, drop_options) = form_options(broadcast.subscriber_ids()).await?;

    let audience_scope = if !broadcast.subscriber_ids().is_empty() {
        "subscribers"
    } else if !broadcast.postcodes().is_empty() {
        "postcodes"
    } else {
        "everyone"
    };

    let initial_preview = build_preview_prop(
        &broadcast.body,
        audience_scope,
        broadcast.postcodes(),
        broadcast.subscriber_ids(),
    )
    .await?;

    Ok(inertia::render(
        "admin/Broadcasts/Edit",
        props! {
            broadcast => json!({
                "id": broadcast.id,
                "body": broadcast.body,
                "audienceScope": audience_scope,
                "postcodes": broadcast.postcodes(),
                "subscriberIds": broadcast.subscriber_ids(),
                "dropId": broadcast.drop_id,
                "isEditable": broadcast.status().is_editable(),
            }),
            postcodeOptions => postcode_options,
            subscriberOptions => subscriber_options,
            dropOptions => drop_options,
            initialPreview => initial_preview,
        },
    ))
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(broadcast_id): Params<i64>,
    Valid(input): Valid<SaveBroadcastRequest>,
) -> laravel::Result<Redirect> {
    let existing = SmsBroadcast::find_or_fail(broadcast_id).await?;
    let (postcodes, subscriber_ids) = resolve_audience(&input.audience_scope, &input.postcodes, &input.subscriber_ids);

    let saved = match SaveBroadcast::run(
        Some(existing),
        SaveBroadcastInput {
            body: Some(input.body),
            postcodes: Some(postcodes),
            subscriber_ids: Some(subscriber_ids),
            drop_id: Some(input.drop_id),
        },
        Some(user.id),
    )
    .await
    {
        Ok(b) => b,
        Err(err) => return handle_broadcast_validation_error(err),
    };

    inertia::flash("toast", "Saved broadcast")?;

    Ok(Redirect::to(format!("/admin/sms-broadcasts/{}", saved.id)))
}

pub async fn destroy(Params(broadcast_id): Params<i64>) -> laravel::Result<Redirect> {
    let broadcast = SmsBroadcast::find_or_fail(broadcast_id).await?;
    if !broadcast.status().is_editable() {
        inertia::flash(
            "toast_error",
            "This broadcast has already started sending and cannot be deleted.",
        )?;
        return Ok(Redirect::to(format!("/admin/sms-broadcasts/{broadcast_id}")));
    }

    SmsBroadcast::query()
        .filter(SmsBroadcast::id.eq(broadcast.id))
        .delete()
        .await?;

    inertia::flash("toast", "Broadcast deleted")?;

    Ok(Redirect::to("/admin/sms-broadcasts"))
}

pub async fn preview(Valid(input): Valid<PreviewBroadcastRequest>) -> laravel::Result<Response> {
    let scope = if input.audience_scope.is_empty() {
        "everyone"
    } else {
        input.audience_scope.as_str()
    };

    let prop = build_preview_prop(&input.body, scope, &input.postcodes, &input.subscriber_ids).await?;
    Ok(Json(prop).into_response())
}

pub async fn send_test(sms: Inject<dyn SmsGateway>, Params(broadcast_id): Params<i64>) -> laravel::Result<Redirect> {
    let broadcast = SmsBroadcast::find_or_fail(broadcast_id).await?;

    match SendBroadcastTest::run(&*sms, &broadcast).await {
        Ok(phone) => {
            inertia::flash("toast", format!("Test sent to {}", australian_mobile::format(&phone)))?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(Redirect::to(format!("/admin/sms-broadcasts/{broadcast_id}")))
}

pub async fn schedule(
    Params(broadcast_id): Params<i64>,
    Valid(input): Valid<ScheduleBroadcastRequest>,
) -> laravel::Result<Redirect> {
    let broadcast = SmsBroadcast::find_or_fail(broadcast_id).await?;
    let Some(at) = parse_melbourne_datetime(&input.scheduled_for) else {
        invalid!(scheduled_for => "Enter a valid date and time.");
    };

    match ScheduleBroadcast::run(broadcast, at, input.send_during_quiet_hours).await {
        Ok(saved) => {
            let formatted = saved.scheduled_for.map(format_melbourne).unwrap_or_default();
            inertia::flash("toast", format!("Scheduled for {formatted}"))?;
        }
        Err(err) => {
            if let Some(DomainError::CannotChangeBroadcast { message, .. }) = err.downcast_ref::<DomainError>() {
                inertia::flash("toast_error", message.clone())?;
            } else {
                return Err(err);
            }
        }
    }

    Ok(Redirect::to(format!("/admin/sms-broadcasts/{broadcast_id}")))
}

pub async fn unschedule(Params(broadcast_id): Params<i64>) -> laravel::Result<Redirect> {
    let broadcast = SmsBroadcast::find_or_fail(broadcast_id).await?;
    match UnscheduleBroadcast::run(broadcast).await {
        Ok(_) => {
            inertia::flash("toast", "Back to a draft")?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(Redirect::to(format!("/admin/sms-broadcasts/{broadcast_id}")))
}

pub async fn send_now(
    Params(broadcast_id): Params<i64>,
    Valid(input): Valid<SendBroadcastNowRequest>,
) -> laravel::Result<Redirect> {
    let mut broadcast = SmsBroadcast::find_or_fail(broadcast_id).await?;

    match SendBroadcastNow::run(&mut broadcast, input.send_during_quiet_hours).await {
        Ok(queued) => {
            let noun = if queued == 1 { "subscriber" } else { "subscribers" };
            inertia::flash("toast", format!("Sending to {queued} {noun}"))?;
        }
        Err(err) => {
            if let Some(DomainError::CannotChangeBroadcast { message, .. }) = err.downcast_ref::<DomainError>() {
                inertia::flash("toast_error", message.clone())?;
            } else {
                return Err(err);
            }
        }
    }

    Ok(Redirect::to(format!("/admin/sms-broadcasts/{broadcast_id}")))
}

fn resolve_audience(scope: &str, postcodes: &[String], subscriber_ids: &[i64]) -> (Vec<String>, Vec<i64>) {
    match scope {
        "postcodes" => (
            postcodes
                .iter()
                .map(|p| p.trim().to_owned())
                .filter(|p| !p.is_empty())
                .collect(),
            Vec::new(),
        ),
        "subscribers" => (Vec::new(), subscriber_ids.to_vec()),
        _ => (Vec::new(), Vec::new()),
    }
}

async fn build_preview_prop(
    body: &str,
    scope: &str,
    postcodes: &[String],
    subscriber_ids: &[i64],
) -> laravel::Result<serde_json::Value> {
    let (resolved_postcodes, resolved_subs) = resolve_audience(scope, postcodes, subscriber_ids);
    let mut query = Subscriber::query().filter(Subscriber::subscribed());
    if !resolved_subs.is_empty() {
        query = query.filter(Subscriber::id.is_in(resolved_subs));
    } else if !resolved_postcodes.is_empty() {
        query = query.filter(Subscriber::postcode.is_in(resolved_postcodes));
    }
    let recipients = query.count().await?;
    let preview = BroadcastPreview::new(SmsText::for_broadcast(body), recipients);

    Ok(json!({
        "fullText": preview.text.text,
        "recipients": preview.recipients,
        "segments": preview.segments,
        "characterCount": preview.character_count,
        "isGsm": preview.is_gsm,
        "estimatedCostCents": preview.estimated_cost_cents,
        "estimatedCostFormatted": money::format(preview.estimated_cost_cents),
        "lengthSummary": preview.length(),
        "reachSummary": preview.reach(),
        "confirmationSummary": preview.confirmation(),
        "alphabetWarning": preview.alphabet_warning(),
        "quietHoursWarning": preview.quiet_hours_warning(),
    }))
}

async fn form_options(
    selected_subscriber_ids: &[i64],
) -> laravel::Result<(Vec<serde_json::Value>, Vec<serde_json::Value>, Vec<serde_json::Value>)> {
    let subscribed = Subscriber::query()
        .filter(Subscriber::subscribed())
        .order_by(Subscriber::first_name)
        .order_by(Subscriber::id)
        .get()
        .await?;

    let mut postcode_counts: HashMap<String, u64> = HashMap::new();
    for sub in &subscribed {
        if let Some(ref pc) = sub.postcode
            && !pc.is_empty()
        {
            *postcode_counts.entry(pc.clone()).or_insert(0) += 1;
        }
    }
    let mut postcode_list: Vec<(String, u64)> = postcode_counts.into_iter().collect();
    postcode_list.sort_by(|a, b| a.0.cmp(&b.0));

    let postcode_options: Vec<serde_json::Value> = postcode_list
        .into_iter()
        .map(|(code, count)| {
            json!({
                "value": code,
                "label": format!("{code} ({count})"),
            })
        })
        .collect();

    let mut subscriber_map: HashMap<i64, Subscriber> = subscribed.into_iter().map(|s| (s.id, s)).collect();
    if !selected_subscriber_ids.is_empty() {
        let extras = Subscriber::query()
            .filter(Subscriber::id.is_in(selected_subscriber_ids))
            .get()
            .await?;
        for sub in extras {
            subscriber_map.entry(sub.id).or_insert(sub);
        }
    }

    let mut subscriber_list: Vec<Subscriber> = subscriber_map.into_values().collect();
    subscriber_list.sort_by(|a, b| {
        a.first_name
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase()
            .cmp(&b.first_name.as_deref().unwrap_or("").to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });

    let subscriber_options: Vec<serde_json::Value> = subscriber_list
        .into_iter()
        .map(|s| {
            let label = format!(
                "{} ({})",
                s.first_name.as_deref().unwrap_or(""),
                australian_mobile::format(&s.phone)
            )
            .trim()
            .to_owned();
            json!({
                "id": s.id,
                "label": label,
                "subscribed": s.is_subscribed(),
            })
        })
        .collect();

    let drop_options: Vec<serde_json::Value> = Drop::query()
        .order_by(Drop::opens_at.desc())
        .limit(20)
        .get()
        .await?
        .into_iter()
        .map(|d| json!({ "id": d.id, "name": d.name }))
        .collect();

    Ok((postcode_options, subscriber_options, drop_options))
}

async fn summarize_results(broadcast_id: i64) -> laravel::Result<String> {
    let messages = SmsMessage::query()
        .filter(SmsMessage::sms_broadcast_id.eq(broadcast_id))
        .get()
        .await?;

    let mut counts: HashMap<SmsStatus, usize> = HashMap::new();
    for msg in messages {
        *counts.entry(msg.status).or_insert(0) += 1;
    }

    let buckets = [
        ("delivered", &[SmsStatus::Delivered][..]),
        ("sent, waiting for a delivery report", &[SmsStatus::Sent][..]),
        ("still to send", &[SmsStatus::Queued, SmsStatus::Sending][..]),
        ("not delivered", &[SmsStatus::Undelivered][..]),
        ("failed", &[SmsStatus::Failed][..]),
        ("skipped because they opted out", &[SmsStatus::Skipped][..]),
    ];

    let parts: Vec<String> = buckets
        .iter()
        .filter_map(|(label, statuses)| {
            let count: usize = statuses.iter().map(|s| counts.get(s).copied().unwrap_or(0)).sum();
            (count > 0).then(|| format!("{count} {label}"))
        })
        .collect();

    if parts.is_empty() {
        Ok("No texts yet".to_owned())
    } else {
        Ok(parts.join(" · "))
    }
}

fn handle_broadcast_validation_error(err: laravel::Error) -> laravel::Result<Redirect> {
    if let Some(DomainError::CannotChangeBroadcast { message, .. }) = err.downcast_ref::<DomainError>() {
        invalid!(body => message.clone());
    }
    Err(err)
}

fn format_melbourne_input(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%Y-%m-%dT%H:%M"))
        .unwrap_or_else(|_| ts.format("%Y-%m-%dT%H:%M"))
}

fn format_melbourne(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b %Y, %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%a %-d %b %Y, %-I:%M%P"))
}

fn format_melbourne_with_tz(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b %Y, %-I:%M%P %Z"))
        .unwrap_or_else(|_| ts.format("%a %-d %b %Y, %-I:%M%P"))
}

fn format_time_only(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%-I:%M%P"))
}
