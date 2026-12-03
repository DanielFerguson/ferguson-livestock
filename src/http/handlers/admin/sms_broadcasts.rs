use std::collections::HashMap;

use laravel::auth::Authenticated;
use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::actions::broadcasts::{self, SaveBroadcastInput};
use crate::models::{BroadcastStatus, Drop, SmsBroadcast, SmsMessage, SmsStatus, Subscriber, User};
use crate::sms::broadcast_preview::BroadcastPreview;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::text::SmsText;
use crate::sms::twilio_errors::TwilioErrors;
use crate::support::australian_mobile;
use crate::support::errors::DomainError;
use crate::support::{melbourne, money};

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
        let when_label = b.started_at.or(b.scheduled_for).map(melbourne::datetime_with_year);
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

    let saved = match broadcasts::save(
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

    Ok(redirect!(show, &saved))
}

pub async fn show(
    mut sms_broadcast: SmsBroadcast,
    Query(filters): Query<BroadcastShowFilters>,
) -> laravel::Result<Page> {
    sms_broadcast.load(SmsBroadcast::drop).await?;

    let status = sms_broadcast.status();
    let preview = BroadcastPreview::of(&sms_broadcast).await?;

    let mut recipients_query = SmsMessage::query()
        .with(SmsMessage::subscriber)
        .filter(SmsMessage::sms_broadcast_id.eq(sms_broadcast.id))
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
            "sentAt": msg.sent_at.map(melbourne::time),
            "deliveredAt": msg.delivered_at.map(melbourne::time),
        })
    });

    let results_summary = if sms_broadcast.started_at.is_some() {
        Some(summarize_results(sms_broadcast.id).await?)
    } else {
        None
    };

    let default_schedule = sms_broadcast
        .scheduled_for
        .or_else(|| sms_broadcast.drop.as_ref().map(|d| d.opens_at))
        .map(melbourne::input);

    let in_quiet_hours_now = QuietHours::contains(laravel::now().timestamp());

    Ok(inertia::render(
        "admin/Broadcasts/Show",
        props! {
            broadcast => json!({
                "id": sms_broadcast.id,
                "body": sms_broadcast.body,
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
                "hasStarted": sms_broadcast.started_at.is_some(),
                "audienceLabel": sms_broadcast.audience_label(),
                "whenLabel": sms_broadcast.started_at.or(sms_broadcast.scheduled_for).map(melbourne::datetime_with_tz),
                "dropName": sms_broadcast.drop.as_ref().map(|d| d.name.clone()),
                "defaultScheduleFor": default_schedule,
                "resultsSummary": results_summary,
            }),
            recipients => recipients,
            recipientStatus => filters.recipient_status,
            inQuietHoursNow => in_quiet_hours_now,
        },
    ))
}

pub async fn edit(sms_broadcast: SmsBroadcast) -> laravel::Result<Page> {
    let (postcode_options, subscriber_options, drop_options) = form_options(sms_broadcast.subscriber_ids()).await?;

    let audience_scope = if !sms_broadcast.subscriber_ids().is_empty() {
        "subscribers"
    } else if !sms_broadcast.postcodes().is_empty() {
        "postcodes"
    } else {
        "everyone"
    };

    let initial_preview = build_preview_prop(
        &sms_broadcast.body,
        audience_scope,
        sms_broadcast.postcodes(),
        sms_broadcast.subscriber_ids(),
    )
    .await?;

    Ok(inertia::render(
        "admin/Broadcasts/Edit",
        props! {
            broadcast => json!({
                "id": sms_broadcast.id,
                "body": sms_broadcast.body,
                "audienceScope": audience_scope,
                "postcodes": sms_broadcast.postcodes(),
                "subscriberIds": sms_broadcast.subscriber_ids(),
                "dropId": sms_broadcast.drop_id,
                "isEditable": sms_broadcast.status().is_editable(),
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
    sms_broadcast: SmsBroadcast,
    Valid(input): Valid<SaveBroadcastRequest>,
) -> laravel::Result<Redirect> {
    let (postcodes, subscriber_ids) = resolve_audience(&input.audience_scope, &input.postcodes, &input.subscriber_ids);

    let saved = match broadcasts::save(
        Some(sms_broadcast),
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

    Ok(redirect!(show, &saved))
}

pub async fn destroy(sms_broadcast: SmsBroadcast) -> laravel::Result<Redirect> {
    if !sms_broadcast.status().is_editable() {
        inertia::flash(
            "toast_error",
            "This broadcast has already started sending and cannot be deleted.",
        )?;
        return Ok(redirect!(show, &sms_broadcast));
    }

    sms_broadcast.delete().await?;

    inertia::flash("toast", "Broadcast deleted")?;

    Ok(redirect!(index))
}

pub(crate) async fn build_preview_prop(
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
