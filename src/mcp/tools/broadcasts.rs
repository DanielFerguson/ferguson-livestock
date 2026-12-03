use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{CallToolResult, ToolAnnotations};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::broadcasts::{
    SaveBroadcast, SaveBroadcastInput, ScheduleBroadcast, SendBroadcastNow, SendBroadcastTest, UnscheduleBroadcast,
};
use crate::mcp::support::{
    BroadcastFingerprint, ConfirmationTokens, Presenter, destructive_annotations, non_destructive_annotations,
    parse_melbourne_datetime, read_only_annotations, run_audited_change, token_from_context, tool_error, tool_json,
    tool_route,
};
use crate::models::{BroadcastAudience, BroadcastStatus, SmsBroadcast, SmsMessage, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::broadcast_preview::BroadcastPreview;
use crate::sms::drop_announcement::DropAnnouncement;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::twilio_errors::TwilioErrors;
use crate::support::australian_mobile;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListBroadcastsInput {
    /// How many to return, 1 to 50. Defaults to 15.
    pub limit: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct BroadcastIdInput {
    /// The broadcast id.
    pub broadcast_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CountAudienceInput {
    /// Send only to subscribers in these four-digit postcodes. Leave out (with no subscriber_ids) for everyone subscribed.
    pub postcodes: Option<Vec<String>>,
    /// Send only to these subscribers (for testing). Overrides postcodes.
    pub subscriber_ids: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DraftBroadcastInput {
    /// The message, up to 640 characters once tidied. Plain punctuation (straight quotes) keeps texts to 160 characters each.
    pub body: String,
    /// Send only to subscribers in these four-digit postcodes. Leave out (with no subscriber_ids) for everyone subscribed.
    pub postcodes: Option<Vec<String>>,
    /// Send only to these subscribers (for testing). Overrides postcodes.
    pub subscriber_ids: Option<Vec<i64>>,
    /// Link the broadcast to a drop.
    pub drop_id: Option<i64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DraftDropAnnouncementInput {
    /// The drop to announce.
    pub drop_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateBroadcastInput {
    /// The broadcast id.
    pub broadcast_id: i64,
    /// New message.
    pub body: Option<String>,
    /// Send only to subscribers in these four-digit postcodes. Leave out (with no subscriber_ids) for everyone subscribed.
    pub postcodes: Option<Vec<String>>,
    /// Send only to these subscribers (for testing). Overrides postcodes.
    pub subscriber_ids: Option<Vec<i64>>,
    /// Link the broadcast to a drop.
    pub drop_id: Option<i64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PreviewBroadcastInput {
    /// The broadcast id.
    pub broadcast_id: i64,
    /// To preview scheduling instead of sending now: when to send, ISO-8601 (no offset = Melbourne).
    pub send_at: Option<String>,
    /// Only if the owner has explicitly agreed to texting between 8pm and 8am Melbourne.
    pub acknowledge_quiet_hours: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ScheduleBroadcastInput {
    /// The broadcast id.
    pub broadcast_id: i64,
    /// When to send, ISO-8601 (no offset = Melbourne). Must match the preview.
    pub send_at: String,
    /// The schedule.confirmation_token from preview-broadcast.
    pub confirmation_token: String,
    /// Must match what you passed to preview-broadcast.
    pub acknowledge_quiet_hours: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendBroadcastNowInput {
    /// The broadcast id.
    pub broadcast_id: i64,
    /// The send_now.confirmation_token from preview-broadcast.
    pub confirmation_token: String,
    /// Must match what you passed to preview-broadcast.
    pub acknowledge_quiet_hours: Option<bool>,
}

pub fn router<S: Send + Sync + 'static>() -> ToolRouter<S> {
    ToolRouter::new()
        .with_route(tool_route(
            "list-broadcasts",
            "List text broadcasts, newest first, with status (draft, scheduled, sending, sent), audience and delivery counts.",
            read_only_annotations(),
            list_broadcasts,
        ))
        .with_route(tool_route(
            "get-broadcast",
            "One broadcast: the message as it will be sent, audience, status, delivery counts and the failures with plain-English reasons.",
            read_only_annotations(),
            get_broadcast,
        ))
        .with_route(tool_route(
            "count-audience",
            "How many people a text would reach: everyone subscribed, chosen postcodes, or chosen subscribers. Use it to size an audience before drafting.",
            read_only_annotations(),
            count_audience,
        ))
        .with_route(tool_route(
            "draft-broadcast",
            "Save a new draft text broadcast. Write only the message: the \"Ferguson Livestock:\" prefix and the \"Reply STOP to opt out\" line are added automatically. It is only a draft and sends nothing; use preview-broadcast then send-broadcast-now or schedule-broadcast.",
            non_destructive_annotations(false),
            draft_broadcast,
        ))
        .with_route(tool_route(
            "draft-drop-announcement",
            "Draft the standard \"our next drop opens...\" text for a drop, linked to it, ready to check, test and schedule. Sends nothing.",
            non_destructive_annotations(false),
            draft_drop_announcement,
        ))
        .with_route(tool_route(
            "update-broadcast",
            "Change a draft or scheduled broadcast's message, audience or linked drop. Only fields you pass change. Editing voids any earlier preview, so preview again before sending. Does not change when it is scheduled.",
            non_destructive_annotations(true),
            update_broadcast,
        ))
        .with_route(tool_route(
            "send-broadcast-test",
            "Text the broadcast, exactly as subscribers would get it, to the owner's own mobile (SHOP_ADMIN_PHONE). Nobody else is texted. Costs one text.",
            ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .open_world(true),
            send_broadcast_test,
        ))
        .with_route(tool_route(
            "preview-broadcast",
            "Step 1 of sending. Shows exactly what subscribers would receive, who it reaches, how many texts and the cost, and any problems (nobody to send to, quiet hours, odd characters). Returns a confirmation_token for send-broadcast-now, and for schedule-broadcast when you pass send_at. Show the owner the preview and wait for their yes before using the token. Editing the broadcast afterwards voids the token.",
            non_destructive_annotations(true),
            preview_broadcast,
        ))
        .with_route(tool_route(
            "schedule-broadcast",
            "Step 2: schedule a broadcast to text its audience at send_at. This commits to texting real people, so it needs the schedule confirmation_token from preview-broadcast (called with the same send_at), valid for 15 minutes and for the broadcast exactly as previewed.",
            destructive_annotations(false, false),
            schedule_broadcast,
        ))
        .with_route(tool_route(
            "send-broadcast-now",
            "Step 2: text the broadcast's whole audience right now. This cannot be undone. Needs the send_now confirmation_token from preview-broadcast, valid for 15 minutes and for the broadcast exactly as previewed. Refused during quiet hours (8pm to 8am Melbourne) unless the owner agreed.",
            destructive_annotations(false, true),
            send_broadcast_now,
        ))
        .with_route(tool_route(
            "unschedule-broadcast",
            "Cancel a scheduled send. The broadcast goes back to a draft and nothing is sent. Not possible once it has started sending.",
            non_destructive_annotations(true),
            unschedule_broadcast,
        ))
        .with_route(tool_route(
            "delete-broadcast",
            "Delete a draft broadcast that was never scheduled or sent. Cannot be undone. Unschedule a scheduled one first.",
            destructive_annotations(false, false),
            delete_broadcast,
        ))
}

fn validate_postcodes(postcodes: Option<Vec<String>>) -> Result<Option<Vec<String>>, String> {
    let Some(list) = postcodes else {
        return Ok(None);
    };
    if list.len() > 50 {
        return Err("postcodes may not have more than 50 items.".to_owned());
    }
    let mut normalized = Vec::with_capacity(list.len());
    for pc in list {
        let trimmed = pc.trim().to_owned();
        if trimmed.chars().count() != 4 {
            return Err("Each postcode must be 4 characters.".to_owned());
        }
        normalized.push(trimmed);
    }
    Ok(Some(normalized))
}

async fn list_broadcasts(
    _ctx: RequestContext<RoleServer>,
    input: ListBroadcastsInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let limit = input.limit.unwrap_or(15);
    if !(1..=50).contains(&limit) {
        return tool_error("limit must be between 1 and 50.");
    }

    let broadcasts = SmsBroadcast::query()
        .order_by(SmsBroadcast::id.desc())
        .limit(limit)
        .get()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let mut presented = Vec::with_capacity(broadcasts.len());
    for b in &broadcasts {
        presented.push(
            Presenter::broadcast(b)
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        );
    }

    tool_json(&json!({ "broadcasts": presented }))
}

async fn get_broadcast(
    _ctx: RequestContext<RoleServer>,
    input: BroadcastIdInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let failures = SmsMessage::query()
        .with(SmsMessage::subscriber)
        .filter(
            SmsMessage::sms_broadcast_id.eq(broadcast.id)
                & SmsMessage::status.is_in([SmsStatus::Failed, SmsStatus::Undelivered]),
        )
        .limit(50)
        .get()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let failure_items: Vec<Value> = failures
        .into_iter()
        .map(|msg| {
            json!({
                "phone": msg.contact_phone,
                "name": msg.subscriber.as_ref().and_then(|s| s.first_name.as_ref()),
                "status": msg.status,
                "reason": TwilioErrors::explain(msg.error_code),
            })
        })
        .collect();

    let mut presented = Presenter::broadcast(&broadcast)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if let Some(obj) = presented.as_object_mut() {
        obj.insert("message_as_sent".to_owned(), json!(broadcast.text().text));
        obj.insert("failures".to_owned(), Value::Array(failure_items));
    }

    tool_json(&presented)
}

async fn count_audience(
    _ctx: RequestContext<RoleServer>,
    input: CountAudienceInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let postcodes = match validate_postcodes(input.postcodes) {
        Ok(p) => p.unwrap_or_default(),
        Err(msg) => return tool_error(msg),
    };
    let subscribers = input.subscriber_ids.unwrap_or_default();
    if subscribers.len() > 200 {
        return tool_error("subscriber_ids may not have more than 200 items.");
    }

    let audience = if !subscribers.is_empty() {
        BroadcastAudience {
            postcodes: Vec::new(),
            subscribers,
        }
    } else {
        BroadcastAudience {
            postcodes,
            subscribers: Vec::new(),
        }
    };

    let mut query = Subscriber::query().filter(Subscriber::subscribed());
    let audience_label = if !audience.subscribers.is_empty() {
        query = query.filter(Subscriber::id.is_in(audience.subscribers.clone()));
        let count = audience.subscribers.len();
        let noun = if count == 1 { "subscriber" } else { "subscribers" };
        format!("{count} chosen {noun}")
    } else if !audience.postcodes.is_empty() {
        query = query.filter(Subscriber::postcode.is_in(audience.postcodes.clone()));
        format!("Postcodes {}", audience.postcodes.join(", "))
    } else {
        "Everyone subscribed".to_owned()
    };

    let recipients = query
        .count()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "audience": audience_label,
        "recipients": recipients,
    }))
}

async fn draft_broadcast(
    ctx: RequestContext<RoleServer>,
    input: DraftBroadcastInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    if input.body.trim().is_empty() || input.body.chars().count() > 2000 {
        return tool_error("body is required (max 2000 chars).");
    }
    let postcodes = match validate_postcodes(input.postcodes) {
        Ok(p) => p,
        Err(msg) => return tool_error(msg),
    };
    if input.subscriber_ids.as_ref().is_some_and(|ids| ids.len() > 200) {
        return tool_error("subscriber_ids may not have more than 200 items.");
    }

    let (postcodes, subscriber_ids) = match input.subscriber_ids {
        Some(ids) if !ids.is_empty() => (Some(Vec::new()), Some(ids)),
        Some(ids) => (postcodes, Some(ids)),
        None => (postcodes, None),
    };

    let changes = SaveBroadcastInput {
        body: Some(input.body),
        postcodes,
        subscriber_ids,
        drop_id: input.drop_id.map(Some),
    };

    let actor = token_from_context(&ctx);
    let created_by = actor.as_ref().map(|t| t.user_id);

    run_audited_change("draft-broadcast", &raw, actor.as_ref(), || async {
        let broadcast = SaveBroadcast::run(None, changes, created_by).await?;
        Ok(json!({
            "drafted": true,
            "broadcast": Presenter::broadcast(&broadcast).await?,
        }))
    })
    .await
}

async fn draft_drop_announcement(
    ctx: RequestContext<RoleServer>,
    input: DraftDropAnnouncementInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(drop) = crate::models::Drop::find(input.drop_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let actor = token_from_context(&ctx);
    let created_by = actor.as_ref().map(|t| t.user_id);

    run_audited_change("draft-drop-announcement", &raw, actor.as_ref(), || async {
        let body = DropAnnouncement::body_for(&drop);
        let broadcast = SaveBroadcast::run(
            None,
            SaveBroadcastInput {
                body: Some(body),
                drop_id: Some(Some(drop.id)),
                ..Default::default()
            },
            created_by,
        )
        .await?;

        Ok(json!({
            "drafted": true,
            "broadcast": Presenter::broadcast(&broadcast).await?,
        }))
    })
    .await
}

async fn update_broadcast(
    ctx: RequestContext<RoleServer>,
    input: UpdateBroadcastInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let body = match input.body.as_deref() {
        Some(raw_body) => {
            let trimmed = raw_body.trim();
            if trimmed.is_empty() {
                return tool_error("body cannot be empty.");
            }
            if trimmed.chars().count() > 2000 {
                return tool_error("body may not be greater than 2000 characters.");
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };
    let postcodes = match validate_postcodes(input.postcodes) {
        Ok(p) => p,
        Err(msg) => return tool_error(msg),
    };
    if input.subscriber_ids.as_ref().is_some_and(|ids| ids.len() > 200) {
        return tool_error("subscriber_ids may not have more than 200 items.");
    }

    if body.is_none() && postcodes.is_none() && input.subscriber_ids.is_none() && input.drop_id.is_none() {
        return tool_error("Nothing to change. Pass body, postcodes, subscriber_ids or drop_id.");
    }

    let (postcodes, subscriber_ids) = match input.subscriber_ids {
        Some(ids) if !ids.is_empty() => (Some(Vec::new()), Some(ids)),
        Some(ids) => (postcodes.or_else(|| Some(Vec::new())), Some(ids)),
        None => match postcodes {
            Some(pc) => (Some(pc), Some(Vec::new())),
            None => (None, None),
        },
    };

    let changes = SaveBroadcastInput {
        body,
        postcodes,
        subscriber_ids,
        drop_id: input.drop_id.map(Some),
    };

    let actor = token_from_context(&ctx);

    run_audited_change("update-broadcast", &raw, actor.as_ref(), || async {
        let updated = SaveBroadcast::run(Some(broadcast), changes, None).await?;
        Ok(json!({
            "updated": true,
            "broadcast": Presenter::broadcast(&updated).await?,
        }))
    })
    .await
}

async fn send_broadcast_test(
    ctx: RequestContext<RoleServer>,
    input: BroadcastIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let sms = laravel::resolve::<dyn SmsGateway>()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let actor = token_from_context(&ctx);

    run_audited_change("send-broadcast-test", &raw, actor.as_ref(), || async {
        let phone = SendBroadcastTest::run(&*sms, &broadcast).await?;
        Ok(json!({
            "sent_to": australian_mobile::format(&phone),
        }))
    })
    .await
}

async fn preview_broadcast(
    ctx: RequestContext<RoleServer>,
    input: PreviewBroadcastInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let send_at = match input.send_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => match parse_melbourne_datetime(raw, "send_at") {
            Ok(ts) => Some(ts),
            Err(msg) => return tool_error(msg),
        },
        None => None,
    };

    let ack = input.acknowledge_quiet_hours.unwrap_or(false);
    let preview = BroadcastPreview::of(&broadcast)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let send_now_fp = BroadcastFingerprint::build(&broadcast, preview.recipients, None, ack).await;
    let schedule_fp = BroadcastFingerprint::build(&broadcast, preview.recipients, send_at, ack).await;

    let send_now_blocker = SendBroadcastNow::blocker(&broadcast, ack)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
        .map(|(_, msg)| msg);

    let mut schedule_blocker = send_at.and_then(|at| ScheduleBroadcast::blocker(&broadcast, at, ack));
    if send_at.is_some() && preview.recipients == 0 && schedule_blocker.is_none() {
        schedule_blocker = Some("No one subscribed matches this audience, so there is nobody to send to.".to_owned());
    }

    let actor = token_from_context(&ctx);

    let send_now_token = if send_now_blocker.is_none() {
        Some(
            ConfirmationTokens::issue(
                "send-broadcast-now",
                &format!("broadcast:{}", broadcast.id),
                &send_now_fp,
                actor.as_ref(),
            )
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        )
    } else {
        None
    };

    let schedule_json = match send_at {
        Some(at) => {
            let sched_token = if schedule_blocker.is_none() {
                Some(
                    ConfirmationTokens::issue(
                        "schedule-broadcast",
                        &format!("broadcast:{}", broadcast.id),
                        &schedule_fp,
                        actor.as_ref(),
                    )
                    .await
                    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
                )
            } else {
                None
            };

            Some(json!({
                "send_at": Presenter::time(Some(at)),
                "in_quiet_hours": QuietHours::contains(at),
                "allowed": schedule_blocker.is_none(),
                "blocker": schedule_blocker,
                "confirmation_token": sched_token,
            }))
        }
        None => None,
    };

    let presented_broadcast = Presenter::broadcast(&broadcast)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "broadcast": presented_broadcast,
        "message_as_sent": preview.text.text,
        "length": preview.length(),
        "recipients": preview.recipients,
        "estimated_cost": Presenter::money(preview.estimated_cost()),
        "summary": preview.confirmation(),
        "warnings": preview.warnings(),
        "send_now": {
            "allowed": send_now_blocker.is_none(),
            "blocker": send_now_blocker,
            "confirmation_token": send_now_token,
        },
        "schedule": schedule_json,
        "next": "Show the owner the message, who it reaches and the cost, and only call send-broadcast-now or schedule-broadcast with the confirmation_token after they say yes.",
    }))
}

async fn schedule_broadcast(
    ctx: RequestContext<RoleServer>,
    input: ScheduleBroadcastInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let send_at = match parse_melbourne_datetime(&input.send_at, "send_at") {
        Ok(ts) => ts,
        Err(msg) => return tool_error(msg),
    };

    let ack = input.acknowledge_quiet_hours.unwrap_or(false);
    let recipients = broadcast
        .recipients()
        .count()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let fp = BroadcastFingerprint::build(&broadcast, recipients, Some(send_at), ack).await;
    let actor = token_from_context(&ctx);

    let confirmed = ConfirmationTokens::consume(
        input.confirmation_token.trim(),
        "schedule-broadcast",
        &format!("broadcast:{}", broadcast.id),
        &fp,
        actor.as_ref(),
    )
    .await
    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if !confirmed {
        return tool_error(
            "That confirmation_token is not valid for this broadcast as it is now (used, expired, or the message, audience, audience size or send time changed). Call preview-broadcast again with send_at and show the owner the result.",
        );
    }

    run_audited_change("schedule-broadcast", &raw, actor.as_ref(), || async {
        let scheduled = ScheduleBroadcast::run(broadcast, send_at, ack).await?;
        Ok(json!({
            "scheduled": true,
            "broadcast": Presenter::broadcast(&scheduled).await?,
        }))
    })
    .await
}

async fn send_broadcast_now(
    ctx: RequestContext<RoleServer>,
    input: SendBroadcastNowInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let ack = input.acknowledge_quiet_hours.unwrap_or(false);
    let recipients = broadcast
        .recipients()
        .count()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let fp = BroadcastFingerprint::build(&broadcast, recipients, None, ack).await;
    let actor = token_from_context(&ctx);

    let confirmed = ConfirmationTokens::consume(
        input.confirmation_token.trim(),
        "send-broadcast-now",
        &format!("broadcast:{}", broadcast.id),
        &fp,
        actor.as_ref(),
    )
    .await
    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if !confirmed {
        return tool_error(
            "That confirmation_token is not valid for this broadcast as it is now (used, expired, or the message, audience or audience size changed). Call preview-broadcast again and show the owner the result.",
        );
    }

    run_audited_change("send-broadcast-now", &raw, actor.as_ref(), || async {
        let queued = SendBroadcastNow::run(&mut broadcast, ack).await?;
        Ok(json!({
            "sending": true,
            "queued": queued,
            "broadcast": Presenter::broadcast(&broadcast).await?,
        }))
    })
    .await
}

async fn unschedule_broadcast(
    ctx: RequestContext<RoleServer>,
    input: BroadcastIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let actor = token_from_context(&ctx);

    run_audited_change("unschedule-broadcast", &raw, actor.as_ref(), || async {
        let unscheduled = UnscheduleBroadcast::run(broadcast).await?;
        Ok(json!({
            "unscheduled": true,
            "broadcast": Presenter::broadcast(&unscheduled).await?,
        }))
    })
    .await
}

async fn delete_broadcast(
    ctx: RequestContext<RoleServer>,
    input: BroadcastIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(broadcast) = SmsBroadcast::find(input.broadcast_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no broadcast with id {}. Use list-broadcasts to find one.",
            input.broadcast_id
        ));
    };

    let status = broadcast.status();
    if status != BroadcastStatus::Draft {
        return tool_error(format!(
            "This broadcast is {}. Only a draft can be deleted; unschedule it first if it is scheduled.",
            status.label()
        ));
    }

    let actor = token_from_context(&ctx);

    run_audited_change("delete-broadcast", &raw, actor.as_ref(), || async {
        SmsBroadcast::query()
            .filter(SmsBroadcast::id.eq(broadcast.id))
            .delete()
            .await?;
        Ok(json!({ "deleted": true }))
    })
    .await
}
