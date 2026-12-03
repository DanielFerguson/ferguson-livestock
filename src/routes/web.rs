use laravel::http::middleware::{PreventRequestForgery, Throttle};
use laravel::prelude::*;

use crate::http::handlers::{admin, checkout, customer_orders, early_access, order_page, pages, sitemaps, waitlist};
use crate::http::middleware::marketing_response_cache::MarketingResponseCache;
use crate::http::middleware::prevent_indexing::PreventIndexing;

pub fn routes(route: &mut Router) {
    route.middleware(MarketingResponseCache).group(|route| {
        route.get("/", pages::home);
        route.get("/beef-boxes", pages::beef_boxes);
        route.get("/our-story", pages::our_story);
        route.get("/delivery", pages::delivery);
        route.get("/faq", pages::faq);
        route.get("/contact", pages::contact);
        route.get("/privacy", pages::privacy);

        route.get("/sitemap-index.xml", sitemaps::index);
        route.get("/sitemap-0.xml", sitemaps::show);
    });

    route.permanent_redirect("/delivery-and-refunds", "/delivery#refunds");
    route.get("/farm", pages::farm);

    route.post("/waitlist", waitlist::store);
    route.get("/thank-you", pages::thank_you);

    route.get("/order", order_page::show).middleware(PreventIndexing);
    route.post("/checkout", checkout::store);

    route
        .middleware((PreventIndexing, Throttle::per_minute(60)))
        .group(|route| {
            route.get("/early/{token}", early_access::show);
            route.get("/early/{token}/stock", early_access::stock);
        });

    route
        .middleware((PreventIndexing, Throttle::per_minute(30)))
        .group(|route| {
            route.get("/orders/{token}", customer_orders::show);
            route.post("/orders/{token}/night", customer_orders::change_night);
            route.post("/orders/{token}/email", customer_orders::resend_email);
            route.post("/orders/{token}/feedback", customer_orders::leave_feedback);
            route.post("/orders/{token}/arrived", customer_orders::announce_arrival);
        });

    route.middleware(Throttle::per_minute(20)).group(|route| {
        route.get("/checkout/cancel", checkout::cancel);
        route.get("/order-confirmed", checkout::confirmed);
    });

    admin::routes(route);

    route
        .fallback(async || laravel::abort(404))
        .without_middleware::<PreventRequestForgery>();
}
