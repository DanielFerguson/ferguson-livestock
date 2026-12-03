use laravel::axum::body::{Body, to_bytes};
use laravel::axum::http as axum_http;
use laravel::cache;
use laravel::http::header::{self, HeaderName, HeaderValue};
use laravel::http::{Method, Middleware, Next, Request, Response, StatusCode};
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, Default)]
pub struct MarketingResponseCache;

pub const VERSION_KEY: &str = "marketing_response_cache:version";
const CSRF_PLACEHOLDER: &str = "__MARKETING_CACHE_CSRF_TOKEN__";
const CACHE_LIFETIME_SECONDS: i64 = 600;
const MAX_CACHE_BODY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CachedResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MarketingResponseCache {
    pub async fn clear() -> laravel::Result<()> {
        let _ = cache::increment_or_add(VERSION_KEY, 1_i64, 30.days()).await?;
        Ok(())
    }

    pub async fn cache_key_for(origin: &str, path: &str, method: &Method) -> laravel::Result<String> {
        let version = cache::get::<i64>(VERSION_KEY).await?.unwrap_or(0);
        let raw = format!("responsecache-{version}-{origin}-{path}-{}", method.as_str());
        let digest = hex::encode(Sha256::digest(raw.as_bytes()));
        Ok(format!("marketing_response_cache:{digest}"))
    }

    pub async fn has_been_cached(origin: &str, path: &str, method: &Method) -> laravel::Result<bool> {
        let key = Self::cache_key_for(origin, path, method).await?;
        cache::has(&key).await
    }

    pub fn strip_cookies(response: &mut Response) {
        response.headers_mut().remove(header::SET_COOKIE);
    }
}

impl Middleware for MarketingResponseCache {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if !should_cache_request(&request) {
            return Ok(next.run(request).await);
        }

        let session = request.session().ok().cloned();
        if let Some(ref session) = session
            && session_prevents_cache(session)
        {
            return Ok(next.run(request).await);
        }

        let origin = request.origin();
        let path = request.path().to_owned();
        let method = request.method().clone();
        let csrf_token = session.as_ref().map(laravel::session::Session::token);

        let cache_key = Self::cache_key_for(&origin, &path, &method).await?;

        if let Some(cached) = cache::get::<CachedResponse>(&cache_key).await? {
            return build_cached_response(cached, csrf_token.as_deref());
        }

        let response = next.run(request).await;

        if response.status() != StatusCode::OK {
            return Ok(response);
        }

        let (mut parts, body) = response.into_http().into_parts();
        let bytes = to_bytes(body, MAX_CACHE_BODY_BYTES)
            .await
            .map_err(|err| laravel::Error::msg(format!("Failed to buffer marketing response body: {err}")))?;

        let is_html = parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.contains("text/html"));

        parts.headers.remove(header::SET_COOKIE);

        let cached_headers: Vec<(String, String)> = parts
            .headers
            .iter()
            .filter(|(name, _)| *name != header::SET_COOKIE && *name != header::CONTENT_LENGTH)
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|val| (name.as_str().to_owned(), val.to_owned()))
            })
            .collect();

        let cached_body = if is_html {
            replace_bytes_if_present(&bytes, csrf_token.as_deref(), CSRF_PLACEHOLDER)
        } else {
            bytes.to_vec()
        };

        let entry = CachedResponse {
            status: parts.status.as_u16(),
            headers: cached_headers,
            body: cached_body,
        };

        if let Err(error) = cache::put(&cache_key, entry, CACHE_LIFETIME_SECONDS.seconds()).await {
            tracing::warn!(%error, key = %cache_key, "Failed to store marketing response in cache");
        }

        let rebuilt = axum_http::Response::from_parts(parts, Body::from(bytes));
        Ok(Response::from_http(rebuilt))
    }
}

fn should_cache_request(request: &Request) -> bool {
    let enabled = std::env::var("RESPONSE_CACHE_ENABLED")
        .ok()
        .is_none_or(|val| !matches!(val.trim().to_ascii_lowercase().as_str(), "false" | "0" | "off"));

    if !enabled {
        return false;
    }

    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return false;
    }

    if let (Ok(name), Ok(expected)) = (
        std::env::var("CACHE_BYPASS_HEADER_NAME"),
        std::env::var("CACHE_BYPASS_HEADER_VALUE"),
    ) && !name.is_empty()
        && request.header(name.as_str()) == Some(expected.as_str())
    {
        return false;
    }

    true
}

fn session_prevents_cache(session: &laravel::session::Session) -> bool {
    if session.has("errors") || session.has("_old_input") {
        return true;
    }

    let has_new_flash = session
        .get::<Vec<String>>("_flash.new")
        .is_some_and(|keys| !keys.is_empty());
    let has_old_flash = session
        .get::<Vec<String>>("_flash.old")
        .is_some_and(|keys| !keys.is_empty());

    has_new_flash || has_old_flash
}

fn build_cached_response(cached: CachedResponse, csrf_token: Option<&str>) -> laravel::Result<Response> {
    let status = StatusCode::from_u16(cached.status).unwrap_or(StatusCode::OK);
    let mut headers = axum_http::HeaderMap::new();
    let mut is_html = false;

    for (name, value) in &cached.headers {
        if name.eq_ignore_ascii_case("set-cookie") || name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        if name.eq_ignore_ascii_case("content-type") && value.contains("text/html") {
            is_html = true;
        }
        if let (Ok(header_name), Ok(header_value)) =
            (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(value))
        {
            headers.append(header_name, header_value);
        }
    }

    let body_bytes = if is_html {
        if let Some(token) = csrf_token.filter(|t| !t.is_empty()) {
            let text = String::from_utf8_lossy(&cached.body);
            if text.contains(CSRF_PLACEHOLDER) {
                text.replace(CSRF_PLACEHOLDER, token).into_bytes()
            } else {
                cached.body
            }
        } else {
            cached.body
        }
    } else {
        cached.body
    };

    let mut response = axum_http::Response::new(Body::from(body_bytes));
    *response.status_mut() = status;
    *response.headers_mut() = headers;

    Ok(Response::from_http(response))
}

fn replace_bytes_if_present(bytes: &[u8], from: Option<&str>, to: &str) -> Vec<u8> {
    let Some(from) = from.filter(|s| !s.is_empty()) else {
        return bytes.to_vec();
    };

    let Ok(text) = std::str::from_utf8(bytes) else {
        return bytes.to_vec();
    };

    if text.contains(from) {
        text.replace(from, to).into_bytes()
    } else {
        bytes.to_vec()
    }
}
