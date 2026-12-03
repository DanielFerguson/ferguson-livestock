use app::config::shop;
use app::http::handlers::{drop_status, early_access, order_page, pages, sitemaps, waitlist};
use app::http::middleware::prevent_indexing::{PreventIndexing, PreventIndexingOutsideProduction};
use app::http::middleware::redirect_short_domain::RedirectShortDomain;
use app::http::middleware::remember_ad_campaign::RememberAdCampaign;
use app::http::middleware::remember_meta_ad_click::RememberMetaAdClick;
use app::http::middleware::remove_trailing_slash::RemoveTrailingSlash;
use app::http::middleware::security_headers::SecurityHeaders;
use app::jobs::send_meta_event::SendMetaEvent;
use app::jobs::send_sign_up_confirmation::SendSignUpConfirmation;
use app::models::{Drop, DropItem, Product, Subscriber};
use app::seeders;
use app::support::responsive_images::ResponsiveImages;
use laravel::http::{MiddlewareConfig, StatusCode, client};
use laravel::model::create;
use laravel::queue;
use laravel::routing::Router;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

const SITE_URL: &str = "https://fergusonlivestock.com.au";
const SHORT_DOMAIN: &str = "fergs.au";

fn configure_storefront_middleware(middleware: &mut MiddlewareConfig) {
    middleware
        .remove::<laravel::http::middleware::SecurityHeaders>()
        .prepend(PreventIndexingOutsideProduction)
        .prepend(RemoveTrailingSlash)
        .prepend(RedirectShortDomain)
        .prepend(SecurityHeaders)
        .web(|web| {
            web.append(RememberMetaAdClick).append(RememberAdCampaign);
        });
}

fn register_storefront_web(route: &mut Router) {
    route.get("/", pages::home);
    route.get("/beef-boxes", pages::beef_boxes);
    route.get("/our-story", pages::our_story);
    route.get("/delivery", pages::delivery);
    route.get("/faq", pages::faq);
    route.get("/contact", pages::contact);
    route.get("/privacy", pages::privacy);
    route.get("/thank-you", pages::thank_you);
    route.get("/farm", pages::farm);
    route.get("/sitemap-index.xml", sitemaps::index);
    route.get("/sitemap-0.xml", sitemaps::show);
    route.permanent_redirect("/delivery-and-refunds", "/delivery#refunds");
    route.post("/waitlist", waitlist::store);

    route.get("/order", order_page::show).middleware(PreventIndexing);
    route
        .get("/early/{token}", early_access::show)
        .middleware(PreventIndexing);
    route
        .get("/early/{token}/stock", early_access::stock)
        .middleware(PreventIndexing);

    route.get("/test-err/{code}", |Params(code): Params<u16>| async move {
        let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        laravel::abort_if(true, status)?;
        Ok::<_, laravel::Error>("")
    });
}

fn register_storefront_api(route: &mut Router) {
    route.get("/drop", drop_status::show);
}

fn storefront_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_URL", SITE_URL),
            ("SHOP_URL", SITE_URL),
            ("SHOP_SHORT_DOMAIN", SHORT_DOMAIN),
            ("TWILIO_ACCOUNT_SID", "AC_test_sid"),
            ("TWILIO_FROM_NUMBER", "+61400000000"),
            ("META_PIXEL_ID", "1234567890"),
            ("META_CONVERSIONS_API_TOKEN", "meta_token_123"),
        ])
        .with_routing(|routing, _| {
            routing.web(register_storefront_web).api(register_storefront_api);
        })
        .with_middleware(|middleware, _| configure_storefront_middleware(middleware))
        .with_errors(|errors, _| {
            errors.respond(|response, _error, request| {
                pages::render_error_response(response.status(), request).unwrap_or(response)
            });
        })
        .create()
}

