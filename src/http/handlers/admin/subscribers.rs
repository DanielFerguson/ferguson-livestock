use std::collections::HashMap;

use laravel::http::{Download, Redirect, Response, UploadedFile};
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::config::shop;
use crate::jobs::send_sign_up_confirmation::SendSignUpConfirmation;
use crate::models::{SmsDirection, SmsMessage, SmsStatus, Subscriber};
use crate::sms::broadcast_preview::BroadcastPreview;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::text::SmsText;
use crate::support::ad_campaign::AdCampaign;
use crate::support::australian_mobile;
use crate::support::spreadsheet::SpreadsheetCell;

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

#[laravel::input]
#[validate(authenticated)]
pub struct BulkSendConfirmationRequest {
    #[validate(required)]
    pub subscriber_ids: Vec<i64>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ImportSubscribersRequest {
    #[validate(required, extensions("csv"), max_kilobytes(5120))]
    pub file: UploadedFile,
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
            consented_at: format_melbourne_date(sub.consented_at),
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

    let confirmation_text = SmsText::for_broadcast(SendSignUpConfirmation::BODY);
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

pub async fn edit(Params(subscriber_id): Params<i64>) -> laravel::Result<Page> {
    let subscriber = Subscriber::query()
        .filter(Subscriber::id.eq(subscriber_id))
        .with(Subscriber::sign_up_confirmation)
        .first()
        .await?
        .or_abort(404)?;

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
                "createdAt": format_melbourne(msg.created_at),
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
                "consentedAt": format_melbourne(subscriber.consented_at),
                "consentSource": subscriber.consent_source,
                "consentWording": subscriber.consent_wording,
                "consentIp": subscriber.consent_ip,
                "unsubscribedAt": subscriber.unsubscribed_at.map(format_melbourne),
                "isSubscribed": subscriber.is_subscribed(),
            }),
            messages => messages,
        },
    ))
}

pub async fn update(
    Params(subscriber_id): Params<i64>,
    Valid(input): Valid<UpdateSubscriberRequest>,
) -> laravel::Result<Redirect> {
    let mut subscriber = Subscriber::find_or_fail(subscriber_id).await?;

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

    Ok(Redirect::to(format!("/admin/subscribers/{}/edit", subscriber.id)))
}

pub async fn destroy(Params(subscriber_id): Params<i64>) -> laravel::Result<Redirect> {
    let subscriber = Subscriber::find_or_fail(subscriber_id).await?;
    Subscriber::query()
        .filter(Subscriber::id.eq(subscriber.id))
        .delete()
        .await?;

    inertia::flash("toast", "Subscriber deleted")?;

    Ok(Redirect::to("/admin/subscribers"))
}

pub async fn opt_out(Params(subscriber_id): Params<i64>) -> laravel::Result<Redirect> {
    let mut subscriber = Subscriber::find_or_fail(subscriber_id).await?;
    subscriber.opt_out().await?;
    inertia::flash("toast", "Opted out")?;

    Ok(Redirect::back())
}

pub async fn send_confirmation(Params(subscriber_id): Params<i64>) -> laravel::Result<Redirect> {
    let subscriber = Subscriber::find_or_fail(subscriber_id).await?;
    let queued = SendSignUpConfirmation::queue_if_needed(&subscriber).await?;

    if queued {
        let msg = if QuietHours::contains(laravel::now().timestamp()) {
            "Confirmation text queued for 8am"
        } else {
            "Confirmation text on its way"
        };
        inertia::flash("toast", msg)?;
    } else {
        inertia::flash("toast", "They’ve opted out or already have a confirmation text.")?;
    }

    Ok(Redirect::back())
}

pub async fn send_confirmations_bulk(Valid(input): Valid<BulkSendConfirmationRequest>) -> laravel::Result<Redirect> {
    let subscribers = Subscriber::query()
        .filter(Subscriber::id.is_in(&input.subscriber_ids))
        .get()
        .await?;

    let mut queued = 0usize;
    for sub in &subscribers {
        if SendSignUpConfirmation::queue_if_needed(sub).await? {
            queued += 1;
        }
    }

    if queued == 0 {
        inertia::flash("toast_error", "Nobody selected can have a confirmation text")?;
        return Ok(Redirect::back());
    }

    let noun = if queued == 1 { "text" } else { "texts" };
    let msg = if QuietHours::contains(laravel::now().timestamp()) {
        format!("{queued} confirmation {noun} queued for 8am")
    } else {
        let pronoun = if queued == 1 { "its" } else { "their" };
        format!("{queued} confirmation {noun} on {pronoun} way")
    };
    inertia::flash("toast", msg)?;

    Ok(Redirect::back())
}

pub async fn export_csv() -> laravel::Result<Response> {
    let subscribers = Subscriber::query().order_by(Subscriber::id).get().await?;
    let mut writer = csv::Writer::from_writer(Vec::new());

    writer.write_record([
        "first_name",
        "phone",
        "postcode",
        "subscribed",
        "consented_at",
        "consent_source",
        "consent_wording",
        "consent_ip",
        "unsubscribed_at",
    ])?;

    for sub in subscribers {
        let consented_at = format_melbourne_csv(sub.consented_at);
        let unsubscribed_at = sub.unsubscribed_at.map(format_melbourne_csv).unwrap_or_default();

        writer.write_record([
            SpreadsheetCell::safe(sub.first_name.as_deref()).unwrap_or_default(),
            sub.phone.clone(),
            sub.postcode.unwrap_or_default(),
            if sub.unsubscribed_at.is_none() {
                "yes".to_owned()
            } else {
                "no".to_owned()
            },
            consented_at,
            sub.consent_source,
            sub.consent_wording,
            sub.consent_ip.unwrap_or_default(),
            unsubscribed_at,
        ])?;
    }

    let bytes = writer
        .into_inner()
        .map_err(|err| laravel::Error::msg(format!("Failed to finalize subscribers CSV: {}", err.error())))?;
    let csv = String::from_utf8(bytes)?;

    let date_str = laravel::now()
        .in_tz(shop::TIMEZONE)
        .map(|z| z.date().format("%Y-%m-%d"))
        .unwrap_or_else(|_| laravel::now().date().format("%Y-%m-%d"));

    Ok(Download::new(format!("subscribers-{date_str}.csv"), csv)
        .content_type("text/csv; charset=utf-8")
        .into_response())
}

