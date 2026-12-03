use async_trait::async_trait;
use laravel::config::Config;
use laravel::http::client;
use laravel::time::ToSpan;
use serde::Deserialize;

use crate::config::services::TwilioConfig;
use crate::config::shop::ShopConfig;
use crate::services::sms_gateway::{SentSms, SmsGateway};
use crate::support::errors::DomainError;

pub const TWILIO_API_BASE: &str = "https://api.twilio.com/2010-04-01";

fn twilio_api_base() -> String {
    std::env::var("TWILIO_API_BASE")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| TWILIO_API_BASE.to_owned())
}

#[derive(Clone, Debug)]
pub struct TwilioSmsGateway {
    sid: String,
    token: String,
    from: String,
    status_callback_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TwilioMessageResponse {
    sid: String,
    #[serde(default)]
    num_segments: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct TwilioErrorResponse {
    code: Option<i32>,
    message: Option<String>,
}

impl TwilioSmsGateway {
    pub fn new(
        sid: impl Into<String>,
        token: impl Into<String>,
        from: impl Into<String>,
        status_callback_url: Option<String>,
    ) -> Self {
        Self {
            sid: sid.into(),
            token: token.into(),
            from: from.into(),
            status_callback_url,
        }
    }

    pub fn from_config(config: &Config) -> Self {
        let twilio = config.section::<TwilioConfig>();
        let shop = config.section::<ShopConfig>();

        let status_callback_url = twilio
            .status_callback_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| Some(format!("{}/api/webhooks/twilio/status", shop.canonical_url())));

        Self {
            sid: twilio.sid().unwrap_or_default().to_owned(),
            token: twilio.token().unwrap_or_default().to_owned(),
            from: twilio.from().unwrap_or_default().to_owned(),
            status_callback_url,
        }
    }

    fn parse_segments(value: &serde_json::Value) -> i16 {
        if let Some(n) = value.as_i64() {
            return n.clamp(1, i64::from(i16::MAX)) as i16;
        }
        if let Some(s) = value.as_str()
            && let Ok(n) = s.trim().parse::<i16>()
        {
            return n.max(1);
        }
        1
    }
}

#[async_trait]
impl SmsGateway for TwilioSmsGateway {
    async fn send(&self, to: &str, body: &str) -> laravel::Result<SentSms> {
        if self.sid.is_empty() || self.token.is_empty() || self.from.is_empty() {
            return Err(DomainError::SmsNotSent {
                message: "Twilio credentials are not configured.".to_owned(),
                error_code: None,
            }
            .into());
        }

        let url = format!("{}/Accounts/{}/Messages.json", twilio_api_base(), self.sid);

        let mut form: Vec<(&str, &str)> = vec![("To", to), ("From", &self.from), ("Body", body)];
        if let Some(callback) = self.status_callback_url.as_deref().filter(|s| !s.is_empty()) {
            form.push(("StatusCallback", callback));
        }

        let response = match client::post(&url)
            .basic_auth(&self.sid, &self.token)
            .timeout(20.seconds())
            .form(&form)
            .await
        {
            Ok(response) => response,
            Err(error) => {
                return Err(DomainError::SmsNotSent {
                    message: format!("Couldn’t reach Twilio: {error}"),
                    error_code: None,
                }
                .into());
            }
        };

        if !response.successful() {
            let status_code = response.status().as_u16();
            let parsed = response.json::<TwilioErrorResponse>().ok();
            let error_code = parsed.as_ref().and_then(|err| err.code);
            let message = parsed
                .and_then(|err| err.message)
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| format!("Twilio returned HTTP {status_code}"));

            return Err(DomainError::SmsNotSent { message, error_code }.into());
        }

        let parsed: TwilioMessageResponse = response.json().map_err(|error| DomainError::SmsNotSent {
            message: format!("Invalid Twilio response: {error}"),
            error_code: None,
        })?;

        Ok(SentSms {
            sid: parsed.sid,
            segments: Self::parse_segments(&parsed.num_segments),
        })
    }
}
