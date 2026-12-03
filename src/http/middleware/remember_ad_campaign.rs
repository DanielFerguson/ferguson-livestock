use laravel::cookie::{Cookie, SameSite};
use laravel::http::{Method, Middleware, Next, Request, Response};
use laravel::time::ToSpan;

use crate::support::ad_campaign::AdCampaign;

#[derive(Debug, Clone, Copy, Default)]
pub struct RememberAdCampaign;

impl Middleware for RememberAdCampaign {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let campaign = if *request.method() == Method::GET {
            campaign_from_query(&request)
        } else {
            None
        };
        let is_secure = request.is_secure();

        let mut response = next.run(request).await;

        if let Some(campaign) = campaign {
            let cookie = Cookie::new(AdCampaign::COOKIE, campaign.cookie_value())
                .max_age(AdCampaign::DAYS.days())
                .path("/")
                .secure(is_secure)
                .http_only(true)
                .same_site(SameSite::Lax);

            response = response.with_cookie(cookie);
        }

        Ok(response)
    }
}

fn campaign_from_query(request: &Request) -> Option<AdCampaign> {
    let query = request.uri().query()?;
    let mut source = None;
    let mut medium = None;
    let mut campaign = None;

    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "utm_source" => source = Some(value.into_owned()),
            "utm_medium" => medium = Some(value.into_owned()),
            "utm_campaign" => campaign = Some(value.into_owned()),
            _ => {}
        }
    }

    AdCampaign::from_tags(source.as_deref(), medium.as_deref(), campaign.as_deref())
}
