use laravel::http::{Download, Response};
use laravel::prelude::*;

use crate::models::Subscriber;
use crate::support::melbourne;
use crate::support::spreadsheet::SpreadsheetCell;

pub async fn show() -> laravel::Result<Response> {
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
        let consented_at = melbourne::csv(sub.consented_at);
        let unsubscribed_at = sub.unsubscribed_at.map(melbourne::csv).unwrap_or_default();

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

    let date_str = melbourne::today_iso();

    Ok(Download::new(format!("subscribers-{date_str}.csv"), csv)
        .content_type("text/csv; charset=utf-8")
        .into_response())
}
