use laravel::http::middleware::{PreventRequestForgery, Throttle};
use laravel::prelude::*;

use crate::http::handlers::{admin, checkout, customer_orders, early_access, order_page, pages, sitemaps, waitlist};
use crate::http::middleware::marketing_response_cache::marketing_response_cache;
use crate::http::middleware::prevent_indexing::prevent_indexing;

pub fn routes(route: &mut Router) {
    route.middleware(marketing_response_cache).group(|route| {
        route.get("/", pages::home);
        route.get("/beef-boxes", pages::beef_boxes);
        route.get("/our-story", pages::our_story);
        route.get("/show-results", pages::show_results);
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

    route.get("/order", order_page::show).middleware(prevent_indexing);
    route.post("/checkout", checkout::store);

    route
        .middleware((prevent_indexing, Throttle::per_minute(60)))
        .group(|route| {
            route.get("/early/{drop:early_access_token}", early_access::show);
            route.get("/early/{drop:early_access_token}/stock", early_access::stock);
        });

    route
        .middleware((prevent_indexing, Throttle::per_minute(30)))
        .group(|route| {
            route.get("/orders/{order:access_token}", customer_orders::show);
            route.post("/orders/{order:access_token}/night", customer_orders::change_night);
            route.post("/orders/{order:access_token}/email", customer_orders::resend_email);
            route.post("/orders/{order:access_token}/feedback", customer_orders::leave_feedback);
            route.post(
                "/orders/{order:access_token}/arrived",
                customer_orders::announce_arrival,
            );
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