fn production_storefront_app() -> Application {
    let test_database_url = std::env::var("TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| "postgres://root@127.0.0.1:5432/ferguson_livestock_testing".to_owned());

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_services(|app| {
            app.singleton(async |app| ResponsiveImages::from_manifest(&app.config().app.base_path));
        })
        .with_envs([
            ("APP_ENV", "production"),
            ("APP_URL", SITE_URL),
            ("SHOP_URL", SITE_URL),
            ("SHOP_SHORT_DOMAIN", SHORT_DOMAIN),
            ("CACHE_STORE", "memory"),
            ("DB_CONNECTION", "postgres"),
            ("DATABASE_URL", test_database_url.as_str()),
            ("SESSION_DRIVER", "memory"),
            ("QUEUE_CONNECTION", "sync"),
        ])
        .with_routing(|routing, _| {
            routing.web(register_storefront_web).api(register_storefront_api);
        })
        .with_middleware(|middleware, _| configure_storefront_middleware(middleware))
        .create()
}

fn turnstile_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_URL", SITE_URL),
            ("SHOP_URL", SITE_URL),
            ("TURNSTILE_SITE_KEY", "site_key_123"),
            ("TURNSTILE_SECRET_KEY", "secret_key_123"),
        ])
        .with_routing(|routing, _| {
            routing.web(register_storefront_web);
        })
        .with_middleware(|middleware, _| configure_storefront_middleware(middleware))
        .create()
}

#[laravel::test(app = storefront_app)]
async fn marketing_pages_render_with_seo_images_and_security_headers(app: Application) -> laravel::Result<()> {
    app.seed(seeders::demo_drop).await;

    for (path, expected_heading) in [
        ("/", "Raised here."),
        ("/beef-boxes", "Straightforward sizes. Honest value."),
        ("/our-story", "Two young farmers building something of their own."),
        ("/delivery", "Delivery with a farmer at the other end."),
        ("/faq", "Frequently asked questions"),
        ("/contact", "Questions? You’ll reach Daniel or Tahlia."),
        ("/privacy", "Privacy"),
    ] {
        let response = app.get(path).await;
        response.assert_ok();
        response.assert_see(expected_heading);
        response.assert_see("<link rel=\"canonical\" href=\"https://fergusonlivestock.com.au");
        response.assert_see("<meta name=\"geo.region\" content=\"AU-VIC\">");
        response.assert_see("<meta name=\"geo.placename\" content=\"Snake Valley\">");
        response.assert_see("<script type=\"application/ld+json\">");
        response.assert_header("x-frame-options", "DENY");
        response.assert_header("x-content-type-options", "nosniff");
        response.assert_header("referrer-policy", "strict-origin-when-cross-origin");
        response.assert_header("strict-transport-security", "max-age=63072000");
        response.assert_header("x-robots-tag", "noindex, nofollow");
    }

    let home = app.get("/").await;
    home.assert_see("<picture>");
    home.assert_see("image/avif");
    home.assert_see(".webp");
    home.assert_see("data-drop-status=");
    home.assert_see("name=\"_token\"");

    let delivery_redirect = app.get("/delivery-and-refunds").await;
    delivery_redirect.assert_status(StatusCode::MOVED_PERMANENTLY);
    delivery_redirect.assert_redirect_to("/delivery#refunds");

    let farm_redirect = app.get("/farm").await;
    farm_redirect.assert_redirect_to(shop::LOCATION_MAP_URL);

    Ok(())
}

#[laravel::test(app = production_storefront_app)]
async fn production_only_sends_noindex_header_on_private_routes(app: Application) -> laravel::Result<()> {
    let home = app.get("/").await;
    home.assert_ok();
    assert!(
        home.header("x-robots-tag").is_none(),
        "public page should not emit X-Robots-Tag in production"
    );

    let order = app.get("/order").await;
    order.assert_ok();
    order.assert_header("x-robots-tag", "noindex, nofollow");

    Ok(())
}

