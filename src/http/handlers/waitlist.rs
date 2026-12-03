use laravel::http::{Redirect, Request};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::ToSpan;
use laravel::validation::{
    Field, InvalidInput, Rule, RuleError, Rules, ValidatesRequest, ValidationError, ValidationRule,
};

use crate::config::shop;
use crate::http::handlers::pages;
use crate::jobs::send_meta_event::SendMetaEvent;
use crate::models::Subscriber;
use crate::support::ad_campaign::AdCampaign;
use crate::support::australian_mobile;
use crate::support::meta::{MetaConversions, MetaEvents, MetaVisitor};
use crate::support::turnstile::Turnstile;
use crate::workflows::SignUpConfirmationWorkflow;

struct AustralianMobileRule;

impl ValidationRule for AustralianMobileRule {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(|v| v.as_str()) {
            Some(value) if australian_mobile::to_e164(value).is_some() => Ok(()),
            _ => Err(field
                .reject("Please enter an Australian mobile number, like 0412 345 678. We send drop alerts by text.")),
        }
    }
}

struct TurnstileRule {
    ip: String,
}

impl ValidationRule for TurnstileRule {
    fn implicit(&self) -> bool {
        true
    }

    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        if !Turnstile::is_enabled() {
            return Ok(());
        }

        let token = field.value.and_then(|v| v.as_str()).map(str::trim);
        if token.is_none_or(str::is_empty) {
            return Err(field.reject(Turnstile::FAILED_MESSAGE));
        }

        if Turnstile::passes(token, Some(&self.ip)).await {
            Ok(())
        } else {
            Err(field.reject(Turnstile::FAILED_MESSAGE))
        }
    }
}

#[laravel::input]
pub struct JoinWaitlistInput {
    #[validate(
        required.message("Please tell us your first name."),
        max_length(60).message("Please keep your first name under 60 characters."),
    )]
    pub first_name: String,

    #[validate(
        required.message("Please enter your mobile number so we can text you."),
        AustralianMobileRule,
    )]
    pub phone: String,

    #[validate(
        required.message("Please enter your four-digit postcode."),
        digits(4).message("Please enter your four-digit postcode."),
    )]
    pub postcode: String,

    #[serde(default)]
    #[validate(accepted.message("Please tick the box so we can text you when the next drop opens."))]
    pub sms_consent: bool,

    pub website: Option<String>,

    #[serde(rename = "cf-turnstile-response")]
    pub cf_turnstile_response: Option<String>,
}

impl ValidatesRequest for JoinWaitlistInput {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        if Turnstile::is_enabled() {
            let ip = request.ip().to_string();
            Ok(rules.field(Turnstile::FIELD, [Rule::custom(TurnstileRule { ip })]))
        } else {
            Ok(rules)
        }
    }
}

pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let rate_key = format!("waitlist:{}", request.ip());
    if rate_limit::attempt(&rate_key, Limit::per(5, 10.minutes()))
        .await?
        .is_err()
    {
        let errors = InvalidInput::new().for_form("waitlist").with(
            "first_name",
            format!(
                "You’ve tried a few times in a row. Please wait a few minutes and try again, or call us on {}.",
                shop::PHONE_DISPLAY
            ),
        );
        return Ok(Redirect::to(waitlist_form_url(&request))
            .with_errors(errors)
            .with_input(&request));
    }

    let form = match request.validate::<JoinWaitlistInput>().await {
        Ok(form) => form,
        Err(ValidationError::Invalid(errors)) => {
            return Ok(Redirect::to(waitlist_form_url(&request))
                .with_errors(errors.for_form("waitlist"))
                .with_input(&request));
        }
        Err(ValidationError::Failed(error)) => return Err(error),
    };

    if form.website.as_deref().is_some_and(|value| !value.trim().is_empty()) {
        return Ok(redirect!(pages::thank_you));
    }

    let mobile = australian_mobile::to_e164(&form.phone).ok_or_else(|| {
        InvalidInput::new().for_form("waitlist").with(
            "phone",
            "Please enter an Australian mobile number, like 0412 345 678. We send drop alerts by text.",
        )
    })?;

    let first_name = form.first_name.trim().to_owned();
    let is_new = !Subscriber::query()
        .filter(Subscriber::phone.eq(&mobile))
        .exists()
        .await?;

    let campaign = request
        .cookie(AdCampaign::COOKIE)
        .as_deref()
        .and_then(AdCampaign::from_cookie_value);
    let ip = request.ip().to_string();

    let subscriber =
        Subscriber::record_sign_up(&first_name, &mobile, &form.postcode, Some(&ip), campaign.as_ref()).await?;

    let lead_event_id = uuid::Uuid::new_v4().to_string();
    let page_url = waitlist_page_url(&request);

    if subscriber.is_subscribed() && MetaConversions::is_enabled() {
        let visitor = MetaVisitor::from_request(&request);
        let event = MetaEvents::lead(&subscriber, &visitor, &lead_event_id, &page_url);
        SendMetaEvent { event }.dispatch().await?;
    }

    let confirmation_coming = SignUpConfirmationWorkflow::queue_for(&subscriber, is_new).await?;

    let mut redirect = redirect!(pages::thank_you)
        .with("waitlist.first_name", &first_name)
        .with("waitlist.confirmation_coming", confirmation_coming);

    if subscriber.is_subscribed() {
        redirect = redirect.with("waitlist.lead_event_id", lead_event_id);
    }

    Ok(redirect)
}

fn waitlist_form_url(request: &Request) -> String {
    let base = same_host_previous_url(request).unwrap_or_else(|| format!("{}/", request.origin()));
    let trimmed = base.split('#').next().unwrap_or(&base);

    let has_path = url::Url::parse(trimmed)
        .ok()
        .is_some_and(|parsed| !parsed.path().is_empty());

    if has_path {
        format!("{trimmed}#waitlist")
    } else {
        format!("{trimmed}/#waitlist")
    }
}

fn waitlist_page_url(request: &Request) -> String {
    let origin = request.origin();
    let Some(referer) = request.header("referer") else {
        return format!("{origin}/");
    };

    let Ok(parsed) = url::Url::parse(referer) else {
        return format!("{origin}/");
    };

    if parsed.host_str() != Some(request.host().as_str()) {
        return format!("{origin}/");
    }

    let path = parsed.path();
    if path.is_empty() || path == "/" {
        format!("{origin}/")
    } else {
        format!("{origin}{path}")
    }
}

fn same_host_previous_url(request: &Request) -> Option<String> {
    let candidate = request
        .header("referer")
        .map(str::to_owned)
        .or_else(|| request.session().ok().and_then(|s| s.previous_url()))?;

    let parsed = url::Url::parse(&candidate).ok()?;
    if parsed.host_str() != Some(request.host().as_str()) {
        return None;
    }

    Some(candidate)
}
