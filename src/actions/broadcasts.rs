use std::collections::HashSet;

use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::time::Timestamp;

use crate::config::services::TwilioConfig;
use crate::config::shop::ShopConfig;
use crate::jobs::send_broadcast_messages::SendBroadcastMessages;
use crate::jobs::start_broadcast_when_due::StartBroadcastWhenDue;
use crate::models::{BroadcastAudience, BroadcastStatus, Drop, SmsBroadcast, SmsDirection, SmsStatus, Subscriber};
use crate::services::sms_gateway::SmsGateway;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::text::SmsText;
use crate::support::errors::DomainError;

#[derive(Clone, Debug, Default)]
pub struct SaveBroadcastInput {
    pub body: Option<String>,
    pub postcodes: Option<Vec<String>>,
    pub subscriber_ids: Option<Vec<i64>>,
    pub drop_id: Option<Option<i64>>,
}

pub struct SaveBroadcast;

impl SaveBroadcast {
    pub const MAX_CHARACTERS: usize = 640;

    pub async fn run(
        broadcast: Option<SmsBroadcast>,
        changes: SaveBroadcastInput,
        created_by: Option<i64>,
    ) -> laravel::Result<SmsBroadcast> {
        if let Some(ref existing) = broadcast
            && !existing.status().is_editable()
        {
            return Err(DomainError::cannot_change_broadcast(format!(
                "This broadcast is {} and can no longer be edited.",
                existing.status().label()
            ))
            .into());
        }

        let next_body = match changes.body {
            Some(raw_body) => {
                let tidied = SmsText::tidy(&raw_body);
                let len = tidied.chars().count();
                if tidied.is_empty() || len > Self::MAX_CHARACTERS {
                    return Err(DomainError::cannot_change_broadcast(format!(
                        "The message must be 1 to {} characters. Do not add the \"Ferguson Livestock:\" prefix or the STOP line; they are added for you.",
                        Self::MAX_CHARACTERS
                    ))
                    .into());
                }
                Some(tidied)
            }
            None if broadcast.is_none() => {
                return Err(DomainError::cannot_change_broadcast("A new broadcast needs a message.").into());
            }
            None => None,
        };

        let next_audience = if changes.postcodes.is_some() || changes.subscriber_ids.is_some() {
            let postcodes = changes
                .postcodes
                .unwrap_or_else(|| broadcast.as_ref().map(|b| b.postcodes().to_vec()).unwrap_or_default());
            let subscribers = changes.subscriber_ids.unwrap_or_else(|| {
                broadcast
                    .as_ref()
                    .map(|b| b.subscriber_ids().to_vec())
                    .unwrap_or_default()
            });

            if !subscribers.is_empty() {
                let unique: HashSet<i64> = subscribers.iter().copied().collect();
                let found = Subscriber::query()
                    .filter(Subscriber::id.is_in(&subscribers))
                    .count()
                    .await?;
                if found != unique.len() as u64 {
                    return Err(DomainError::cannot_change_broadcast(
                        "One of the chosen subscriber ids does not exist. Use list-subscribers to find them.",
                    )
                    .into());
                }
            }

            Some(BroadcastAudience { postcodes, subscribers })
        } else {
            None
        };

        if let Some(Some(drop_id)) = changes.drop_id
            && !Drop::query().filter(Drop::id.eq(drop_id)).exists().await?
        {
            return Err(DomainError::cannot_change_broadcast(format!("There is no drop with id {drop_id}.")).into());
        }

        match broadcast {
            Some(mut existing) => {
                let body = next_body.unwrap_or_else(|| existing.body.clone());
                let audience = next_audience.unwrap_or_else(|| existing.audience.clone());
                let drop_id = changes.drop_id.unwrap_or(existing.drop_id);

                update!(existing {
                    body,
                    audience,
                    drop_id,
                })
                .await?;

                Ok(existing)
            }
            None => {
                let body = next_body.expect("validated non-none for new broadcast");
                let audience = next_audience.unwrap_or_default();
                let drop_id = changes.drop_id.flatten();

                create!(SmsBroadcast {
                    body,
                    audience,
                    drop_id,
                    created_by,
                })
                .await
            }
        }
    }
}

pub struct ScheduleBroadcast;

impl ScheduleBroadcast {
    pub fn blocker(broadcast: &SmsBroadcast, at: Timestamp, acknowledge_quiet_hours: bool) -> Option<String> {
        if !broadcast.status().is_editable() {
            return Some(format!(
                "This broadcast is {} and can no longer be scheduled.",
                broadcast.status().label()
            ));
        }

        if at <= laravel::now().timestamp() {
            return Some("Pick a time in the future.".to_owned());
        }

        if QuietHours::contains(at) && !acknowledge_quiet_hours {
            return Some("That time is between 8pm and 8am in Melbourne, when people may be asleep. Pick another time, or confirm the owner wants it.".to_owned());
        }

        None
    }

