use laravel::http::client;
use laravel::time::ToSpan;
use serde::Deserialize;

use crate::config::services::TurnstileConfig;
use crate::support::errors::TURNSTILE_FAILED_MESSAGE;

#[derive(Deserialize)]
struct TurnstileResponse {
    #[serde(default)]
    success: bool,
    #[serde(default, rename = "error-codes")]
    error_codes: Vec<String>,
}

pub struct Turnstile;

impl Turnstile {
    pub const VERIFY_URL: &'static str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";
    pub const FIELD: &'static str = "cf-turnstile-response";
    pub const FAILED_MESSAGE: &'static str = TURNSTILE_FAILED_MESSAGE;

    pub fn is_enabled() -> bool {
        laravel::config().section::<TurnstileConfig>().is_enabled()
    }

    pub async fn secret_is_rejected() -> bool {
        let secret = laravel::config()
            .section::<TurnstileConfig>()
            .secret_key
            .clone()
            .unwrap_or_default();

        let Ok(response) = client::post(Self::VERIFY_URL)
            .timeout(5.seconds())
            .form([("secret", secret.as_str()), ("response", "preflight-probe")])
            .await
        else {
            return false;
        };

        let Ok(parsed) = response.json::<TurnstileResponse>() else {
            return false;
        };

        parsed.error_codes.iter().any(|code| code == "invalid-input-secret")
    }

    pub async fn passes(token: Option<&str>, ip: Option<&str>) -> bool {
        if !Self::is_enabled() {
            return true;
        }

        let Some(token) = token.filter(|t| !t.is_empty() && t.len() <= 2048) else {
            return false;
        };

        let secret = laravel::config()
            .section::<TurnstileConfig>()
            .secret_key
            .clone()
            .unwrap_or_default();

        let mut form = vec![("secret", secret.as_str()), ("response", token)];
        if let Some(remote_ip) = ip.filter(|s| !s.is_empty()) {
            form.push(("remoteip", remote_ip));
        }

        let response = match client::post(Self::VERIFY_URL).timeout(5.seconds()).form(&form).await {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!(error = %err, "Turnstile couldn't be reached, so the bot check was skipped.");
                return true;
            }
        };

        if response.server_error() {
            tracing::warn!(status = %response.status(), "Turnstile had an error, so the bot check was skipped.");
            return true;
        }

        response
            .json::<TurnstileResponse>()
            .map(|body| body.success)
            .unwrap_or(false)
    }
}
