use laravel::config::Section;

use crate::services::stripe_gateway::STRIPE_API_BASE;
use crate::services::twilio_gateway::TWILIO_API_BASE;

#[derive(Debug, Clone, Section)]
pub struct StripeConfig {
    #[env("STRIPE_KEY")]
    pub key: Option<String>,

    #[env("STRIPE_SECRET")]
    pub secret: Option<String>,

    #[env("STRIPE_WEBHOOK_SECRET")]
    pub webhook_secret: Option<String>,

    #[env("STRIPE_API_BASE", default = "https://api.stripe.com/v1")]
    pub api_base: String,
}

impl StripeConfig {
    pub fn is_configured(&self) -> bool {
        self.secret.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    pub fn is_live_key(&self) -> bool {
        self.secret.as_deref().is_some_and(|s| s.starts_with("sk_live_"))
    }

    pub fn api_base(&self) -> &str {
        let trimmed = self.api_base.trim().trim_end_matches('/');
        if trimmed.is_empty() { STRIPE_API_BASE } else { trimmed }
    }
}

#[derive(Debug, Clone, Section)]
pub struct TwilioConfig {
    #[env("TWILIO_ACCOUNT_SID")]
    pub account_sid: Option<String>,

    #[env("TWILIO_AUTH_TOKEN")]
    pub auth_token: Option<String>,

    #[env("TWILIO_FROM_NUMBER")]
    pub from_number: Option<String>,

    #[env("TWILIO_SEGMENT_COST", default = 8)]
    pub segment_cost_cents: i32,

    #[env("TWILIO_CONFIRMATIONS_PER_DAY", default = 100)]
    pub confirmations_per_day: u32,

    #[env("TWILIO_STATUS_CALLBACK_URL")]
    pub status_callback_url: Option<String>,

    #[env("TWILIO_API_BASE", default = "https://api.twilio.com/2010-04-01")]
    pub api_base: String,
}

impl TwilioConfig {
    pub fn is_configured(&self) -> bool {
        self.account_sid.as_deref().is_some_and(|s| !s.trim().is_empty())
            && self.auth_token.as_deref().is_some_and(|s| !s.trim().is_empty())
            && self.from_number.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    pub fn sid(&self) -> Option<&str> {
        self.account_sid.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    pub fn token(&self) -> Option<&str> {
        self.auth_token.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    pub fn from(&self) -> Option<&str> {
        self.from_number.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    pub fn api_base(&self) -> &str {
        let trimmed = self.api_base.trim().trim_end_matches('/');
        if trimmed.is_empty() { TWILIO_API_BASE } else { trimmed }
    }
}

#[derive(Debug, Clone, Section)]
pub struct VapidConfig {
    #[env("VAPID_PUBLIC_KEY")]
    pub public_key: Option<String>,

    #[env("VAPID_PRIVATE_KEY")]
    pub private_key: Option<String>,

    #[env("VAPID_SUBJECT")]
    pub subject: Option<String>,
}

impl VapidConfig {
    pub fn is_configured(&self) -> bool {
        self.public_key.as_deref().is_some_and(|s| !s.trim().is_empty())
            && self.private_key.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    pub fn effective_subject(&self) -> String {
        self.subject
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("mailto:{}", crate::config::shop::EMAIL))
    }
}

#[derive(Debug, Clone, Section)]
pub struct TurnstileConfig {
    #[env("TURNSTILE_SITE_KEY")]
    pub site_key: Option<String>,

    #[env("TURNSTILE_SECRET_KEY")]
    pub secret_key: Option<String>,
}

impl TurnstileConfig {
    pub fn is_enabled(&self) -> bool {
        self.site_key.as_deref().is_some_and(|s| !s.trim().is_empty())
            && self.secret_key.as_deref().is_some_and(|s| !s.trim().is_empty())
    }
}

#[derive(Debug, Clone, Section)]
pub struct MetaConfig {
    #[env("META_PIXEL_ID")]
    pub pixel_id: Option<String>,

    #[env("META_CONVERSIONS_API_TOKEN")]
    pub conversions_api_token: Option<String>,

    #[env("META_TEST_EVENT_CODE")]
    pub test_event_code: Option<String>,

    #[env("META_GRAPH_API_VERSION", default = "v26.0")]
    pub graph_api_version: String,
}

impl MetaConfig {
    pub fn pixel_enabled(&self) -> bool {
        self.pixel_id.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    pub fn capi_enabled(&self) -> bool {
        self.pixel_enabled()
            && self
                .conversions_api_token
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn access_token(&self) -> Option<&str> {
        self.conversions_api_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Section)]
pub struct ResendConfig {
    #[env("RESEND_API_KEY")]
    pub api_key: Option<String>,
}

impl ResendConfig {
    pub fn is_configured(&self) -> bool {
        self.api_key.as_deref().is_some_and(|s| !s.trim().is_empty())
    }
}

#[derive(Debug, Clone, Section)]
pub struct McpConfig {
    #[env("MCP_ENABLED", default = true)]
    pub enabled: bool,

    #[env("MCP_RATE_LIMIT", default = 120)]
    pub rate_limit: u32,
}
