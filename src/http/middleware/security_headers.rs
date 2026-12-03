use laravel::http::header::{HeaderName, HeaderValue};
use laravel::http::{Middleware, Next, Request, Response};

#[derive(Debug, Clone, Copy, Default)]
pub struct SecurityHeaders;

const HEADERS: [(&str, &str); 5] = [
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    ("permissions-policy", "camera=(), microphone=(), geolocation=()"),
    ("x-frame-options", "DENY"),
    ("strict-transport-security", "max-age=63072000"),
];

impl Middleware for SecurityHeaders {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let mut response = next.run(request).await;
        let headers = response.headers_mut();

        for (name, value) in HEADERS {
            headers.insert(HeaderName::from_static(name), HeaderValue::from_static(value));
        }

        Ok(response)
    }
}
