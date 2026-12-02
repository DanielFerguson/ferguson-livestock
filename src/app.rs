use std::sync::Arc;

use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use crate::http::middleware::{HandleInertiaRequests, example_middleware};
use crate::models::User;
use crate::routes;
use crate::services::{FakePaymentGateway, FakeSmsGateway, PaymentGateway, SmsGateway};
use crate::support::responsive_images::ResponsiveImages;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_services(|app| {
            app.singleton(async |app| ResponsiveImages::from_manifest(&app.config().app.base_path));

            // Placeholder fakes until Phase 2 (Stripe) and Phase 3 (Twilio) wire live adapters.
            app.singleton_as(async |_app| Ok(Arc::new(FakePaymentGateway::new()) as Arc<dyn PaymentGateway>));
            app.singleton_as(async |_app| Ok(Arc::new(FakeSmsGateway::new()) as Arc<dyn SmsGateway>));
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
