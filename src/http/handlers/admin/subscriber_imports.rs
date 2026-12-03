use std::collections::HashMap;

use laravel::http::{Redirect, UploadedFile};
use laravel::inertia;
use laravel::model::create;
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use laravel::validation::invalid;

use crate::http::handlers::admin::subscribers;
use crate::models::Subscriber;
use crate::support::australian_mobile;

#[laravel::input]
#[validate(authenticated)]
pub struct ImportSubscribersRequest {
    #[validate(required, extensions("csv"), max_kilobytes(5120))]
    pub file: UploadedFile,
}

pub async fn store(Valid(input): Valid<ImportSubscribersRequest>) -> laravel::Result<Redirect> {
    let bytes = input.file.bytes().await?;
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes.as_slice());

    let headers = match reader.headers() {
        Ok(headers) => headers.clone(),
        Err(_) => invalid!(file => "Could not read the CSV header row."),
    };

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

    Ok(redirect!(subscribers::index))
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
