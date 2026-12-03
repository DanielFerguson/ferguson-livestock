use laravel::prelude::*;

use crate::http::handlers::{drop_status, webhooks_stripe, webhooks_twilio};
use crate::http::middleware::validate_twilio_signature::validate_twilio_signature;

pub fn routes(route: &mut Router) {
    route.get("/drop", drop_status::show);
    route.post("/webhooks/stripe", webhooks_stripe::handle);

    route
        .prefix("/webhooks/twilio")
        .middleware(validate_twilio_signature)
        .group(|route| {
            route.post("/status", webhooks_twilio::status);
            route.post("/inbound", webhooks_twilio::inbound);
        });

    route.fallback(async || laravel::abort(404));
}
