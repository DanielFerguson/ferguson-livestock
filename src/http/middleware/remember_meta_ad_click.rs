use laravel::cookie::{Cookie, SameSite};
use laravel::http::{Method, Middleware, Next, Request, Response};
use laravel::time::ToSpan;

use crate::config::services::MetaConfig;
use crate::support::meta::MetaVisitor;

#[derive(Debug, Clone, Copy, Default)]
pub struct RememberMetaAdClick;

const DAYS: i64 = 90;

impl Middleware for RememberMetaAdClick {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let is_get = *request.method() == Method::GET;
        let click_id = is_get
            .then(|| query_param(&request, "fbclid"))
            .flatten()
            .filter(|id| is_valid_click_id(id));
        let pixel_enabled = laravel::config().section::<MetaConfig>().pixel_enabled();
        let current = request.cookie(MetaVisitor::CLICK_COOKIE);
        let host = request.host();
        let is_secure = request.is_secure();

        let mut response = next.run(request).await;

        let Some(click_id) = click_id else {
            return Ok(response);
        };

        if !pixel_enabled {
            return Ok(response);
        }

        if current
            .as_deref()
            .is_some_and(|existing| existing.ends_with(&format!(".{click_id}")))
        {
            return Ok(response);
        }

        let timestamp_ms = laravel::now().timestamp().as_millisecond();
        let value = format!("fb.1.{timestamp_ms}.{click_id}");

        let cookie = Cookie::new(MetaVisitor::CLICK_COOKIE, value)
            .max_age(DAYS.days())
            .path("/")
            .domain(host)
            .secure(is_secure)
            .http_only(false)
            .same_site(SameSite::Lax);

        response = response.with_cookie(cookie);

        Ok(response)
    }
}

fn query_param(request: &Request, name: &str) -> Option<String> {
    let query = request.uri().query()?;
    url::form_urlencoded::parse(query.as_bytes())
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
        .last()
}

fn is_valid_click_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 500
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