    pub async fn run(
        mut broadcast: SmsBroadcast,
        at: Timestamp,
        acknowledge_quiet_hours: bool,
    ) -> laravel::Result<SmsBroadcast> {
        if let Some(blocker) = Self::blocker(&broadcast, at, acknowledge_quiet_hours) {
            return Err(DomainError::cannot_change_broadcast_titled("Can’t schedule it", blocker).into());
        }

        update!(broadcast {
            scheduled_for: Some(at),
        })
        .await?;

        StartBroadcastWhenDue::time_for(&broadcast).await?;

        Ok(broadcast)
    }
}

pub struct UnscheduleBroadcast;

impl UnscheduleBroadcast {
    pub async fn run(mut broadcast: SmsBroadcast) -> laravel::Result<SmsBroadcast> {
        if broadcast.status() != BroadcastStatus::Scheduled {
            return Err(DomainError::cannot_change_broadcast(
                "Only a scheduled broadcast that has not started can be unscheduled.",
            )
            .into());
        }

        update!(broadcast {
            scheduled_for: None::<Timestamp>,
        })
        .await?;

        Ok(broadcast)
    }
}

pub struct StartBroadcast;

impl StartBroadcast {
    /// Atomically claim a broadcast and queue one message per subscribed recipient.
    /// Returns `None` if the broadcast had already started.
    pub async fn run(broadcast: &mut SmsBroadcast) -> laravel::Result<Option<u64>> {
        let broadcast_id = broadcast.id;
        let body_text = broadcast.text().text;
        let from_number = laravel::config()
            .section::<TwilioConfig>()
            .from()
            .unwrap_or_default()
            .to_owned();
        let recipient_query = broadcast.recipients();

        let queued = db::transaction(async |_| {
            let now = laravel::now().timestamp();

            let claimed = SmsBroadcast::query()
                .filter(SmsBroadcast::id.eq(broadcast_id) & SmsBroadcast::started_at.is_null())
                .update()
                .started_at(Some(now))
                .await?;

            if claimed == 0 {
                return Ok(None);
            }

            let recipients = recipient_query.order_by(Subscriber::id).get().await?;
            let mut inserted_total = 0_u64;

            for chunk in recipients.chunks(500) {
                let rows: Vec<_> = chunk
                    .iter()
                    .map(|sub| {
                        values! {
                            subscriber_id: sub.id,
                            sms_broadcast_id: broadcast_id,
                            direction: SmsDirection::Outbound,
                            to: sub.phone.as_str(),
                            from: from_number.as_str(),
                            body: body_text.as_str(),
                            status: SmsStatus::Queued,
                            created_at: now,
                            updated_at: now,
                            contact_phone: sub.phone.as_str(),
                        }
                    })
                    .collect();

                inserted_total += db::table("sms_messages").insert_or_ignore(rows).await?;
            }

            Ok(Some(inserted_total))
        })
        .await?;

        if queued.is_some() {
            SendBroadcastMessages { broadcast_id }.dispatch().await?;
        }

        broadcast.refresh().await?;

        Ok(queued)
    }
}

pub struct SendBroadcastNow;

impl SendBroadcastNow {
    pub async fn blocker(
        broadcast: &SmsBroadcast,
        acknowledge_quiet_hours: bool,
    ) -> laravel::Result<Option<(String, String)>> {
        if !broadcast.status().is_editable() {
            return Ok(Some((
                "Can’t send it".to_owned(),
                format!(
                    "This broadcast is {}, so it can't be sent again.",
                    broadcast.status().label()
                ),
            )));
        }

        if !broadcast.recipients().exists().await? {
            return Ok(Some((
                "Nobody to send to".to_owned(),
                "No one subscribed matches this audience.".to_owned(),
            )));
        }

        if QuietHours::contains(laravel::now().timestamp()) && !acknowledge_quiet_hours {
            return Ok(Some((
                "Can’t send it".to_owned(),
                "It is between 8pm and 8am in Melbourne, when people may be asleep. Wait until morning, or confirm the owner wants it sent now.".to_owned(),
            )));
        }

        Ok(None)
    }

    pub async fn run(broadcast: &mut SmsBroadcast, acknowledge_quiet_hours: bool) -> laravel::Result<u64> {
        if let Some((title, message)) = Self::blocker(broadcast, acknowledge_quiet_hours).await? {
            return Err(DomainError::cannot_change_broadcast_titled(title, message).into());
        }

        let Some(queued) = StartBroadcast::run(broadcast).await? else {
            return Err(DomainError::cannot_change_broadcast_titled(
                "Already sending",
                "This broadcast had already started sending.",
            )
            .into());
        };

        Ok(queued)
    }
}

pub struct SendBroadcastTest;

impl SendBroadcastTest {
    pub async fn run(sms: &dyn SmsGateway, broadcast: &SmsBroadcast) -> laravel::Result<String> {
        let phone = laravel::config()
            .section::<ShopConfig>()
            .admin_phone
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned);

        let Some(phone) = phone else {
            return Err(DomainError::cannot_change_broadcast_titled(
                "Add your mobile number first",
                "Set SHOP_ADMIN_PHONE to your mobile, like +61412345678, to get test texts.",
            )
            .into());
        };

        if let Err(err) = sms.send(&phone, &broadcast.text().text).await {
            return Err(DomainError::cannot_change_broadcast_titled("The test didn’t send", err.to_string()).into());
        }

        Ok(phone)
    }
}
