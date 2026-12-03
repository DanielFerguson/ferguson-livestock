pub mod auth;
pub mod broadcasts;
pub mod conversations;
pub mod dashboard;
pub mod drops;
pub mod notifications;
pub mod order_feedback;
pub mod order_texts;
pub mod orders;
pub mod passkeys;
pub mod products;
pub mod push;
pub mod stripe_events;
pub mod subscribers;

use laravel::http::middleware::Throttle;
use laravel::http::{IntoResponse, Middleware, Next, Redirect, Request, Response};
use laravel::inertia;
use laravel::routing::Router;

use crate::http::middleware::HandleInertiaRequests;
use crate::http::middleware::prevent_indexing::PreventIndexing;
use crate::http::middleware::require_admin::RequireAdmin;
use crate::http::middleware::require_passkey::RequirePasskey;
use crate::models::User;

#[derive(Clone, Copy, Debug, Default)]
struct RedirectAdminIfAuthenticated;

impl Middleware for RedirectAdminIfAuthenticated {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if request.user::<User>().await?.is_some_and(|u| u.can_access_admin()) {
            return Ok(Redirect::to("/admin").into_response());
        }

        Ok(next.run(request).await)
    }
}

/// Mount all `/admin` routes inside a `web` router, including `HandleInertiaRequests` and `PreventIndexing`.
/// Both `routes::web::routes` and `tests/r4_*.rs` slice tests call this helper.
pub fn routes(route: &mut Router) {
    route
        .prefix("/admin")
        .middleware((PreventIndexing, inertia::middleware(HandleInertiaRequests)))
        .group(|route| {
            route.middleware(RedirectAdminIfAuthenticated).group(|route| {
                route.get("/login", auth::show_login);
                route.post("/login", auth::login).middleware(Throttle::per_minute(10));
                route
                    .post("/login/passkey/options", auth::passkey_login_options)
                    .middleware(Throttle::per_minute(10));
                route
                    .post("/login/passkey/verify", auth::passkey_login_verify)
                    .middleware(Throttle::per_minute(10));
            });

            route.middleware(RequireAdmin).group(|route| {
                route.get("/auth/challenge", auth::show_challenge);
                route.post("/auth/challenge/passkey/options", auth::challenge_options);
                route.post("/auth/challenge/passkey/verify", auth::challenge_verify);
                route
                    .post("/auth/challenge/recovery", auth::verify_recovery_code)
                    .middleware(Throttle::per_minute(10));
                route.post("/logout", auth::logout);

                route.middleware(RequirePasskey).group(|route| {
                    route.get("/", dashboard::show);

                    route.get("/notifications", notifications::index);
                    route.post("/notifications/read-all", notifications::mark_all_read);
                    route.post("/notifications/{id}/read", notifications::mark_read);

                    route.get("/passkeys", passkeys::index);
                    route.post("/passkeys/register/options", passkeys::register_options);
                    route.post("/passkeys/register/verify", passkeys::register_verify);
                    route.delete("/passkeys/{credential}", passkeys::destroy);
                    route.post("/passkeys/recovery-codes", passkeys::regenerate_recovery);

                    route.post("/push-subscriptions", push::store);
                    route.delete("/push-subscriptions", push::destroy);
                    route.post("/push-subscriptions/test", push::test);

                    route.get("/drops", drops::index);
                    route.get("/drops/create", drops::create);
                    route.post("/drops", drops::store);
                    route.get("/drops/prices", drops::active_prices);
                    route.get("/drops/{drop}/edit", drops::edit);
                    route.patch("/drops/{drop}", drops::update);
                    route.delete("/drops/{drop}", drops::destroy);
                    route.post("/drops/{drop}/items", drops::save_item);
                    route.delete("/drops/{drop}/items/{item}", drops::remove_item);
                    route.post("/drops/{drop}/preflight", drops::preflight);
                    route.post("/drops/{drop}/publish", drops::publish);
                    route.post("/drops/{drop}/unpublish", drops::unpublish);
                    route.post("/drops/{drop}/close", drops::close_now);
                    route.post("/drops/{drop}/duplicate", drops::duplicate);
                    route.post("/drops/{drop}/announce", drops::announce);
                    route.post("/drops/{drop}/early-access", drops::enable_early_access);
                    route.delete("/drops/{drop}/early-access", drops::disable_early_access);

                    route.get("/products", products::index);
                    route.get("/products/create", products::create);
                    route.post("/products", products::store);
                    route.get("/products/{product}/edit", products::edit);
                    route.patch("/products/{product}", products::update);

                    route.get("/orders", orders::index);
                    route.get("/orders/create", orders::create_cash);
                    route.post("/orders", orders::store_cash);
                    route.post("/orders/bulk-fulfill", orders::bulk_fulfill);
                    route.get("/orders/delivery-run/{drop}", orders::delivery_run_print);
                    route.get("/orders/delivery-run/{drop}/csv", orders::delivery_run_csv);
                    route.get("/orders/{order}", orders::show);
                    route.post("/orders/{order}/fulfill", orders::fulfill);
                    route.post("/orders/{order}/cash-received", orders::mark_cash_received);
                    route.post("/orders/{order}/cancel-cash", orders::cancel_cash);
                    route.post("/orders/{order}/free-items", orders::give_free_item);
                    route.delete("/orders/{order}/free-items", orders::take_back_free_item_handler);

                    route.get("/order-feedback", order_feedback::index);

                    route.get("/order-texts", order_texts::index);
                    route.get("/order-texts/drops/{drop}/preview", order_texts::preview_drop);
                    route.post("/order-texts/send-drop", order_texts::send_drop);
                    route.post("/order-texts/send-bulk", order_texts::send_bulk);
                    route.post("/order-texts/{message}/send", order_texts::send_one);

                    route.get("/sms-broadcasts", broadcasts::index);
                    route.get("/sms-broadcasts/create", broadcasts::create);
                    route.post("/sms-broadcasts", broadcasts::store);
                    route.post("/sms-broadcasts/preview", broadcasts::preview);
                    route.get("/sms-broadcasts/{broadcast}", broadcasts::show);
                    route.get("/sms-broadcasts/{broadcast}/edit", broadcasts::edit);
                    route.patch("/sms-broadcasts/{broadcast}", broadcasts::update);
                    route.delete("/sms-broadcasts/{broadcast}", broadcasts::destroy);
                    route.post("/sms-broadcasts/{broadcast}/send-test", broadcasts::send_test);
                    route.post("/sms-broadcasts/{broadcast}/schedule", broadcasts::schedule);
                    route.post("/sms-broadcasts/{broadcast}/unschedule", broadcasts::unschedule);
                    route.post("/sms-broadcasts/{broadcast}/send-now", broadcasts::send_now);

                    route.get("/subscribers", subscribers::index);
                    route.get("/subscribers/export", subscribers::export_csv);
                    route.post("/subscribers/import", subscribers::import_klaviyo);
                    route.post("/subscribers/confirmations", subscribers::send_confirmations_bulk);
                    route.get("/subscribers/{subscriber}/edit", subscribers::edit);
                    route.patch("/subscribers/{subscriber}", subscribers::update);
                    route.delete("/subscribers/{subscriber}", subscribers::destroy);
                    route.post("/subscribers/{subscriber}/opt-out", subscribers::opt_out);
                    route.post("/subscribers/{subscriber}/confirmation", subscribers::send_confirmation);

                    route.get("/conversations", conversations::index);
                    route.post("/conversations/reply", conversations::reply);
                    route.post("/conversations/follow-up", conversations::follow_up);
                    route.post("/conversations/clear-follow-up", conversations::clear_follow_up);
                    route.post("/conversations/done", conversations::done);

                    route.get("/stripe-events", stripe_events::index);
                    route.post("/stripe-events/{event}/retry", stripe_events::retry);
                });
            });
        });
}
