use std::sync::Arc;

use laravel::cookie::EncryptCookies;
use laravel::foundation::ApplicationBuilder;
use laravel::{Application, model};

use crate::http::handlers::pages;
use crate::http::middleware::prevent_indexing::PreventIndexingOutsideProduction;
use crate::http::middleware::redirect_short_domain::RedirectShortDomain;
use crate::http::middleware::remember_ad_campaign::RememberAdCampaign;
use crate::http::middleware::remember_meta_ad_click::RememberMetaAdClick;
use crate::http::middleware::remove_trailing_slash::RemoveTrailingSlash;
use crate::http::middleware::security_headers::SecurityHeaders;
use crate::models::User;
use crate::routes;
use crate::services::stripe_gateway::StripePaymentGateway;
use crate::services::twilio_gateway::TwilioSmsGateway;
use crate::services::{PaymentGateway, SmsGateway};
use crate::support::ad_campaign::AdCampaign;
use crate::support::meta::MetaVisitor;
use crate::support::responsive_images::ResponsiveImages;

pub fn configure() -> ApplicationBuilder {
    configure_base()
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .routes(routes::mcp::routes)
                .health("/up");
        })
        .with_middleware(|middleware, _| {
            middleware
                .trust_proxies(["*"])
                .replace(EncryptCookies::except([
                    MetaVisitor::BROWSER_COOKIE,
                    MetaVisitor::CLICK_COOKIE,
                    AdCampaign::COOKIE,
                ]))
                .remove::<laravel::http::middleware::SecurityHeaders>()
                .prepend(PreventIndexingOutsideProduction)
                .prepend(RemoveTrailingSlash)
                .prepend(RedirectShortDomain)
                .prepend(SecurityHeaders)
                .web(|web| {
                    web.append(RememberMetaAdClick).append(RememberAdCampaign);
                });
        })
        .with_errors(|errors, _| {
            errors.respond(|response, _error, request| {
                let path = request.path();
                let is_api_or_mcp =
                    path == "/api" || path.starts_with("/api/") || path == "/mcp" || path.starts_with("/mcp/");
                let is_admin = path == "/admin" || path.starts_with("/admin/");

                if is_api_or_mcp
                    || is_admin
                    || request.expects_json()
                    || request.wants_json()
                    || request.header("x-inertia").is_some()
                {
                    return response;
                }

                pages::render_error_response(response.status(), request).unwrap_or(response)
            });
        })
}

pub(crate) fn configure_base() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_services(|app| {
            app.singleton(async |app| ResponsiveImages::from_manifest(&app.config().app.base_path));
            app.singleton_as(async |_app| Ok(Arc::new(StripePaymentGateway::from_config()) as Arc<dyn PaymentGateway>));
            app.singleton_as(async |app| {
                Ok(Arc::new(TwilioSmsGateway::from_config(app.config())) as Arc<dyn SmsGateway>)
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
