use laravel::http::header::{HeaderName, HeaderValue};
use laravel::http::{Middleware, Next, Request, Response};

#[derive(Debug, Clone, Copy, Default)]
pub struct PreventIndexing;

impl Middleware for PreventIndexing {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let mut response = next.run(request).await;
        response.headers_mut().insert(
            HeaderName::from_static("x-robots-tag"),
            HeaderValue::from_static("noindex, nofollow"),
        );

        Ok(response)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PreventIndexingOutsideProduction;

impl Middleware for PreventIndexingOutsideProduction {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let mut response = next.run(request).await;

        if !laravel::config().app.env.is_production() {
            response.headers_mut().insert(
                HeaderName::from_static("x-robots-tag"),
                HeaderValue::from_static("noindex, nofollow"),
            );
        }

        Ok(response)
    }
}
