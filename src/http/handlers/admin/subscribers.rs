use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::models::{SmsDirection, SmsMessage, SmsStatus, Subscriber};
use crate::sms::broadcast_preview::BroadcastPreview;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::text::SmsText;
use crate::support::ad_campaign::AdCampaign;
use crate::support::{australian_mobile, melbourne};
use crate::workflows::SignUpConfirmationWorkflow;

#[laravel::query]
pub struct SubscriberFilters {
    #[default]
    pub search: String,
    #[default = "all".to_string()]
    pub from_meta_ads: String,
    #[default = "all".to_string()]
    pub opted_out: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateSubscriberRequest {
    #[validate(max_length(60))]
    pub first_name: Option<String>,
    #[validate(required)]
    pub phone: String,
    #[validate(digits(4))]
    pub postcode: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriberRow {
    pub id: i64,
    pub first_name: Option<String>,
    pub phone: String,
    pub phone_formatted: String,
    pub postcode: Option<String>,
    pub consented_at: String,
    pub consent_source: String,
    pub ad_label: Option<String>,
    pub ad_source: Option<String>,
    pub is_subscribed: bool,
    pub confirmation_status: Option<SmsStatus>,
    pub confirmation_status_label: Option<String>,
    pub confirmation_status_color: Option<String>,
    pub can_be_sent_confirmation: bool,
}

pub async fn index(Query(filters): Query<SubscriberFilters>) -> laravel::Result<Page> {
    let mut query = Subscriber::query()
        .with(Subscriber::sign_up_confirmation)
        .order_by(Subscriber::consented_at.desc())
        .order_by(Subscriber::id.desc());

    match filters.from_meta_ads.as_str() {
        "yes" => query = query.filter(Subscriber::utm_source.eq(AdCampaign::META)),
        "no" => {
            query = query.filter(Subscriber::utm_source.is_null() | Subscriber::utm_source.ne(AdCampaign::META));
        }
        _ => {}
    }

    match filters.opted_out.as_str() {
        "yes" => query = query.filter(Subscriber::unsubscribed_at.is_not_null()),
        "no" => query = query.filter(Subscriber::unsubscribed_at.is_null()),
        _ => {}
    }

    let search = filters.search.trim().to_owned();
    if !search.is_empty() {
        if let Some(digits) = australian_mobile::search_digits(&search) {
            query = query.filter(
                Subscriber::first_name.contains(&search)
                    | Subscriber::postcode.contains(&search)
                    | Subscriber::phone.contains(&digits),
            );
        } else {
            query = query.filter(Subscriber::first_name.contains(&search) | Subscriber::postcode.contains(&search));
        }
    }

    let subscribers = query.paginate(25).await?.with_query_string().map(|sub| {
        let can_send = sub.can_be_sent_confirmation();
        let conf = sub.sign_up_confirmation.as_ref();
        let ad_label = sub
            .utm_source
            .as_ref()
            .map(|src| sub.utm_campaign.clone().unwrap_or_else(|| src.clone()));
        let ad_source = if sub.utm_campaign.is_some() {
            sub.utm_source.clone()
        } else {
            None
        };

        SubscriberRow {
            id: sub.id,
            first_name: sub.first_name,
            phone_formatted: australian_mobile::format(&sub.phone),
            phone: sub.phone,
            postcode: sub.postcode,
            consented_at: melbourne::date(sub.consented_at),
            consent_source: sub.consent_source,
            ad_label,
            ad_source,
            is_subscribed: sub.unsubscribed_at.is_none(),
            confirmation_status: conf.map(|c| c.status),
            confirmation_status_label: conf.map(|c| c.status.label().to_owned()),
            confirmation_status_color: conf.map(|c| c.status.color().to_owned()),
            can_be_sent_confirmation: can_send,
        }
    });

    let confirmation_text = SmsText::for_broadcast(SignUpConfirmationWorkflow::BODY);
    let in_quiet_hours = QuietHours::contains(laravel::now().timestamp());
    let sample_preview = BroadcastPreview::new(confirmation_text.clone(), 1);

    Ok(inertia::render(
        "admin/Subscribers/Index",
        props! {
            subscribers => subscribers,
            inQuietHours => in_quiet_hours,
            confirmationBody => confirmation_text.text,
            confirmationSegmentCostCents => sample_preview.estimated_cost(),
            filters => json!({
                "search": search,
                "fromMetaAds": filters.from_meta_ads,
                "optedOut": filters.opted_out,
            }),
        },
    ))
}

pub async fn edit(mut subscriber: Subscriber) -> laravel::Result<Page> {
    subscriber.load(Subscriber::sign_up_confirmation).await?;

    let messages: Vec<serde_json::Value> = SmsMessage::query()
        .filter(SmsMessage::subscriber_id.eq(subscriber.id))
        .order_by(SmsMessage::created_at.desc())
        .order_by(SmsMessage::id.desc())
        .get()
        .await?
        .into_iter()
        .map(|msg| {
            let direction_label = if msg.direction == SmsDirection::Inbound {
                "Reply"
            } else {
                "Sent to them"
            };
            json!({
                "id": msg.id,
                "createdAt": melbourne::date_and_time(msg.created_at),
                "direction": msg.direction,
                "directionLabel": direction_label,
                "body": msg.body,
                "status": msg.status,
                "statusLabel": msg.status.label(),
                "statusColor": msg.status.color(),
            })
        })
        .collect();

    Ok(inertia::render(
        "admin/Subscribers/Edit",
        props! {
            subscriber => json!({
                "id": subscriber.id,
                "firstName": subscriber.first_name,
                "phone": australian_mobile::format(&subscriber.phone),
                "postcode": subscriber.postcode,
                "consentedAt": melbourne::date_and_time(subscriber.consented_at),
                "consentSource": subscriber.consent_source,
                "consentWording": subscriber.consent_wording,
                "consentIp": subscriber.consent_ip,
                "unsubscribedAt": subscriber.unsubscribed_at.map(melbourne::date_and_time),
                "isSubscribed": subscriber.is_subscribed(),
            }),
            messages => messages,
        },
    ))
}

pub async fn update(
    mut subscriber: Subscriber,
    Valid(input): Valid<UpdateSubscriberRequest>,
) -> laravel::Result<Redirect> {
    let Some(e164) = australian_mobile::to_e164(&input.phone) else {
        invalid!(phone => "Enter an Australian mobile number, like 0412 345 678.");
    };

    let duplicate = Subscriber::query()
        .filter(Subscriber::phone.eq(&e164) & Subscriber::id.ne(subscriber.id))
        .exists()
        .await?;

    if duplicate {
        invalid!(phone => "Someone on the list already has this number.");
    }

    let first_name = input
        .first_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let postcode = input
        .postcode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    update!(subscriber {
        first_name,
        phone: e164,
        postcode,
    })
    .await?;

    inertia::flash("toast", "Saved")?;

    Ok(redirect!(edit, &subscriber))
}

pub async fn destroy(subscriber: Subscriber) -> laravel::Result<Redirect> {
    subscriber.delete().await?;

    inertia::flash("toast", "Subscriber deleted")?;

    Ok(redirect!(index))
}