#[laravel::test(app = storefront_app)]
async fn sitemaps_return_xml_with_all_public_urls(app: Application) -> laravel::Result<()> {
    let index = app.get("/sitemap-index.xml").await;
    index.assert_ok();
    index.assert_header("content-type", "application/xml");
    index.assert_see("<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">");
    index.assert_see("https://fergusonlivestock.com.au/sitemap-0.xml");

    let pages_xml = app.get("/sitemap-0.xml").await;
    pages_xml.assert_ok();
    pages_xml.assert_header("content-type", "application/xml");
    for path in [
        "/",
        "/beef-boxes",
        "/our-story",
        "/delivery",
        "/faq",
        "/contact",
        "/privacy",
    ] {
        let suffix = if path == "/" { "" } else { path };
        pages_xml.assert_see(&format!("<loc>https://fergusonlivestock.com.au{suffix}</loc>"));
    }

    Ok(())
}

#[laravel::test(app = storefront_app)]
async fn trailing_slashes_short_domain_and_tracking_cookies_work(app: Application) -> laravel::Result<()> {
    let stripped = app.get("/beef-boxes/?utm_source=meta").await;
    stripped.assert_status(StatusCode::MOVED_PERMANENTLY);
    stripped.assert_redirect_to("/beef-boxes?utm_source=meta");

    let short_order = app.get("/abc1234567890def").header("host", SHORT_DOMAIN).await;
    short_order.assert_redirect_to("https://fergusonlivestock.com.au/orders/abc1234567890def");

    let short_other = app.get("/unknown/path").header("host", SHORT_DOMAIN).await;
    short_other.assert_redirect_to(SITE_URL);

    let with_fbclid = app
        .get("/?fbclid=AbCd_123-xyz&utm_source=Facebook&utm_medium=Paid_Social&utm_campaign=Spring_Drop")
        .await;
    with_fbclid.assert_ok();

    let fbc_cookie = with_fbclid.cookie("_fbc").expect("_fbc cookie should be set");
    assert!(fbc_cookie.starts_with("fb.1."));
    assert!(fbc_cookie.ends_with(".AbCd_123-xyz"));

    let campaign_cookie = with_fbclid
        .cookie("fl_campaign")
        .expect("fl_campaign cookie should be set");
    assert!(campaign_cookie.contains("facebook"));

    Ok(())
}

#[laravel::test(app = storefront_app)]
async fn waitlist_validates_stores_subscribers_handles_honeypot_and_rate_limits(
    app: Application,
) -> laravel::Result<()> {
    let fake_queue = queue::fake();

    // Validation error -> back to #waitlist with named error bag
    let invalid = app
        .post("/waitlist")
        .header("sec-fetch-site", "same-origin")
        .form([
            ("first_name", ""),
            ("phone", "not-a-phone"),
            ("postcode", "99"),
            ("sms_consent", ""),
        ])
        .await;
    invalid.assert_redirect_to("https://fergusonlivestock.com.au/#waitlist");
    assert_eq!(Subscriber::query().count().await?, 0);

    let after_invalid = app.get("/").with_cookies_from(&invalid).await;
    after_invalid.assert_ok();
    after_invalid.assert_see("Please check the details below.");
    after_invalid.assert_see("Please tell us your first name.");

    // Honeypot filled -> silent redirect without creating subscriber
    let bot = app
        .post("/waitlist")
        .header("sec-fetch-site", "same-origin")
        .form([
            ("first_name", "Bot"),
            ("phone", "0412 345 678"),
            ("postcode", "3350"),
            ("sms_consent", "1"),
            ("website", "https://spam.example"),
        ])
        .await;
    bot.assert_redirect_to("/thank-you");
    assert_eq!(Subscriber::query().count().await?, 0);

    // Valid new subscriber
    let response = app
        .post("/waitlist")
        .header("sec-fetch-site", "same-origin")
        .form([
            ("first_name", "Sarah"),
            ("phone", "0412 345 678"),
            ("postcode", "3350"),
            ("sms_consent", "1"),
        ])
        .await;
    response.assert_redirect_to("/thank-you");

    let subscriber = Subscriber::query().first_or_fail().await?;
    assert_eq!(subscriber.first_name.as_deref(), Some("Sarah"));
    assert_eq!(subscriber.phone, "+61412345678");
    assert_eq!(subscriber.postcode.as_deref(), Some("3350"));

    fake_queue.assert_pushed_times::<SendSignUpConfirmation>(1);
    fake_queue.assert_pushed_times::<SendMetaEvent>(1);

    let thank_you = app.get("/thank-you").with_cookies_from(&response).await;
    thank_you.assert_ok();
    thank_you.assert_see("Thanks for joining, Sarah!");
    thank_you.assert_see("noindex, follow");

    // Rate limit kicks in on 6th attempt from same IP (1 invalid + 1 bot + 1 valid + 2 valid = 5 -> 6th throttles)
    for _ in 0..2 {
        let ok = app
            .post("/waitlist")
            .header("sec-fetch-site", "same-origin")
            .form([
                ("first_name", "Sarah"),
                ("phone", "0412 345 678"),
                ("postcode", "3350"),
                ("sms_consent", "1"),
            ])
            .await;
        ok.assert_redirect_to("/thank-you");
    }

    let throttled = app
        .post("/waitlist")
        .header("sec-fetch-site", "same-origin")
        .form([
            ("first_name", "Sarah"),
            ("phone", "0412 345 678"),
            ("postcode", "3350"),
            ("sms_consent", "1"),
        ])
        .await;
    throttled.assert_redirect_to("https://fergusonlivestock.com.au/#waitlist");

    Ok(())
}

#[laravel::test(app = turnstile_app)]
async fn waitlist_verifies_turnstile_when_enabled(app: Application) -> laravel::Result<()> {
    let _fake_http = client::fake().with("challenges.cloudflare.com/*", serde_json::json!({ "success": false }));

    let failed = app
        .post("/waitlist")
        .header("sec-fetch-site", "same-origin")
        .form([
            ("first_name", "Sarah"),
            ("phone", "0412 345 678"),
            ("postcode", "3350"),
            ("sms_consent", "1"),
            ("cf-turnstile-response", "bad-token"),
        ])
        .await;
    failed.assert_redirect_to("https://fergusonlivestock.com.au/#waitlist");
    assert_eq!(Subscriber::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = storefront_app)]
async fn order_page_early_access_and_drop_status_api_render_stock(app: Application) -> laravel::Result<()> {
    // Between drops
    let empty_order = app.get("/order").await;
    empty_order.assert_ok();
    empty_order.assert_see("The next drop is being prepared.");
    empty_order.assert_see("Join the wait list");

    // Seed live drop (advance past 1s DropSnapshot cache window)
    app.seed(seeders::demo_drop).await;
    app.travel(2.seconds());
    let order = app.get("/order").await;
    order.assert_ok();
    order.assert_see("data-order-form");
    order.assert_see_html("data-items=\"{&quot;");
    order.assert_see("order-form-");
    order.assert_see("Continue to payment");

    let api_drop = app.get("/api/drop").await;
    api_drop.assert_ok();
    api_drop.assert_header("cache-control", "public, max-age=1, s-maxage=1");
    api_drop.assert_see("beef-box-5kg");

    // Early access drop
    let product = Product::first_where(Product::slug.eq("beef-box-5kg"))
        .await?
        .expect("5kg box seeded");
    let early_drop = Drop::factory().scheduled().with_early_access().create().await?;
    let ea_token = early_drop.early_access_token.clone().expect("early access token set");
    create!(DropItem {
        drop: &early_drop,
        product: &product,
        price: 16_000_i32,
        stripe_price_id: "price_ea_test_1",
        quantity: Some(4_i32),
        available: Some(4_i32),
    })
    .await?;

    let ea_page = app.get(format!("/early/{ea_token}")).await;
    ea_page.assert_ok();
    ea_page.assert_see("Early access");
    ea_page.assert_see(&format!("/early/{ea_token}/stock"));
    ea_page.assert_see("<meta name=\"referrer\" content=\"strict-origin\">");

    let ea_stock = app.get(format!("/early/{ea_token}/stock")).await;
    ea_stock.assert_ok();
    ea_stock.assert_header("cache-control", "private, no-store");
    ea_stock.assert_see("beef-box-5kg");

    let invalid_ea = app.get("/early/wrong-token").await;
    invalid_ea.assert_not_found();

    // Custom error pages (404, 419, 429, 500, 503) render cleanly without Meta pixel
    let not_found = app.get("/missing-paddock").await;
    not_found.assert_not_found();
    not_found.assert_see("This page has wandered off.");
    not_found.assert_see("noindex, follow");
    not_found.assert_see("<meta name=\"referrer\" content=\"strict-origin\">");
    not_found.assert_dont_see("fbq(");

    for (code, expected_text) in [
        (419, "This page has expired."),
        (429, "Slow down a moment."),
        (500, "Something went wrong on our side."),
        (503, "We’ll be right back."),
    ] {
        let err_page = app.get(format!("/test-err/{code}")).await;
        err_page.assert_status(code);
        err_page.assert_see(expected_text);
        err_page.assert_see("noindex, follow");
        err_page.assert_dont_see("fbq(");
    }

    Ok(())
}
