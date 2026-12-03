use laravel::http::{Next, Request, Response, middleware};

#[middleware]
pub async fn prevent_indexing(request: Request, next: Next) -> Response {
    next.run(request).await.with_header("x-robots-tag", "noindex, nofollow")
}

#[middleware]
pub async fn prevent_indexing_outside_production(request: Request, next: Next) -> Response {
    let response = next.run(request).await;

    if laravel::config().app.env.is_production() {
        response
    } else {
        response.with_header("x-robots-tag", "noindex, nofollow")
    }
}
