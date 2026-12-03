use laravel::http::{IntoResponse, Method, Next, Redirect, Request, Response, middleware};

#[middleware]
pub async fn remove_trailing_slash(request: Request, next: Next) -> Response {
    let path = request.path();

    if path == "/" || !path.ends_with('/') || !matches!(*request.method(), Method::GET | Method::HEAD) {
        return next.run(request).await;
    }

    let trimmed = path.trim_end_matches('/');
    let base_path = if trimmed.is_empty() { "/" } else { trimmed };
    let base_url = format!("{}{base_path}", request.origin());

    let target = match request.uri().query() {
        Some(query) if !query.is_empty() => format!("{base_url}?{query}"),
        _ => base_url,
    };

    Redirect::to(target).permanent().into_response()
}
