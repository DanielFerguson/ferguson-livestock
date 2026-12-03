use std::sync::Arc;

use laravel::cookie::EncryptCookies;
use laravel::foundation::ApplicationBuilder;
use laravel::head::{Head, Icon, ImageType, OgImage, OgType, Robots, TwitterCard};
use laravel::http::{IntoResponse, Redirect};
use laravel::{Application, model};

use crate::config::services::{MetaConfig, TurnstileConfig};
use crate::config::shop::{self, ShopConfig};
use crate::http::handlers::pages;
use crate::http::middleware::prevent_indexing::prevent_indexing_outside_production;
use crate::http::middleware::redirect_short_domain::redirect_short_domain;
use crate::http::middleware::remember_ad_campaign::remember_ad_campaign;
use crate::http::middleware::remember_meta_ad_click::remember_meta_ad_click;
use crate::http::middleware::remove_trailing_slash::remove_trailing_slash;
use crate::http::middleware::security_headers::security_headers;
use crate::models::{Subscriber, User};
use crate::routes;
use crate::services::stripe_gateway::StripePaymentGateway;
use crate::services::twilio_gateway::TwilioSmsGateway;
use crate::services::{PaymentGateway, SmsGateway};
use crate::support::ad_campaign::AdCampaign;
use crate::support::fonts::FontAssets;
use crate::support::meta::MetaVisitor;
use crate::support::responsive_images::ResponsiveImages;
use crate::support::turnstile::Turnstile;

pub fn configure() -> ApplicationBuilder {
    configure_base()
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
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
                .prepend(prevent_indexing_outside_production)
                .prepend(remove_trailing_slash)
                .prepend(redirect_short_domain)
                .prepend(security_headers)
                .web(|web| {
                    web.append(remember_meta_ad_click).append(remember_ad_campaign);
                });
        })
        .with_errors(|errors, _| {
            errors.respond(|response, _error, request| {
                if response.status() == 419 && request.header("x-inertia").is_some() {
                    return Redirect::back()
                        .status(303)
                        .with("status", "The page expired. Please try again.")
                        .into_response();
                }

                let path = request.path();
                let is_api_or_mcp =
                    path == "/api" || path.starts_with("/api/") || path == "/mcp" || path.starts_with("/mcp/");
                let is_admin = path == "/admin" || path.starts_with("/admin/");

                if is_api_or_mcp
                    || is_admin
                    || request.expects_json()
                    || request.wants_json()
                    || request.header("x-inertia").is_some()
                    || (response.status().is_server_error() && laravel::config().app.debug)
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
            app.singleton(async |app| {
                let config = app.config();
                Ok(FontAssets::from_manifest(&config.app.base_path, config.app.debug))
            });
            app.singleton_as(async |_app| Ok(Arc::new(StripePaymentGateway::from_config()) as Arc<dyn PaymentGateway>));
            app.singleton_as(async |app| {
                Ok(Arc::new(TwilioSmsGateway::from_config(app.config())) as Arc<dyn SmsGateway>)
            });
        })
        .with_views(|views, config| {
            let shop_config = config.section::<ShopConfig>();
            let turnstile = config.section::<TurnstileConfig>();
            let turnstile_enabled = turnstile.is_enabled();
            let turnstile_site_key = turnstile_enabled
                .then(|| {
                    turnstile
                        .site_key
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                })
                .flatten();
            let meta_pixel_id = config
                .section::<MetaConfig>()
                .pixel_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);

            views
                .share("shop", pages::shop_context(config))
                .share("site_url", shop_config.canonical_url())
                .share("drop_poll_ms", shop_config.drop_poll_ms)
                .share("turnstile_enabled", turnstile_enabled)
                .share("turnstile_site_key", turnstile_site_key)
                .share("turnstile_field", Turnstile::FIELD)
                .share("consent_wording", Subscriber::CONSENT_WORDING)
                .share("meta_pixel_id", meta_pixel_id)
                .share("ad_tracking", true)
                .share("meta_events", Vec::<serde_json::Value>::new())
                .share("extra_scripts", Vec::<String>::new())
                .share("drop_status_url", Option::<String>::None);
        })
        .with_head(|head, config| {
            let site_url = config.section::<ShopConfig>().canonical_url();
            let og_image = format!("{site_url}{}", shop::OG_IMAGE_PATH);

            head.defaults(
                Head::new()
                    .title(shop::NAME)
                    .title_template(format!("%s | {}", shop::NAME))
                    .description(shop::BRAND_SHORT_DESCRIPTION)
                    .canonical()
                    .robots([Robots::Index, Robots::Follow])
                    .meta("author", shop::NAME)
                    .apple_touch_icon(Icon::new("/apple-touch-icon.png").sizes("180x180"))
                    .icon(Icon::new("/favicon-32x32.png").mime(ImageType::Png).sizes("32x32"))
                    .icon(Icon::new("/favicon-16x16.png").mime(ImageType::Png).sizes("16x16"))
                    .icon(Icon::new("/favicon.ico").mime(ImageType::Ico))
                    .manifest("/site.webmanifest")
                    .theme_color("#1a2e1a")
                    .meta("apple-mobile-web-app-title", shop::NAME)
                    .og_type(OgType::Website)
                    .og_image(
                        OgImage::new(og_image)
                            .alt(shop::OG_IMAGE_ALT)
                            .size(shop::OG_IMAGE_WIDTH, shop::OG_IMAGE_HEIGHT),
                    )
                    .og_site_name(shop::NAME)
                    .og_locale("en_AU")
                    .twitter_card(TwitterCard::SummaryLargeImage)
                    .meta("geo.region", "AU-VIC")
                    .meta("geo.placename", shop::LOCATION_LOCALITY),
            );

            head.errors(Head::new().robots([Robots::NoIndex, Robots::Follow]));
            head.error(
                404,
                Head::new()
                    .title("Page Not Found")
                    .description("The page you were looking for could not be found."),
            );
            head.error(
                419,
                Head::new()
                    .title("This Page Has Expired")
                    .description("This page has been open too long."),
            );
            head.error(
                429,
                Head::new()
                    .title("Too Many Tries")
                    .description("Too many tries in a short time."),
            );
            head.error(500, Head::new().title("Something Went Wrong"));
            head.error(503, Head::new().title("Back Shortly"));
        })
}

pub fn create() -> Application {
    configure().create()
}
