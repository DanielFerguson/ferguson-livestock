use laravel::container::Inject;
use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::actions::conversations::SendReply;
use crate::config::shop;
use crate::models::{ConversationFilter, ConversationState, SmsDirection, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::conversation_list::ConversationList;
use crate::sms::opt_keywords::OptOutKeywords;
use crate::support::australian_mobile;
use crate::support::errors::DomainError;

#[laravel::query]
pub struct ConversationQuery {
    #[default]
    pub search: String,
    #[default]
    pub filter: ConversationFilter,
    pub phone: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ReplyInput {
    #[validate(required)]
    pub phone: String,
    #[validate(required, max_length(640))]
    pub body: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ConversationPhoneInput {
    #[validate(required)]
    pub phone: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationListItem {
    pub phone: String,
    pub phone_formatted: String,
    pub name: Option<String>,
    pub last_body: String,
    pub last_direction: SmsDirection,
    pub last_at: String,
    pub unread: u64,
    pub opted_out: bool,
    pub follow_up: bool,
    pub needs_reply: bool,
    pub attention: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMessageItem {
    pub id: i64,
    pub direction: SmsDirection,
    pub body: String,
    pub status: SmsStatus,
    pub status_label: String,
    pub created_at: String,
    pub is_broadcast: bool,
    pub opted_out_in_message: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterOptionItem {
    pub value: ConversationFilter,
    pub label: String,
    pub count: usize,
}

pub async fn index(Query(query): Query<ConversationQuery>) -> laravel::Result<Page> {
    let selected_phone = query
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|raw| australian_mobile::to_e164(raw).unwrap_or_else(|| raw.to_owned()));

    if let Some(ref phone) = selected_phone {
        ConversationList::mark_read(phone).await?;
    }

    let search = query.search.trim().to_owned();
    let summaries = ConversationList::summaries(&search, query.filter).await?;
    let counts = ConversationList::counts(&search).await?;

    let conversations: Vec<ConversationListItem> = summaries
        .into_iter()
        .map(|s| ConversationListItem {
            phone_formatted: australian_mobile::format(&s.phone),
            phone: s.phone,
            name: s.name,
            last_body: s.last.body,
            last_direction: s.last.direction,
            last_at: format_melbourne(s.last.created_at),
            unread: s.unread,
            opted_out: s.opted_out,
            follow_up: s.follow_up,
            needs_reply: s.needs_reply,
            attention: s.attention,
        })
        .collect();

    let filter_options = vec![
        FilterOptionItem {
            value: ConversationFilter::All,
            label: ConversationFilter::All.label().to_owned(),
            count: counts.all,
        },
        FilterOptionItem {
            value: ConversationFilter::NeedsReply,
            label: ConversationFilter::NeedsReply.label().to_owned(),
            count: counts.needs_reply,
        },
        FilterOptionItem {
            value: ConversationFilter::Unread,
            label: ConversationFilter::Unread.label().to_owned(),
            count: counts.unread,
        },
    ];

    let (thread, active_standing, active_subscriber, opted_out) = if let Some(ref phone) = selected_phone {
        let msgs = ConversationList::thread(phone).await?;
        let standing = ConversationList::summary(phone).await?;
        let subscriber = Subscriber::first_where(Subscriber::phone.eq(phone)).await?;
        let opted_out = subscriber.as_ref().is_some_and(|s| !s.is_subscribed());

        let thread_items: Vec<ThreadMessageItem> = msgs
            .into_iter()
            .map(|m| {
                let opted_out_in_message = m.direction == SmsDirection::Inbound && OptOutKeywords::matches(&m.body);
                ThreadMessageItem {
                    id: m.id,
                    direction: m.direction,
                    body: m.body,
                    status: m.status,
                    status_label: m.status.label().to_owned(),
                    created_at: format_melbourne(m.created_at),
                    is_broadcast: m.sms_broadcast_id.is_some(),
                    opted_out_in_message,
                }
            })
            .collect();

        let standing_prop = standing.map(|s| {
            serde_json::json!({
                "followUp": s.follow_up,
                "needsReply": s.needs_reply,
                "attention": s.attention,
            })
        });

        let sub_prop = subscriber.map(|s| {
            serde_json::json!({
                "id": s.id,
                "firstName": s.first_name,
                "phone": s.phone,
                "phoneFormatted": australian_mobile::format(&s.phone),
            })
        });

        (thread_items, standing_prop, sub_prop, opted_out)
    } else {
        (Vec::new(), None, None, false)
    };

    Ok(inertia::render(
        "admin/Conversations/Index",
        props! {
            conversations => conversations,
            filterOptions => filter_options,
            activeFilter => query.filter,
            search => search,
            selectedPhone => selected_phone.as_deref(),
            selectedPhoneFormatted => selected_phone.as_deref().map(australian_mobile::format),
            thread => thread,
            standing => active_standing,
            subscriber => active_subscriber,
            optedOut => opted_out,
        },
    ))
}

pub async fn reply(sms: Inject<dyn SmsGateway>, Valid(input): Valid<ReplyInput>) -> laravel::Result<Redirect> {
    let phone = australian_mobile::to_e164(&input.phone).unwrap_or_else(|| input.phone.clone());

    let message = match SendReply::run(&*sms, &phone, &input.body).await {
        Ok(msg) => msg,
        Err(err) => {
            if let Some(DomainError::CannotReply(msg)) = err.downcast_ref::<DomainError>() {
                inertia::flash("toast_error", msg.clone())?;
                return Ok(Redirect::to(conversation_url(&phone)));
            }
            return Err(err);
        }
    };

    if message.status == SmsStatus::Failed {
        let detail = match message.error_code {
            Some(code) => format!("Twilio refused it (error {code})."),
            None => "Twilio refused it.".to_owned(),
        };
        inertia::flash("toast_error", format!("The text didn’t send: {detail}"))?;
    } else {
        inertia::flash("toast", "Reply sent")?;
    }

    Ok(Redirect::to(conversation_url(&phone)))
}

pub async fn follow_up(Valid(input): Valid<ConversationPhoneInput>) -> laravel::Result<Redirect> {
    let phone = australian_mobile::to_e164(&input.phone).unwrap_or(input.phone);
    ConversationState::follow_up(&phone).await?;

    Ok(Redirect::to(conversation_url(&phone)))
}

pub async fn clear_follow_up(Valid(input): Valid<ConversationPhoneInput>) -> laravel::Result<Redirect> {
    let phone = australian_mobile::to_e164(&input.phone).unwrap_or(input.phone);
    ConversationState::clear_follow_up(&phone).await?;

    Ok(Redirect::to(conversation_url(&phone)))
}

pub async fn done(Valid(input): Valid<ConversationPhoneInput>) -> laravel::Result<Redirect> {
    let phone = australian_mobile::to_e164(&input.phone).unwrap_or(input.phone);
    ConversationState::mark_done(&phone).await?;
    ConversationList::mark_read(&phone).await?;

    Ok(Redirect::to(conversation_url(&phone)))
}

fn conversation_url(phone: &str) -> String {
    format!("/admin/conversations?phone={}", urlencoding::encode(phone))
}

fn format_melbourne(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b, %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%a %-d %b, %-I:%M%P"))
}
