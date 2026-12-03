use std::collections::{HashMap, HashSet};

use laravel::db;
use serde::Serialize;

use crate::models::{ConversationFilter, ConversationState, SmsDirection, SmsMessage, Subscriber};
use crate::support::australian_mobile;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
    pub phone: String,
    pub name: Option<String>,
    pub last: SmsMessage,
    pub unread: u64,
    pub opted_out: bool,
    pub follow_up: bool,
    pub needs_reply: bool,
    pub attention: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ConversationCounts {
    pub all: usize,
    pub needs_reply: usize,
    pub unread: usize,
}

#[derive(Debug, db::FromRow)]
struct IdRow {
    id: i64,
}

#[derive(Debug, db::FromRow)]
struct UnreadRow {
    contact_phone: String,
    unread: i64,
}

#[derive(Debug, db::FromRow)]
struct PhoneRow {
    contact_phone: String,
}

pub struct ConversationList;

impl ConversationList {
    const LIMIT: usize = 100;

    pub async fn summaries(search: &str, filter: ConversationFilter) -> laravel::Result<Vec<ConversationSummary>> {
        let phones = Self::phones(search).await?;
        let mut summaries = Self::build(&phones).await?;

        summaries.retain(|summary| match filter {
            ConversationFilter::All => true,
            ConversationFilter::NeedsReply => summary.needs_reply,
            ConversationFilter::Unread => summary.unread > 0 || summary.follow_up,
        });

        summaries.sort_by(|a, b| {
            b.attention
                .cmp(&a.attention)
                .then_with(|| b.last.created_at.cmp(&a.last.created_at))
                .then_with(|| b.last.id.cmp(&a.last.id))
        });

        summaries.truncate(Self::LIMIT);
        Ok(summaries)
    }

    pub async fn counts(search: &str) -> laravel::Result<ConversationCounts> {
        let phones = Self::phones(search).await?;
        let all = Self::build(&phones).await?;

        Ok(ConversationCounts {
            all: all.len(),
            needs_reply: all.iter().filter(|s| s.needs_reply).count(),
            unread: all.iter().filter(|s| s.unread > 0 || s.follow_up).count(),
        })
    }

    pub async fn summary(phone: &str) -> laravel::Result<Option<ConversationSummary>> {
        let phones = vec![phone.to_owned()];
        Ok(Self::build(&phones).await?.into_iter().next())
    }

    pub async fn thread(phone: &str) -> laravel::Result<Vec<SmsMessage>> {
        SmsMessage::query()
            .with(SmsMessage::broadcast)
            .filter(SmsMessage::contact_phone.eq(phone))
            .order_by(SmsMessage::created_at)
            .order_by(SmsMessage::id)
            .get()
            .await
    }

    pub async fn mark_read(phone: &str) -> laravel::Result<u64> {
        SmsMessage::query()
            .filter(
                SmsMessage::contact_phone.eq(phone)
                    & SmsMessage::direction.eq(SmsDirection::Inbound)
                    & SmsMessage::read_at.is_null(),
            )
            .update()
            .read_at(Some(laravel::now().timestamp()))
            .await
    }

    pub async fn attention_count() -> laravel::Result<u64> {
        let unread_phones: Vec<PhoneRow> = db::query!(
            "SELECT DISTINCT contact_phone FROM sms_messages WHERE direction = 'inbound' AND read_at IS NULL"
        )
        .select_as()
        .await?;

        let flagged_phones = ConversationState::query()
            .filter(ConversationState::follow_up_at.is_not_null())
            .pluck(ConversationState::contact_phone)
            .await?;

        let mut unique: HashSet<String> = unread_phones.into_iter().map(|r| r.contact_phone).collect();
        unique.extend(flagged_phones);

        Ok(unique.len() as u64)
    }

