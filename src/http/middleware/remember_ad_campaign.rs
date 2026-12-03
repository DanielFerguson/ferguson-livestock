use laravel::cookie::{Cookie, SameSite};
use laravel::http::{Method, Next, Request, Response, middleware};
use laravel::time::ToSpan;

use crate::support::ad_campaign::AdCampaign;

#[laravel::query]
struct UtmQuery {
    utm_source: Option<String>,
    utm_medium: Option<String>,
    utm_campaign: Option<String>,
}

#[middleware]
pub async fn remember_ad_campaign(request: Request, next: Next) -> Response {
    let campaign = if *request.method() == Method::GET {
        request.query::<UtmQuery>().await.ok().and_then(|q| {
            AdCampaign::from_tags(
                q.utm_source.as_deref(),
                q.utm_medium.as_deref(),
                q.utm_campaign.as_deref(),
            )
        })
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

    response
}
