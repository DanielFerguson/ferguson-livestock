use std::sync::atomic::{AtomicUsize, Ordering};

use app::http::middleware::marketing_response_cache;
use app::http::middleware::remember_ad_campaign::remember_ad_campaign;
use app::http::middleware::remember_meta_ad_click::remember_meta_ad_click;
use laravel::http::{Request, StatusCode};
use laravel::routing::Router;
use laravel::testing::prelude::*;
use laravel::view::Html;

const SITE_URL: &str = "https://fergusonlivestock.com.au";
static HITS: AtomicUsize = AtomicUsize::new(0);
static REDIS_HITS: AtomicUsize = AtomicUsize::new(0);

fn register_cache_routes(route: &mut Router, counter: &'static AtomicUsize) {
    route
        .middleware(marketing_response_cache::marketing_response_cache)
        .group(move |route| {
            route.get("/", move |request: Request| async move {
                let count = counter.fetch_add(1, Ordering::SeqCst) + 1;
                let token = request
                    .session()
                    .map(laravel::session::Session::token)
                    .unwrap_or_default();
                Html::raw(format!("<html><body>hits={count};csrf={token}</body></html>")).into_response()
            });

            route.get("/with-cookie", move || async move {
                let count = counter.fetch_add(1, Ordering::SeqCst) + 1;
                Html::raw(format!("<html><body>cookie_hits={count}</body></html>"))
                    .with_header("set-cookie", "visitor_secret=abc; Path=/")
            });

            route.get("/missing", move || async move {
                counter.fetch_add(1, Ordering::SeqCst);
                (StatusCode::NOT_FOUND, Html::raw("missing"))
            });

            route.post("/submit", || async { "ok" });
        });
}

fn cache_app() -> Application {
    app::testing::configure_slice()
        .with_envs([("APP_URL", SITE_URL), ("SHOP_URL", SITE_URL)])
        .with_routing(|routing, _| {
            routing
                .web(|route: &mut Router| register_cache_routes(route, &HITS))
                .web(app::http::handlers::admin::routes);
        })
        .create()
}

fn redis_cache_app() -> Application {
    let prefix = format!("fl_test_rc_{}_", uuid::Uuid::new_v4().simple());
    app::testing::configure_slice()
        .with_envs([
            ("APP_URL", SITE_URL),
            ("SHOP_URL", SITE_URL),
            ("CACHE_STORE", "redis"),
            ("CACHE_PREFIX", prefix.as_str()),
            ("META_PIXEL_ID", "1234567890"),
        ])
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(remember_meta_ad_click).append(remember_ad_campaign);
            });
        })
        .with_routing(|routing, _| {
            routing
                .web(|route: &mut Router| register_cache_routes(route, &REDIS_HITS))
                .web(app::http::handlers::admin::routes);
        })
        .create()
}

#[laravel::test(app = cache_app)]
async fn caches_get_200_ignores_query_swaps_csrf_strips_cookies_and_clears_via_version(
    app: Application,
) -> laravel::Result<()> {
    HITS.store(0, Ordering::SeqCst);

    // First hit misses cache and renders hits=1 with visitor A's CSRF token
    let first = app.get("/").await;
    first.assert_ok();
    first.assert_see("hits=1");
    assert_eq!(HITS.load(Ordering::SeqCst), 1);
    let first_csrf = first
        .text()
        .split("csrf=")
        .nth(1)
        .and_then(|rest| rest.split('<').next())
        .unwrap_or_default()
        .to_owned();
    assert!(!first_csrf.is_empty());

    // Second hit (new visitor B session + tracking query string) serves cached hits=1 with visitor B's own CSRF token
    let second = app.get("/?fbclid=xyz123").await;
    second.assert_ok();
    second.assert_see("hits=1");
    assert_eq!(HITS.load(Ordering::SeqCst), 1);
    let second_csrf = second
        .text()
        .split("csrf=")
        .nth(1)
        .and_then(|rest| rest.split('<').next())
        .unwrap_or_default()
        .to_owned();
    assert!(!second_csrf.is_empty());
    assert_ne!(
        first_csrf, second_csrf,
        "cached HTML must swap the visitor's own CSRF token"
    );

    // Session with validation errors bypasses cache
    let errored = app
        .get("/")
        .with_session(json!({ "errors": { "first_name": ["Required"] } }))
        .await;
    errored.assert_ok();
    errored.assert_see("hits=2");
    assert_eq!(HITS.load(Ordering::SeqCst), 2);

    // Clearing via version key invalidates immediately
    marketing_response_cache::clear().await?;
    let third = app.get("/").await;
    third.assert_ok();
    third.assert_see("hits=3");
    assert_eq!(HITS.load(Ordering::SeqCst), 3);

    // Set-Cookie header stripped from cached response on both miss and hit
    let cookie_first = app.get("/with-cookie").await;
    cookie_first.assert_ok();
    cookie_first.assert_see("cookie_hits=4");
    assert!(
        cookie_first.cookie("visitor_secret").is_none(),
        "Set-Cookie emitted by origin handler must be stripped by MarketingResponseCache"
    );

    let cookie_second = app.get("/with-cookie").await;
    cookie_second.assert_ok();
    cookie_second.assert_see("cookie_hits=4");
    assert!(cookie_second.cookie("visitor_secret").is_none());

    // Non-200 and POST bypass cache
    app.get("/missing").await.assert_status(StatusCode::NOT_FOUND);
    app.get("/missing").await.assert_status(StatusCode::NOT_FOUND);
    assert_eq!(HITS.load(Ordering::SeqCst), 6);

    app.post("/submit")
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test(app = redis_cache_app)]
async fn redis_cache_serves_hits_clears_via_version_and_preserves_outer_tracking_cookies(
    app: Application,
) -> laravel::Result<()> {
    REDIS_HITS.store(0, Ordering::SeqCst);

    let first = app.get("/").await;
    first.assert_ok();
    first.assert_see("hits=1");
    assert_eq!(REDIS_HITS.load(Ordering::SeqCst), 1);

    let cached_hit = app
        .get("/?fbclid=RedisClick_99&utm_source=meta&utm_medium=paid&utm_campaign=autumn")
        .await;
    cached_hit.assert_ok();
    cached_hit.assert_see("hits=1");
    assert_eq!(REDIS_HITS.load(Ordering::SeqCst), 1);
    assert!(cached_hit.cookie("_fbc").is_some_and(|c| c.ends_with(".RedisClick_99")));
    assert!(cached_hit.cookie("fl_campaign").is_some_and(|c| c.contains("meta")));

    marketing_response_cache::clear().await?;
    let after_clear = app.get("/").await;
    after_clear.assert_ok();
    after_clear.assert_see("hits=2");
    assert_eq!(REDIS_HITS.load(Ordering::SeqCst), 2);

    Ok(())
}