    async fn build(phones: &[String]) -> laravel::Result<Vec<ConversationSummary>> {
        if phones.is_empty() {
            return Ok(Vec::new());
        }

        let latest_ids: Vec<i64> = db::query!(
            "SELECT DISTINCT ON (contact_phone) id FROM sms_messages WHERE contact_phone IN ({...phones}) AND sms_broadcast_id IS NULL ORDER BY contact_phone, created_at DESC, id DESC"
        )
        .select_as::<IdRow>()
        .await?
        .into_iter()
        .map(|row| row.id)
        .collect();

        if latest_ids.is_empty() {
            return Ok(Vec::new());
        }

        let latest = SmsMessage::query()
            .filter(SmsMessage::id.is_in(&latest_ids))
            .get()
            .await?;

        let unread_rows: Vec<UnreadRow> = db::query!(
            "SELECT contact_phone, COUNT(*) AS unread FROM sms_messages WHERE contact_phone IN ({...phones}) AND direction = 'inbound' AND read_at IS NULL GROUP BY contact_phone"
        )
        .select_as()
        .await?;

        let unread_map: HashMap<String, u64> = unread_rows
            .into_iter()
            .map(|row| (row.contact_phone, row.unread.max(0) as u64))
            .collect();

        let states: HashMap<String, ConversationState> = ConversationState::query()
            .filter(ConversationState::contact_phone.is_in(phones))
            .get()
            .await?
            .into_iter()
            .map(|state| (state.contact_phone.clone(), state))
            .collect();

        let subscribers: HashMap<String, Subscriber> = Subscriber::query()
            .filter(Subscriber::phone.is_in(phones))
            .get()
            .await?
            .into_iter()
            .map(|sub| (sub.phone.clone(), sub))
            .collect();

        let summaries = latest
            .into_iter()
            .map(|last| {
                let phone = last.contact_phone.clone();
                let state = states.get(&phone);
                let subscriber = subscribers.get(&phone);
                let unread = unread_map.get(&phone).copied().unwrap_or(0);
                let follow_up = state.is_some_and(|s| s.follow_up_at.is_some());
                let opted_out = subscriber.is_some_and(|s| !s.is_subscribed());
                let needs_reply = !opted_out
                    && last.direction == SmsDirection::Inbound
                    && state
                        .and_then(|s| s.done_at)
                        .is_none_or(|done_at| last.created_at > done_at);
                let attention = unread > 0 || follow_up || needs_reply;

                ConversationSummary {
                    phone,
                    name: subscriber.and_then(|s| s.first_name.clone()),
                    last,
                    unread,
                    opted_out,
                    follow_up,
                    needs_reply,
                    attention,
                }
            })
            .collect();

        Ok(summaries)
    }

    async fn phones(search: &str) -> laravel::Result<Vec<String>> {
        let search = search.trim();

        let rows: Vec<PhoneRow> = if search.is_empty() {
            db::query!("SELECT DISTINCT contact_phone FROM sms_messages WHERE direction = 'inbound'")
                .select_as()
                .await?
        } else {
            let matching_name_phones = Subscriber::query()
                .filter(Subscriber::first_name.contains(search))
                .pluck(Subscriber::phone)
                .await?;

            let digits = australian_mobile::search_digits(search);

            let mut query = SmsMessage::query().filter(SmsMessage::direction.eq(SmsDirection::Inbound));

            match (matching_name_phones.is_empty(), digits) {
                (false, Some(digits)) => {
                    query = query.filter(
                        SmsMessage::contact_phone.is_in(&matching_name_phones)
                            | SmsMessage::contact_phone.contains(&digits),
                    );
                }
                (false, None) => {
                    query = query.filter(SmsMessage::contact_phone.is_in(&matching_name_phones));
                }
                (true, Some(digits)) => {
                    query = query.filter(SmsMessage::contact_phone.contains(&digits));
                }
                (true, None) => {
                    return Ok(Vec::new());
                }
            }

            let mut seen = HashSet::new();
            query
                .pluck(SmsMessage::contact_phone)
                .await?
                .into_iter()
                .filter(|phone| seen.insert(phone.clone()))
                .map(|contact_phone| PhoneRow { contact_phone })
                .collect()
        };

        Ok(rows.into_iter().map(|r| r.contact_phone).collect())
    }
}
