pub mod auth;
pub mod awards;
pub mod broadcast_dispatches;
pub mod broadcast_previews;
pub mod broadcast_tests;
pub mod bulk_fulfillments;
pub mod conversations;
pub mod dashboard;
pub mod delivery_runs;
pub mod drop_announcements;
pub mod drop_closures;
pub mod drop_duplicates;
pub mod drop_early_access;
pub mod drop_items;
pub mod drop_preflights;
pub mod drop_publications;
pub mod drops;
pub mod notifications;
pub mod order_cash_payments;
pub mod order_feedback;
pub mod order_free_items;
pub mod order_fulfillments;
pub mod order_texts;
pub mod orders;
pub mod passkeys;
pub mod products;
pub mod push;
pub mod scheduled_broadcasts;
pub mod sms_broadcasts;
pub mod stripe_events;
pub mod stripe_prices;
pub mod subscriber_confirmations;
pub mod subscriber_exports;
pub mod subscriber_imports;
pub mod subscriber_opt_outs;
pub mod subscribers;

use laravel::auth::{Auth, Authenticate};
use laravel::http::middleware::Throttle;
use laravel::http::{Next, Request, Response, middleware};
use laravel::inertia;
use laravel::prelude::*;
use laravel::routing::resource;

use crate::http::middleware::HandleInertiaRequests;
use crate::http::middleware::prevent_indexing::prevent_indexing;
use crate::http::middleware::require_admin::require_admin;
use crate::http::middleware::require_passkey::require_passkey;
use crate::models::User;

#[middleware]
async fn redirect_admin_if_authenticated(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    if auth.user().await?.is_some_and(|u| u.can_access_admin()) {
        return Ok(redirect!(dashboard::show).into_response());
    }

    Ok(next.run(request).await)
}

/// Mount all `/admin` routes inside a `web` router, including `HandleInertiaRequests` and `prevent_indexing`.
/// Both `routes::web::routes` and `tests/r4_*.rs` slice tests call this helper.
pub fn routes(route: &mut Router) {
    route
        .prefix("/admin")
        .middleware((prevent_indexing, inertia::middleware(HandleInertiaRequests)))
        .group(|route| {
            route.middleware(redirect_admin_if_authenticated).group(|route| {
                route.get("/login", auth::show_login);
                route.post("/login", auth::login).middleware(Throttle::per_minute(10));
                route
                    .post("/login/passkey/options", auth::passkey_login_options)
                    .middleware(Throttle::per_minute(10));
                route
                    .post("/login/passkey/verify", auth::passkey_login_verify)
                    .middleware(Throttle::per_minute(10));
            });

            route.middleware((Authenticate, require_admin)).group(|route| {
                route.get("/auth/challenge", auth::show_challenge);
                route.post("/auth/challenge/passkey/options", auth::challenge_options);
                route.post("/auth/challenge/passkey/verify", auth::challenge_verify);
                route
                    .post("/auth/challenge/recovery", auth::verify_recovery_code)
                    .middleware(Throttle::per_minute(10));
                route.post("/logout", auth::logout);

                route.middleware(require_passkey).group(|route| {
                    route.get("/", dashboard::show);

                    route.get("/notifications", notifications::index);
                    route.post("/notifications/read-all", notifications::mark_all_read);
                    route.post("/notifications/{notification}/read", notifications::mark_read);

                    route.get("/passkeys", passkeys::index);
                    route.post("/passkeys/register/options", passkeys::register_options);
                    route.post("/passkeys/register/verify", passkeys::register_verify);
                    route.delete("/passkeys/{webauthn_credential}", passkeys::destroy);
                    route.post("/passkeys/recovery-codes", passkeys::regenerate_recovery);

                    route.post("/push-subscriptions", push::store);
                    route.delete("/push-subscriptions", push::destroy);
                    route.post("/push-subscriptions/test", push::test);

                    resource!(drops);
                    route.get("/drops/prices", stripe_prices::index);
                    route.post("/drops/{drop}/items", drop_items::store);
                    route
                        .delete("/drops/{drop}/items/{drop_item}", drop_items::destroy)
                        .scope_bindings();
                    route.post("/drops/{drop}/preflight", drop_preflights::store);
                    route.post("/drops/{drop}/publish", drop_publications::store);
                    route.post("/drops/{drop}/unpublish", drop_publications::destroy);
                    route.post("/drops/{drop}/close", drop_closures::store);
                    route.post("/drops/{drop}/duplicate", drop_duplicates::store);
                    route.post("/drops/{drop}/announce", drop_announcements::store);
                    route.post("/drops/{drop}/early-access", drop_early_access::store);
                    route.delete("/drops/{drop}/early-access", drop_early_access::destroy);

                    resource!(products);
                    resource!(awards::{index, store, update, destroy});

                    resource!(orders);
                    route.post("/orders/bulk-fulfill", bulk_fulfillments::store);
                    route.get("/orders/delivery-run/{drop}", delivery_runs::show);
                    route.get("/orders/delivery-run/{drop}/csv", delivery_runs::csv::show);
                    route.post("/orders/{order}/fulfill", order_fulfillments::store);
                    route.post("/orders/{order}/cash-received", order_cash_payments::store);
                    route.post("/orders/{order}/cancel-cash", order_cash_payments::destroy);
                    route.post("/orders/{order}/free-items", order_free_items::store);
                    route.delete("/orders/{order}/free-items", order_free_items::destroy);

                    route.get("/order-feedback", order_feedback::index);

                    route.get("/order-texts", order_texts::index);
                    route.get("/order-texts/drops/{drop}/preview", order_texts::preview_drop);
                    route.post("/order-texts/send-drop", order_texts::send_drop);
                    route.post("/order-texts/send-bulk", order_texts::send_bulk);
                    route.post("/order-texts/{sms_message}/send", order_texts::send_one);

                    resource!(sms_broadcasts);
                    route.post("/sms-broadcasts/preview", broadcast_previews::store);
                    route.post("/sms-broadcasts/{sms_broadcast}/send-test", broadcast_tests::store);
                    route.post("/sms-broadcasts/{sms_broadcast}/schedule", scheduled_broadcasts::store);
                    route.post(
                        "/sms-broadcasts/{sms_broadcast}/unschedule",
                        scheduled_broadcasts::destroy,
                    );
                    route.post("/sms-broadcasts/{sms_broadcast}/send-now", broadcast_dispatches::store);

                    resource!(subscribers);
                    route.get("/subscribers/export", subscriber_exports::show);
                    route.post("/subscribers/import", subscriber_imports::store);
                    route.post("/subscribers/confirmations", subscriber_confirmations::bulk::store);
                    route.post("/subscribers/{subscriber}/opt-out", subscriber_opt_outs::store);
                    route.post(
                        "/subscribers/{subscriber}/confirmation",
                        subscriber_confirmations::store,
                    );

                    route.get("/conversations", conversations::index);
                    route.post("/conversations/reply", conversations::reply);
                    route.post("/conversations/follow-up", conversations::follow_up);
                    route.post("/conversations/clear-follow-up", conversations::clear_follow_up);
                    route.post("/conversations/done", conversations::done);

                    route.get("/stripe-events", stripe_events::index);
                    route.post("/stripe-events/{stripe_event}/retry", stripe_events::retry);
                });
            });
        });
}
