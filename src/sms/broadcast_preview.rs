use serde::Serialize;

use crate::config::services::TwilioConfig;
use crate::models::SmsBroadcast;
use crate::sms::quiet_hours::QuietHours;
use crate::sms::text::SmsText;
use crate::support::money;

#[derive(Clone, Debug, Serialize)]
pub struct BroadcastPreview {
    #[serde(skip)]
    pub text: SmsText,
    pub recipients: u64,
    pub segments: usize,
    pub character_count: usize,
    pub is_gsm: bool,
    pub estimated_cost_cents: i32,
}

impl BroadcastPreview {
    pub fn new(text: SmsText, recipients: u64) -> Self {
        let segments = text.segments();
        let character_count = text.length();
        let is_gsm = text.is_gsm();
        let segment_cost = laravel::config().section::<TwilioConfig>().segment_cost_cents;
        let estimated_cost_cents = (recipients as i64)
            .saturating_mul(segments as i64)
            .saturating_mul(i64::from(segment_cost))
            .min(i64::from(i32::MAX)) as i32;

        Self {
            text,
            recipients,
            segments,
            character_count,
            is_gsm,
            estimated_cost_cents,
        }
    }

    pub async fn of(broadcast: &SmsBroadcast) -> laravel::Result<Self> {
        let recipients = broadcast.recipients().count().await?;
        Ok(Self::new(broadcast.text(), recipients))
    }

    /// Estimated cost in AUD cents based on Twilio's per-segment rate.
    pub fn estimated_cost(&self) -> i32 {
        self.estimated_cost_cents
    }

    /// "162 characters, so 2 texts each"
    pub fn length(&self) -> String {
        format!(
            "{} characters, so {} each",
            format_with_commas(self.text.length() as u64),
            self.texts()
        )
    }

    /// "3 subscribers, about $0.48"
    pub fn reach(&self) -> String {
        format!("{}, about {}", self.subscribers(), money::format(self.estimated_cost()))
    }

    /// "It goes to 2 subscribers as 1 text each, about $0.16."
    pub fn confirmation(&self) -> String {
        format!(
            "It goes to {} as {} each, about {}.",
            self.subscribers(),
            self.texts(),
            money::format(self.estimated_cost())
        )
    }

    /// Why the text holds fewer characters than usual, if it does.
    pub fn alphabet_warning(&self) -> Option<String> {
        let characters = self.text.characters_outside_alphabet();
        if characters.is_empty() {
            return None;
        }

        let verb = if characters.len() == 1 { "isn’t" } else { "aren’t" };

        Some(format!(
            "{} {verb} in the standard text alphabet, so each text holds 70 characters instead of 160.",
            characters.join(" ")
        ))
    }

    pub fn quiet_hours_warning(&self) -> Option<&'static str> {
        if QuietHours::contains(laravel::now().timestamp()) {
            Some("It is currently quiet hours (8pm to 8am Melbourne).")
        } else {
            None
        }
    }

    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(warning) = self.alphabet_warning() {
            out.push(warning);
        }
        if let Some(warning) = self.quiet_hours_warning() {
            out.push(warning.to_owned());
        }
        out
    }

    fn texts(&self) -> String {
        let segments = self.text.segments();
        let noun = if segments == 1 { "text" } else { "texts" };
        format!("{segments} {noun}")
    }

    fn subscribers(&self) -> String {
        let noun = if self.recipients == 1 {
            "subscriber"
        } else {
            "subscribers"
        };
        format!("{} {noun}", format_with_commas(self.recipients))
    }
}

fn format_with_commas(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);

    for (index, ch) in digits.chars().enumerate() {
        let remaining = digits.len() - index;
        if index > 0 && remaining.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }

    out
}
