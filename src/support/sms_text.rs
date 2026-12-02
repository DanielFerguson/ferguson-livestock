use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan, ZonedDateTime};

use crate::config::shop;

const GSM_ALPHABET: &str = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";
const GSM_EXTENSION: &str = "^{}\\[~]|€\u{000C}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmsText {
    pub text: String,
}

impl SmsText {
    pub const SENDER: &'static str = "Ferguson Livestock: ";
    pub const OPT_OUT: &'static str = "\nReply STOP to opt out";

    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    pub fn for_broadcast(body: &str) -> Self {
        Self::new(format!("{}{}{}", Self::SENDER, Self::tidy(body), Self::OPT_OUT))
    }

    pub fn tidy(body: &str) -> String {
        let mut out = String::with_capacity(body.len());
        let mut chars = body.chars().peekable();

        while let Some(ch) = chars.next() {
            match ch {
                '\r' if chars.peek() == Some(&'\n') => {
                    chars.next();
                    out.push('\n');
                }
                '‘' | '’' | '‚' | '′' => out.push('\''),
                '“' | '”' | '„' | '″' => out.push('"'),
                '–' | '—' => out.push('-'),
                '…' => out.push_str("..."),
                '\u{00A0}' => out.push(' '),
                other => out.push(other),
            }
        }

        out.trim().to_owned()
    }

    pub fn characters_outside_alphabet(&self) -> Vec<String> {
        let mut seen = Vec::new();

        for ch in self.text.chars() {
            if !GSM_ALPHABET.contains(ch) && !GSM_EXTENSION.contains(ch) {
                let s = ch.to_string();
                if !seen.contains(&s) {
                    seen.push(s);
                }
            }
        }

        seen
    }

    pub fn is_gsm(&self) -> bool {
        self.characters_outside_alphabet().is_empty()
    }

    pub fn length(&self) -> usize {
        if !self.is_gsm() {
            return self.text.encode_utf16().count();
        }

        self.text
            .chars()
            .map(|ch| if GSM_EXTENSION.contains(ch) { 2 } else { 1 })
            .sum()
    }

    pub fn segments(&self) -> usize {
        let (single, per_part) = if self.is_gsm() { (160, 153) } else { (70, 67) };
        let length = self.length();

        if length <= single { 1 } else { length.div_ceil(per_part) }
    }
}

pub struct QuietHours;

impl QuietHours {
    pub const STARTS_AT_HOUR: i8 = 20;
    pub const ENDS_AT_HOUR: i8 = 8;

    pub fn contains(moment: Timestamp) -> bool {
        let Ok(melbourne) = moment.in_tz(shop::TIMEZONE) else {
            return false;
        };

        let hour = melbourne.hour();
        !(Self::ENDS_AT_HOUR..Self::STARTS_AT_HOUR).contains(&hour)
    }

    pub fn next_sending_time(moment: Timestamp) -> laravel::Result<Timestamp> {
        if !Self::contains(moment) {
            return Ok(moment);
        }

        let melbourne = moment.in_tz(shop::TIMEZONE)?;
        let target_date = if melbourne.hour() >= Self::STARTS_AT_HOUR {
            melbourne.date().plus(1.day())
        } else {
            melbourne.date()
        };

        let morning: ZonedDateTime = target_date.at(Self::ENDS_AT_HOUR, 0, 0, 0).in_tz(shop::TIMEZONE)?;

        Ok(morning.timestamp())
    }
}

pub struct OptInKeywords;

impl OptInKeywords {
    const KEYWORDS: &'static [&'static str] = &["start", "unstop"];

    pub fn matches(reply: &str) -> bool {
        let words = normalize_words(reply, false);
        Self::KEYWORDS.contains(&words.as_str())
    }
}

pub struct OptOutKeywords;

impl OptOutKeywords {
    const KEYWORDS: &'static [&'static str] = &[
        "stop",
        "stopall",
        "stop all",
        "unsubscribe",
        "cancel",
        "end",
        "quit",
        "optout",
        "opt out",
        "revoke",
    ];

    const PHRASES: &'static [&'static str] = &[
        "stop",
        "unsubscribe",
        "remove me",
        "no more",
        "opt out",
        "optout",
        "take me off",
        "dont text",
        "do not text",
    ];

    const NOT_STOPPING: &'static [&'static str] = &["dont stop", "do not stop", "never stop", "stop by"];

    const SHORT_REPLY_WORDS: usize = 6;

    pub fn matches(reply: &str) -> bool {
        let words = normalize_words(reply, true);

        if Self::KEYWORDS.contains(&words.as_str()) {
            return true;
        }

        let word_count = words.split_whitespace().count();

        if word_count > Self::SHORT_REPLY_WORDS || contains_any_phrase(&words, Self::NOT_STOPPING) {
            return false;
        }

        contains_any_phrase(&words, Self::PHRASES)
    }
}

pub struct TwilioErrors;

impl TwilioErrors {
    pub fn explain(code: Option<i32>) -> Option<String> {
        let code = code?;

        let text = match code {
            21211 => "Not a valid number",
            21610 => "They replied STOP to Twilio",
            21614 => "Not a mobile number",
            30003 => "Phone off or out of range",
            30005 => "Number no longer in use",
            30006 => "Can’t receive texts",
            30007 => "Blocked by their phone company as spam",
            30008 => "Unknown problem at their phone company",
            _ => return Some(format!("Twilio error {code}")),
        };

        Some(text.to_owned())
    }
}

fn normalize_words(reply: &str, strip_apostrophes: bool) -> String {
    let lower = reply.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut prev_space = true;

    for ch in lower.chars() {
        if strip_apostrophes && matches!(ch, '\'' | '’') {
            continue;
        }

        if ch.is_ascii_alphabetic() {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }

    out.trim().to_owned()
}

fn contains_any_phrase(words: &str, phrases: &[&str]) -> bool {
    let padded = format!(" {words} ");

    phrases.iter().any(|phrase| padded.contains(&format!(" {phrase} ")))
}
