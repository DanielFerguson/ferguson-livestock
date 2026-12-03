use laravel::http::{IntoResponse, Method, Middleware, Next, Redirect, Request, Response};

#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveTrailingSlash;

impl Middleware for RemoveTrailingSlash {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let path = request.path();

        if path == "/" || !path.ends_with('/') || !matches!(*request.method(), Method::GET | Method::HEAD) {
            return Ok(next.run(request).await);
        }

        let trimmed = path.trim_end_matches('/');
        let base_path = if trimmed.is_empty() { "/" } else { trimmed };
        let base_url = format!("{}{base_path}", request.origin());

        let target = match request.uri().query() {
            Some(query) if !query.is_empty() => format!("{base_url}?{query}"),
            _ => base_url,
        };

        Ok(Redirect::to(target).permanent().into_response())
    }
}