pub async fn import_klaviyo(Valid(input): Valid<ImportSubscribersRequest>) -> laravel::Result<Redirect> {
    let bytes = input.file.bytes().await?;
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes.as_slice());

    let headers = reader
        .headers()
        .map_err(|_| laravel::validation::InvalidInput::new().with("file", "Could not read the CSV header row."))?
        .clone();

    let header_index: HashMap<String, usize> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| (h.trim().to_ascii_lowercase(), i))
        .collect();

    let phone_col = find_column(&header_index, &["phone number", "phone", "mobile", "phone_number"]);
    let consented_col = find_column(
        &header_index,
        &[
            "sms consent timestamp",
            "sms consent date",
            "sms_consent_timestamp",
            "consented_at",
        ],
    );
    let first_name_col = find_column(&header_index, &["first name", "first_name"]);
    let postcode_col = find_column(&header_index, &["zip code", "postal code", "postcode", "zip"]);
    let consent_status_col = find_column(&header_index, &["sms consent", "sms consent status", "sms_consent"]);

    let Some(phone_col) = phone_col else {
        invalid!(file => "The CSV is missing a Phone Number column.");
    };
    let Some(consented_col) = consented_col else {
        invalid!(file => "The CSV is missing an SMS Consent Timestamp column.");
    };

    const CONSENTED_VALUES: &[&str] = &["SUBSCRIBED", "TRUE", "YES", "Y", "1"];

    let mut total_rows = 0usize;
    let mut imported_rows = 0usize;
    let mut failed_rows = 0usize;

    for record_res in reader.records() {
        let Ok(record) = record_res else {
            failed_rows += 1;
            continue;
        };
        total_rows += 1;

        let raw_phone = record.get(phone_col).map(str::trim).unwrap_or("");
        let Some(phone) = australian_mobile::to_e164(raw_phone) else {
            failed_rows += 1;
            continue;
        };

        let raw_consented = record.get(consented_col).map(str::trim).unwrap_or("");
        let consented_at = match parse_klaviyo_timestamp(raw_consented) {
            Some(ts) => ts,
            None if raw_consented.is_empty() => continue,
            None => {
                failed_rows += 1;
                continue;
            }
        };

        if let Some(col) = consent_status_col {
            let status = record.get(col).map(str::trim).unwrap_or("");
            if !status.is_empty() && !CONSENTED_VALUES.contains(&status.to_ascii_uppercase().as_str()) {
                continue;
            }
        }

        if Subscriber::query()
            .filter(Subscriber::phone.eq(&phone))
            .exists()
            .await?
        {
            continue;
        }

        let first_name = first_name_col
            .and_then(|c| record.get(c))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(60).collect::<String>());

        let postcode = postcode_col
            .and_then(|c| record.get(c))
            .map(str::trim)
            .filter(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_owned);

        create!(Subscriber {
            first_name,
            phone,
            postcode,
            consented_at,
            consent_source: "klaviyo import",
            consent_wording: Subscriber::KLAVIYO_CONSENT_WORDING,
        })
        .await?;

        imported_rows += 1;
    }

    let mut summary = format!(
        "Checked {total_rows} rows from Klaviyo ({imported_rows} imported). People without SMS consent, and anyone already on the list, were skipped."
    );
    if failed_rows > 0 {
        let noun = if failed_rows == 1 { "row" } else { "rows" };
        summary.push_str(&format!(" {failed_rows} {noun} couldn’t be imported."));
    }

    inertia::flash("toast", summary)?;

    Ok(Redirect::to("/admin/subscribers"))
}

fn find_column(map: &HashMap<String, usize>, candidates: &[&str]) -> Option<usize> {
    candidates.iter().find_map(|c| map.get(*c).copied())
}

fn parse_klaviyo_timestamp(raw: &str) -> Option<Timestamp> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(ts) = trimmed.parse::<Timestamp>() {
        return Some(ts);
    }

    let normalized = trimmed.replace(' ', "T");
    if let Ok(dt) = DateTime::strptime("%Y-%m-%dT%H:%M:%S", &normalized)
        .or_else(|_| DateTime::strptime("%Y-%m-%dT%H:%M", &normalized))
    {
        return dt.in_tz("UTC").ok().map(|z| z.timestamp());
    }

    if let Ok(date) = trimmed.parse::<laravel::time::civil::Date>() {
        return date.at(0, 0, 0, 0).in_tz("UTC").ok().map(|z| z.timestamp());
    }

    None
}

fn format_melbourne(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%-d %b %Y, %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%-d %b %Y, %-I:%M%P"))
}

fn format_melbourne_date(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%-d %b %Y"))
        .unwrap_or_else(|_| ts.format("%-d %b %Y"))
}

fn format_melbourne_csv(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%Y-%m-%d %H:%M:%S %Z"))
        .unwrap_or_else(|_| ts.format("%Y-%m-%d %H:%M:%S UTC"))
}
