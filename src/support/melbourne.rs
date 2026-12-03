use laravel::prelude::*;
use laravel::time::{Timestamp, ZonedDateTime, civil::DateTime};

use crate::config::shop;

pub fn now() -> ZonedDateTime {
    let now = laravel::now();
    now.in_tz(shop::TIMEZONE).unwrap_or(now)
}

pub fn current_year() -> i16 {
    now().year()
}

pub fn today_iso() -> String {
    now().date().format("%Y-%m-%d")
}

pub fn format(ts: Timestamp, pattern: &str) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format(pattern))
        .unwrap_or_else(|_| ts.format(pattern))
}

pub fn datetime(ts: Timestamp) -> String {
    format(ts, "%a %-d %b, %-I:%M%P")
}

pub fn datetime_with_seconds(ts: Timestamp) -> String {
    format(ts, "%a %-d %b, %-I:%M:%S%P")
}

pub fn datetime_with_year(ts: Timestamp) -> String {
    format(ts, "%a %-d %b %Y, %-I:%M%P")
}

pub fn datetime_with_tz(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b %Y, %-I:%M%P %Z"))
        .unwrap_or_else(|_| ts.format("%a %-d %b %Y, %-I:%M%P"))
}

pub fn date_and_time(ts: Timestamp) -> String {
    format(ts, "%-d %b %Y, %-I:%M%P")
}

pub fn time_and_date(ts: Timestamp) -> String {
    format(ts, "%-I:%M%P %a %-d %b")
}

pub fn long_datetime(ts: Timestamp) -> String {
    format(ts, "%A %-d %B at %-I:%M%P")
}

pub fn time(ts: Timestamp) -> String {
    format(ts, "%-I:%M%P")
}

pub fn date(ts: Timestamp) -> String {
    format(ts, "%-d %b %Y")
}

pub fn long_date(ts: Timestamp) -> String {
    format(ts, "%-d %B %Y")
}

pub fn iso_date(ts: Timestamp) -> String {
    format(ts, "%Y-%m-%d")
}

pub fn input(ts: Timestamp) -> String {
    format(ts, "%Y-%m-%dT%H:%M")
}

pub fn csv(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%Y-%m-%d %H:%M:%S %Z"))
        .unwrap_or_else(|_| ts.format("%Y-%m-%d %H:%M:%S UTC"))
}

pub fn parse_datetime(raw: &str) -> Option<Timestamp> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(ts) = trimmed.parse::<Timestamp>() {
        return Some(ts);
    }

    let normalized = trimmed.replace(' ', "T");
    let dt = DateTime::strptime("%Y-%m-%dT%H:%M", &normalized)
        .or_else(|_| DateTime::strptime("%Y-%m-%dT%H:%M:%S", &normalized))
        .ok()?;

    dt.in_tz(shop::TIMEZONE).ok().map(|z| z.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_timestamps_in_melbourne_timezone() {
        // 2026-11-14 09:05:07 AEDT (+11:00) == 2026-11-13T22:05:07Z
        let ts: Timestamp = "2026-11-13T22:05:07Z".parse().unwrap();

        assert_eq!(datetime(ts), "Sat 14 Nov, 9:05am");
        assert_eq!(datetime_with_seconds(ts), "Sat 14 Nov, 9:05:07am");
        assert_eq!(datetime_with_year(ts), "Sat 14 Nov 2026, 9:05am");
        assert_eq!(datetime_with_tz(ts), "Sat 14 Nov 2026, 9:05am AEDT");
        assert_eq!(date_and_time(ts), "14 Nov 2026, 9:05am");
        assert_eq!(time_and_date(ts), "9:05am Sat 14 Nov");
        assert_eq!(long_datetime(ts), "Saturday 14 November at 9:05am");
        assert_eq!(time(ts), "9:05am");
        assert_eq!(date(ts), "14 Nov 2026");
        assert_eq!(long_date(ts), "14 November 2026");
        assert_eq!(iso_date(ts), "2026-11-14");
        assert_eq!(input(ts), "2026-11-14T09:05");
        assert_eq!(csv(ts), "2026-11-14 09:05:07 AEDT");
    }

    #[test]
    fn parses_local_and_offset_datetimes() {
        let expected: Timestamp = "2026-11-13T22:05:00Z".parse().unwrap();

        assert_eq!(parse_datetime("2026-11-14T09:05"), Some(expected));
        assert_eq!(parse_datetime("2026-11-14 09:05:00"), Some(expected));
        assert_eq!(parse_datetime("2026-11-13T22:05:00Z"), Some(expected));
        assert_eq!(parse_datetime("   "), None);
        assert_eq!(parse_datetime("not-a-date"), None);
    }
}
