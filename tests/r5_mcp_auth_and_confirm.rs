use std::sync::Arc;

use app::mcp::support::ConfirmationTokens;
use app::models::{Drop, DropItem, McpToken, Product, User};
use app::services::{FakePaymentGateway, PaymentGateway};
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};

fn mcp_app() -> Application {
    app::testing::configure_slice()
        .with_envs([("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au")])
        .with_routing(|routing, _| {
            routing
                .web(app::http::handlers::admin::routes)
                .routes(app::http::handlers::mcp::routes);
        })
        .create()
}

fn disabled_mcp_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
            ("MCP_ENABLED", "false"),
        ])
        .with_routing(|routing, _| {
            routing
                .web(app::http::handlers::admin::routes)
                .routes(app::http::handlers::mcp::routes);
        })
        .create()
}

fn rate_limited_mcp_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
            ("MCP_RATE_LIMIT", "2"),
        ])
        .with_routing(|routing, _| {
            routing
                .web(app::http::handlers::admin::routes)
                .routes(app::http::handlers::mcp::routes);
        })
        .create()
}

fn initialize_payload() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {
                "name": "ferguson-test",
                "version": "1.0.0"
            }
        }
    })
}

async fn call_tool(app: &Application, token: &str, name: &str, arguments: Value) -> TestResponse {
    app.post("/mcp/ferguson")
        .token(token)
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments
            }
        }))
        .await
}

#[laravel::test(app = mcp_app)]
async fn mcp_bearer_auth_rejects_invalid_tokens_and_touches_last_used_at(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    let other_user = User::factory().create().await?;

    let (active_token, active_plain) = McpToken::issue(&admin, "Claude Code", None).await?;
    let (mut revoked_token, revoked_plain) = McpToken::issue(&admin, "Revoked", None).await?;
    update!(revoked_token {
        revoked_at: laravel::now(),
    })
    .await?;
    let (_, expired_plain) =
        McpToken::issue(&admin, "Expired", Some(laravel::now().minus(1.hours()).timestamp())).await?;
    let (_, non_admin_plain) = McpToken::issue(&other_user, "NonAdmin", None).await?;

    // Missing header -> 401 with WWW-Authenticate
    let missing = app.post("/mcp/ferguson").json(initialize_payload()).await;
    missing.assert_unauthorized();
    missing.assert_header("www-authenticate", "Bearer");

    // Non-bearer / bad prefix / unknown -> 401
    app.post("/mcp/ferguson")
        .header("authorization", "Basic dXNlcjpwYXNz")
        .json(initialize_payload())
        .await
        .assert_unauthorized();

    app.post("/mcp/ferguson")
        .token("wrong_prefix_token")
        .json(initialize_payload())
        .await
        .assert_unauthorized();

    app.post("/mcp/ferguson")
        .token("flmcp_000000000000000000000000000000000000000000000000")
        .json(initialize_payload())
        .await
        .assert_unauthorized();

    // Revoked, expired, and non-admin tokens -> 401
    app.post("/mcp/ferguson")
        .token(&revoked_plain)
        .json(initialize_payload())
        .await
        .assert_unauthorized();

    app.post("/mcp/ferguson")
        .token(&expired_plain)
        .json(initialize_payload())
        .await
        .assert_unauthorized();

    app.post("/mcp/ferguson")
        .token(&non_admin_plain)
        .json(initialize_payload())
        .await
        .assert_unauthorized();

    assert!(active_token.last_used_at.is_none());

    // Valid admin token -> 200 and touches last_used_at
    let ok = app
        .post("/mcp/ferguson")
        .token(&active_plain)
        .json(initialize_payload())
        .await;
    ok.assert_ok();
    assert_eq!(ok.json()["result"]["serverInfo"]["name"], "Ferguson Livestock");

    let refreshed = McpToken::find_or_fail(active_token.id).await?;
    assert!(refreshed.last_used_at.is_some());

    Ok(())
}

#[laravel::test(app = disabled_mcp_app)]
async fn mcp_endpoint_returns_404_when_disabled(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    let (_, plain) = McpToken::issue(&admin, "Claude Code", None).await?;

    app.post("/mcp/ferguson")
        .token(&plain)
        .json(initialize_payload())
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test(app = rate_limited_mcp_app)]
async fn mcp_endpoint_enforces_rate_limit(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    let (_, plain) = McpToken::issue(&admin, "Claude Code", None).await?;

    app.post("/mcp/ferguson")
        .token(&plain)
        .json(initialize_payload())
        .await
        .assert_ok();
    app.post("/mcp/ferguson")
        .token(&plain)
        .json(initialize_payload())
        .await
        .assert_ok();

    let limited = app.post("/mcp/ferguson").token(&plain).json(initialize_payload()).await;
    limited.assert_status(429);

    Ok(())
}

