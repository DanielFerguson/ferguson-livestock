use laravel::http::{IntoResponse, Middleware, Next, Redirect, Request, Response};

use crate::config::shop::ShopConfig;
use crate::models::Order;

#[derive(Debug, Clone, Copy, Default)]
pub struct RedirectShortDomain;

impl Middleware for RedirectShortDomain {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let config = laravel::config();
        let shop = config.section::<ShopConfig>();
        let main_site = shop.canonical_url();

        if !is_on_short_domain(&request, shop, main_site) {
            return Ok(next.run(request).await);
        }

        let token = request.path().trim_matches('/');

        if Order::is_valid_access_token(token) {
            return Ok(Redirect::to(format!("{main_site}/orders/{token}")).into_response());
        }

        Ok(Redirect::to(main_site).into_response())
    }
}

fn is_on_short_domain(request: &Request, shop: &ShopConfig, main_site: &str) -> bool {
    let Some(short_domain) = shop.short_domain() else {
        return false;
    };

    let request_host = request.host().to_ascii_lowercase();
    let main_host = url::Url::parse(main_site)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase));

    request_host == short_domain && main_host.as_deref() != Some(request_host.as_str())
}
