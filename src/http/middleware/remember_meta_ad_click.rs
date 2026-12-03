use laravel::config::Section;
use laravel::cookie::{Cookie, SameSite};
use laravel::http::{Method, Next, Request, Response, middleware};
use laravel::time::ToSpan;

use crate::config::services::MetaConfig;
use crate::support::meta::MetaVisitor;

const DAYS: i64 = 90;

#[laravel::query]
struct MetaAdClickQuery {
    fbclid: Option<String>,
}

#[middleware]
pub async fn remember_meta_ad_click(meta: Section<MetaConfig>, request: Request, next: Next) -> Response {
    let click_id = if *request.method() == Method::GET {
        request
            .query::<MetaAdClickQuery>()
            .await
            .ok()
            .and_then(|q| q.fbclid)
            .filter(|id| is_valid_click_id(id))
    } else {
        None
    };
    let pixel_enabled = meta.pixel_enabled();
    let current = request.cookie(MetaVisitor::CLICK_COOKIE);
    let host = request.host();
    let is_secure = request.is_secure();

    let mut response = next.run(request).await;

    let Some(click_id) = click_id else {
        return response;
    };

    if !pixel_enabled {
        return response;
    }

    if current
        .as_deref()
        .is_some_and(|existing| existing.ends_with(&format!(".{click_id}")))
    {
        return response;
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

    response
}

fn is_valid_click_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 500
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
