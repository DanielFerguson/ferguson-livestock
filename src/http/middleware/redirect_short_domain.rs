use laravel::config::Section;
use laravel::http::{IntoResponse, Next, Redirect, Request, Response, middleware};

use crate::config::shop::ShopConfig;
use crate::models::Order;

#[middleware]
pub async fn redirect_short_domain(shop: Section<ShopConfig>, request: Request, next: Next) -> Response {
    let main_site = shop.canonical_url();

    if !is_on_short_domain(&request, &shop, main_site) {
        return next.run(request).await;
    }

    let token = request.path().trim_matches('/');

    if Order::is_valid_access_token(token) {
        return Redirect::to(format!("{main_site}/orders/{token}")).into_response();
    }

    Redirect::to(main_site).into_response()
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