#[laravel::test(app = mcp_app)]
async fn confirmation_tokens_enforce_single_use_fingerprint_actor_and_ttl(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    let (token_a, _) = McpToken::issue(&admin, "Actor A", None).await?;
    let (token_b, _) = McpToken::issue(&admin, "Actor B", None).await?;

    let previewed = json!({ "drop_id": 42, "title": "Spring Drop" });

    // Single-use consume
    let issued = ConfirmationTokens::issue("publish-drop", "drop:42", &previewed, Some(&token_a)).await?;
    assert!(!issued.is_empty());
    assert!(ConfirmationTokens::consume(&issued, "publish-drop", "drop:42", &previewed, Some(&token_a)).await?);
    assert!(!ConfirmationTokens::consume(&issued, "publish-drop", "drop:42", &previewed, Some(&token_a)).await?);

    // Fingerprint mismatch does not burn the token
    let mismatch_token = ConfirmationTokens::issue("publish-drop", "drop:42", &previewed, Some(&token_a)).await?;
    assert!(
        !ConfirmationTokens::consume(
            &mismatch_token,
            "publish-drop",
            "drop:42",
            &json!({ "drop_id": 42, "title": "Changed Title" }),
            Some(&token_a),
        )
        .await?
    );
    assert!(ConfirmationTokens::consume(&mismatch_token, "publish-drop", "drop:42", &previewed, Some(&token_a)).await?);

    // Action / subject mismatch does not burn the token
    let scope_token = ConfirmationTokens::issue("publish-drop", "drop:42", &previewed, Some(&token_a)).await?;
    assert!(!ConfirmationTokens::consume(&scope_token, "delete-drop", "drop:42", &previewed, Some(&token_a)).await?);
    assert!(!ConfirmationTokens::consume(&scope_token, "publish-drop", "drop:99", &previewed, Some(&token_a)).await?);
    assert!(ConfirmationTokens::consume(&scope_token, "publish-drop", "drop:42", &previewed, Some(&token_a)).await?);

    // Actor token mismatch does not burn the token
    let actor_token = ConfirmationTokens::issue("publish-drop", "drop:42", &previewed, Some(&token_a)).await?;
    assert!(!ConfirmationTokens::consume(&actor_token, "publish-drop", "drop:42", &previewed, Some(&token_b)).await?);
    assert!(!ConfirmationTokens::consume(&actor_token, "publish-drop", "drop:42", &previewed, None).await?);
    assert!(ConfirmationTokens::consume(&actor_token, "publish-drop", "drop:42", &previewed, Some(&token_a)).await?);

    // Expiration after 15 minute TTL
    let exp_token = ConfirmationTokens::issue("publish-drop", "drop:42", &previewed, Some(&token_a)).await?;
    app.travel(16.minutes());
    assert!(!ConfirmationTokens::consume(&exp_token, "publish-drop", "drop:42", &previewed, Some(&token_a)).await?);

    Ok(())
}

#[laravel::test(app = mcp_app)]
async fn http_two_step_confirmation_rejects_replay_stale_preview_and_wrong_actor(
    app: Application,
) -> laravel::Result<()> {
    let stripe = Arc::new(FakePaymentGateway::new());
    app.swap_as(Arc::clone(&stripe) as Arc<dyn PaymentGateway>);

    let admin = User::factory().admin().create().await?;
    let (_, plain_a) = McpToken::issue(&admin, "Actor A", None).await?;
    let (_, plain_b) = McpToken::issue(&admin, "Actor B", None).await?;

    let mut drop = Drop::factory().announced().create().await?;
    let product = Product::factory().beef_box(5).create().await?;
    DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &product)
        .state(|d, _| d.price(16_000).quantity(Some(5)).available(Some(5)))
        .create()
        .await?;

    let prep = call_tool(
        &app,
        &plain_a,
        "prepare-publish-drop",
        json!({ "drop_id": drop.id, "ignore_preflight_problems": true }),
    )
    .await;
    prep.assert_ok();
    let token = prep.json()["result"]["structuredContent"]["confirmation_token"]
        .as_str()
        .expect("confirmation_token")
        .to_owned();

    // Wrong actor cannot consume Actor A's token AND does not burn Actor A's token
    let wrong_actor = call_tool(
        &app,
        &plain_b,
        "publish-drop",
        json!({ "drop_id": drop.id, "confirmation_token": token, "ignore_preflight_problems": true }),
    )
    .await;
    wrong_actor.assert_ok();
    assert_eq!(wrong_actor.json()["result"]["isError"], true);

    let ok = call_tool(
        &app,
        &plain_a,
        "publish-drop",
        json!({ "drop_id": drop.id, "confirmation_token": token, "ignore_preflight_problems": true }),
    )
    .await;
    ok.assert_ok();
    assert_ne!(ok.json()["result"]["isError"], true);

    // Replay of already-used token fails
    let replay = call_tool(
        &app,
        &plain_a,
        "publish-drop",
        json!({ "drop_id": drop.id, "confirmation_token": token, "ignore_preflight_problems": true }),
    )
    .await;
    replay.assert_ok();
    assert_eq!(replay.json()["result"]["isError"], true);

    // Unpublish, prepare fresh token, mutate drop -> stale fingerprint rejected
    let unpub = call_tool(&app, &plain_a, "unpublish-drop", json!({ "drop_id": drop.id })).await;
    unpub.assert_ok();

    let prep2 = call_tool(
        &app,
        &plain_a,
        "prepare-publish-drop",
        json!({ "drop_id": drop.id, "ignore_preflight_problems": true }),
    )
    .await;
    prep2.assert_ok();
    let token2 = prep2.json()["result"]["structuredContent"]["confirmation_token"]
        .as_str()
        .expect("confirmation_token")
        .to_owned();

    update!(drop { name: "Mutated Name" }).await?;
    let stale = call_tool(
        &app,
        &plain_a,
        "publish-drop",
        json!({ "drop_id": drop.id, "confirmation_token": token2, "ignore_preflight_problems": true }),
    )
    .await;
    stale.assert_ok();
    assert_eq!(stale.json()["result"]["isError"], true);

    Ok(())
}
