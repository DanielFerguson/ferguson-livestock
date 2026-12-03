use laravel::http::Response;
use laravel::prelude::*;

use crate::support::public_pages::PublicPages;

pub async fn index() -> Response {
    let sitemaps = vec![PublicPages::sitemap_url("/sitemap-0.xml")];

    view("sitemaps.index", data! { sitemaps })
        .with_header("content-type", "application/xml")
        .into_response()
}

pub async fn show() -> Response {
    let urls: Vec<String> = PublicPages::INDEXABLE
        .iter()
        .map(|path| PublicPages::sitemap_url(path))
        .collect();

    view("sitemaps.pages", data! { urls })
        .with_header("content-type", "application/xml")
        .into_response()
}
