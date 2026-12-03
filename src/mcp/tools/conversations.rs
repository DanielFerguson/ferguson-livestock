use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::conversations;
use crate::config::services::TwilioConfig;
use crate::mcp::support::{
    ConfirmationTokens, Presenter, destructive_annotations, non_destructive_annotations, read_only_annotations,
    run_audited_change, token_from_context, tool_error, tool_json, tool_route,
};
use crate::models::{ConversationFilter, ConversationState, SmsMessage, SmsStatus};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::conversation_list::ConversationList;
use crate::sms::text::SmsText;
use crate::support::australian_mobile;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListConversationsInput {
    /// all (default), needs_reply or unread.
    pub filter: Option<ConversationFilter>,
    /// Name or phone number.
    pub search: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetConversationInput {
    /// The contact number, 0412 345 678 or +61412345678.
    pub phone: String,
    /// Also mark their texts as read. Defaults to false.
    pub mark_read: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PrepareReplyInput {
    /// The contact number, 0412 345 678 or +61412345678.
    pub phone: String,
    /// The reply, as the customer will read it.
    pub body: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendReplyInput {
    /// The contact number, 0412 345 678 or +61412345678.
    pub phone: String,
    /// Exactly the text that was prepared.
    pub body: String,
    /// From prepare-reply.
    pub confirmation_token: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAction {
    FollowUp,
    ClearFollowUp,
    Done,
    Read,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateConversationInput {
    /// The contact number, 0412 345 678 or +61412345678.
    pub phone: String,
    /// follow_up flags it, clear_follow_up removes the flag, done ticks it off, read marks their texts read.
    pub action: ConversationAction,
}

pub fn router<S: Send + Sync + 'static>() -> ToolRouter<S> {
    ToolRouter::new()
        .with_route(tool_route(
            "list-conversations",
            "The inbox: people who have texted in, attention-needing first. Filter by all, needs_reply or unread (which includes flagged follow-ups), or search by name or number.",
            read_only_annotations(),
            list_conversations,
        ))
        .with_route(tool_route(
            "get-conversation",
            "The full thread with one phone number, oldest first: what they sent and what was sent to them, with broadcasts marked. Does not mark anything read unless mark_read is true.",
            read_only_annotations(),
            get_conversation,
        ))
        .with_route(tool_route(
            "prepare-reply",
            "Step 1 of replying to a customer. Checks the reply can be sent (they have texted in, have not opted out, the text is 1 to 640 characters) and shows exactly what will be sent and what it costs, without sending. Returns a confirmation_token for send-reply. Replies carry no prefix or opt-out line. Show the owner the text and wait for their yes. A new text from the customer, or any change to your text, voids the token.",
            read_only_annotations(),
            prepare_reply,
        ))
        .with_route(tool_route(
            "send-reply",
            "Step 2: text the reply to the customer. Needs the confirmation_token from prepare-reply for this exact phone and text, and the thread unchanged since. Sends a real text and cannot be undone.",
            destructive_annotations(false, true),
            send_reply,
        ))
        .with_route(tool_route(
            "update-conversation",
            "Manage one conversation in the inbox: flag it to follow up on, clear that flag, tick it off as done (a new text from them reopens it), or mark their texts read.",
            non_destructive_annotations(true),
            update_conversation,
        ))
}

async fn reply_fingerprint(phone: &str, text: &str) -> laravel::Result<Value> {
    let last_id: Option<i64> = SmsMessage::query()
        .filter(SmsMessage::contact_phone.eq(phone))
        .max(SmsMessage::id)
        .await?;

    Ok(json!({
        "phone": phone,
        "text": text,
        "last_message": last_id,
    }))
}

async fn list_conversations(
    _ctx: RequestContext<RoleServer>,
    input: ListConversationsInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let search = input.search.as_deref().map(str::trim).unwrap_or("");
    if search.chars().count() > 100 {
        return tool_error("search may not be greater than 100 characters.");
    }

    let filter = input.filter.unwrap_or_default();
    let counts = ConversationList::counts(search)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let summaries = ConversationList::summaries(search, filter)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let presented: Vec<Value> = summaries.iter().map(Presenter::conversation).collect();

    tool_json(&json!({
        "counts": counts,
        "conversations": presented,
    }))
}

async fn get_conversation(
    _ctx: RequestContext<RoleServer>,
    input: GetConversationInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let raw_phone = input.phone.trim();
    if raw_phone.is_empty() || raw_phone.chars().count() > 30 {
        return tool_error("phone is required (max 30 chars).");
    }

    let phone = australian_mobile::to_e164(raw_phone).unwrap_or_else(|| raw_phone.to_owned());
    let Some(summary) = ConversationList::summary(&phone)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(
            "Nobody with that number has texted in, so there is no conversation. Numbers can be written 0412 345 678 or +61412345678.",
        );
    };

    let thread = ConversationList::thread(&phone)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if input.mark_read.unwrap_or(false) {
        ConversationList::mark_read(&phone)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    }

    let mut presented = Presenter::conversation(&summary);
    let messages: Vec<Value> = thread.iter().map(Presenter::message).collect();
    if let Some(obj) = presented.as_object_mut() {
        obj.insert("messages".to_owned(), Value::Array(messages));
    }

    tool_json(&presented)
}

async fn prepare_reply(
    ctx: RequestContext<RoleServer>,
    input: PrepareReplyInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let raw_phone = input.phone.trim();
    if raw_phone.is_empty() || raw_phone.chars().count() > 30 {
        return tool_error("phone is required (max 30 chars).");
    }
    if input.body.trim().is_empty() || input.body.chars().count() > 2000 {
        return tool_error("body is required (max 2000 chars).");
    }

    let phone = australian_mobile::to_e164(raw_phone).unwrap_or_else(|| raw_phone.to_owned());
    let text = SmsText::tidy(&input.body);
    let blocker = conversations::reply_blocker(&phone, &text)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let summary = ConversationList::summary(&phone)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let segments = SmsText::new(&text).segments();
    let segment_cost = laravel::config().section::<TwilioConfig>().segment_cost_cents;
    let token = token_from_context(&ctx);

    let confirmation_token = if blocker.is_none() {
        let fp = reply_fingerprint(&phone, &text)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Some(
            ConfirmationTokens::issue("send-reply", &format!("reply:{phone}"), &fp, token.as_ref())
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        )
    } else {
        None
    };

    let can_send = blocker.is_none();

    tool_json(&json!({
        "can_send": can_send,
        "blocker": blocker.as_ref().map(ToString::to_string),
        "to": australian_mobile::readable(&phone),
        "name": summary.and_then(|s| s.name),
        "will_send": text,
        "characters": text.chars().count(),
        "texts": segments,
        "estimated_cost": Presenter::money((segments as i32).saturating_mul(segment_cost)),
        "confirmation_token": confirmation_token,
        "next": if can_send {
            "Show the owner the text and send-reply with the confirmation_token once they say yes."
        } else {
            "Fix the problem; this reply cannot be sent."
        },
    }))
}

async fn send_reply(
    ctx: RequestContext<RoleServer>,
    input: SendReplyInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let raw_phone = input.phone.trim();
    if raw_phone.is_empty() || raw_phone.chars().count() > 30 {
        return tool_error("phone is required (max 30 chars).");
    }
    if input.body.trim().is_empty() || input.body.chars().count() > 2000 {
        return tool_error("body is required (max 2000 chars).");
    }

    let phone = australian_mobile::to_e164(raw_phone).unwrap_or_else(|| raw_phone.to_owned());
    let text = SmsText::tidy(&input.body);
    let actor = token_from_context(&ctx);

    let fp = reply_fingerprint(&phone, &text)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let confirmed = ConfirmationTokens::consume(
        input.confirmation_token.trim(),
        "send-reply",
        &format!("reply:{phone}"),
        &fp,
        actor.as_ref(),
    )
    .await
    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if !confirmed {
        return tool_error(
            "That confirmation_token is not valid for this reply (used, expired, the text changed, or the customer has texted again). Call prepare-reply again and show the owner the text.",
        );
    }

    let sms = laravel::resolve::<dyn SmsGateway>()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    run_audited_change("send-reply", &raw, actor.as_ref(), || async {
        let message = conversations::send_reply(&*sms, &phone, &text).await?;
        Ok(json!({
            "sent": message.status == SmsStatus::Sent,
            "message": Presenter::message(&message),
        }))
    })
    .await
}

async fn update_conversation(
    ctx: RequestContext<RoleServer>,
    input: UpdateConversationInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let raw_phone = input.phone.trim();
    if raw_phone.is_empty() || raw_phone.chars().count() > 30 {
        return tool_error("phone is required (max 30 chars).");
    }

    let phone = australian_mobile::to_e164(raw_phone).unwrap_or_else(|| raw_phone.to_owned());

    if ConversationList::summary(&phone)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
        .is_none()
    {
        return tool_error("Nobody with that number has texted in, so there is no conversation.");
    }

    let actor = token_from_context(&ctx);

    run_audited_change("update-conversation", &raw, actor.as_ref(), || async {
        match input.action {
            ConversationAction::FollowUp => {
                ConversationState::follow_up(&phone).await?;
            }
            ConversationAction::ClearFollowUp => {
                ConversationState::clear_follow_up(&phone).await?;
            }
            ConversationAction::Done => {
                ConversationState::mark_done(&phone).await?;
            }
            ConversationAction::Read => {
                ConversationList::mark_read(&phone).await?;
            }
        }

        let summary = ConversationList::summary(&phone).await?;
        Ok(json!({
            "updated": true,
            "conversation": summary.as_ref().map(Presenter::conversation),
        }))
    })
    .await
}
