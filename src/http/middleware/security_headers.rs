use laravel::http::{Next, Request, Response, middleware};

const HEADERS: [(&str, &str); 5] = [
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    ("permissions-policy", "camera=(), microphone=(), geolocation=()"),
    ("x-frame-options", "DENY"),
    ("strict-transport-security", "max-age=63072000"),
];

#[middleware]
pub async fn security_headers(request: Request, next: Next) -> Response {
    next.run(request).await.with_headers(HEADERS)
}
