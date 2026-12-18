use app::http::middleware::marketing_response_cache;
use app::models::{McpToken, User, WebauthnCredential};
use app::support::public_pages::PublicPages;
use laravel::db;
use laravel::http::client::{self, FakeResponse, Request};
use laravel::testing::prelude::*;
use serde_json::json;

fn cli_app() -> Application {
    app::testing::configure()
        .with_envs([
            ("SHOP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
        ])
        .create()
}

fn with_security_headers(resp: FakeResponse) -> FakeResponse {
    resp.header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "strict-origin-when-cross-origin")
        .header("Permissions-Policy", "geolocation=()")
        .header("X-Frame-Options", "DENY")
        .header("Strict-Transport-Security", "max-age=31536000")
}

fn respond_for_site(request: &Request, base: &str, staging: bool, include_staging_noindex: bool) -> FakeResponse {
    let url = request.url();
    let main = "https://fergusonlivestock.com.au";

    if url == "https://www.fergusonlivestock.com.au/" {
        return client::response()
            .status(301)
            .header("location", "https://fergusonlivestock.com.au/");
    }

    if url == format!("{base}/our-story/") {
        return client::response()
            .status(301)
            .header("location", &format!("{base}/our-story"));
    }

    if url == format!("{base}/delivery-and-refunds") {
        return client::response()
            .status(301)
            .header("location", &format!("{base}/delivery#refunds"));
    }

    if url == format!("{base}/sitemap-index.xml") {
        return client::response().status(200).body(
            "<sitemapindex><sitemap><loc>https://fergusonlivestock.com.au/sitemap-0.xml</loc></sitemap></sitemapindex>",
        );
    }

    if url == format!("{base}/sitemap-0.xml") {
        let mut locs = String::new();
        for path in PublicPages::INDEXABLE {
            locs.push_str(&format!("<url><loc>{}</loc></url>", PublicPages::sitemap_url(path)));
        }
        return client::response().status(200).body(format!("<urlset>{locs}</urlset>"));
    }

    if url == format!("{base}/robots.txt") {
        return client::response().status(200).body(format!(
            "User-agent: *\nDisallow: /admin\nSitemap: {main}/sitemap-index.xml\n"
        ));
    }

    if url == format!("{base}/api/drop") {
        return client::response()
            .status(200)
            .json(json!({ "server_time": "2026-10-15T01:00:00Z" }));
    }

    if url == format!("{base}/up") {
        return client::response().status(200).body("OK");
    }

    for path in PublicPages::INDEXABLE {
        if url == format!("{base}{path}") {
            let mut resp = with_security_headers(client::response().status(200).body(format!(
                "<html><head><link rel=\"canonical\" href=\"{main}{path}\"></head></html>"
            )));
            if staging && include_staging_noindex {
                resp = resp.header("X-Robots-Tag", "noindex, nofollow");
            }
            return resp;
        }
    }

    for path in PublicPages::NOINDEX {
        if url == format!("{base}{path}") {
            let mut resp = with_security_headers(client::response().status(200).body(format!(
                "<html><head><link rel=\"canonical\" href=\"{main}{path}\"><meta name=\"robots\" content=\"noindex, nofollow\"></head></html>"
            )));
            if staging && include_staging_noindex {
                resp = resp.header("X-Robots-Tag", "noindex, nofollow");
            }
            return resp;
        }
    }

    client::response().status(404)
}

#[laravel::test(app = cli_app)]
async fn mcp_create_token_creates_hashed_admin_token_and_validates_inputs(app: Application) -> laravel::Result<()> {
    // Fails when admin user does not exist yet
    app.command("mcp:create-token \"Claude Code\"").await.assert_failed();
    assert_eq!(McpToken::query().count().await?, 0);

    let admin = User::factory().admin().create().await?;

    // Rejects invalid --days=0 and blank name
    app.command("mcp:create-token \"Claude Code\" --days=0")
        .await
        .assert_failed();
    app.command("mcp:create-token \"   \"").await.assert_failed();
    assert_eq!(McpToken::query().count().await?, 0);

    // Creates token with expiry and never-expiring token
    app.command("mcp:create-token \"Claude Code\" --days=30")
        .await
        .assert_successful();
    app.command("mcp:create-token \"Permanent Tool\"")
        .await
        .assert_successful();

    let timed = McpToken::query()
        .filter(McpToken::name.eq("Claude Code"))
        .first_or_fail()
        .await?;
    assert_eq!(timed.user_id, admin.id);
    assert!(timed.expires_at.is_some());
    assert!(timed.revoked_at.is_none());

    let permanent = McpToken::query()
        .filter(McpToken::name.eq("Permanent Tool"))
        .first_or_fail()
        .await?;
    assert!(permanent.expires_at.is_none());

    Ok(())
}

#[laravel::test(app = cli_app)]
async fn mcp_revoke_token_revokes_by_id_name_or_all(app: Application) -> laravel::Result<()> {
    let admin = User::factory().admin().create().await?;
    let (token_a, _) = McpToken::issue(&admin, "Token A", None).await?;
    let (token_b, _) = McpToken::issue(&admin, "Token B", None).await?;
    let (token_c, _) = McpToken::issue(&admin, "Token C", None).await?;

    // Missing target fails
    app.command("mcp:revoke-token does-not-exist").await.assert_failed();

    // Revoke by numeric id
    app.command(&format!("mcp:revoke-token {}", token_a.id))
        .await
        .assert_successful();
    assert!(McpToken::find_or_fail(token_a.id).await?.revoked_at.is_some());
    assert!(McpToken::find_or_fail(token_b.id).await?.revoked_at.is_none());

    // Revoke by name
    app.command("mcp:revoke-token \"Token B\"").await.assert_successful();
    assert!(McpToken::find_or_fail(token_b.id).await?.revoked_at.is_some());
    assert!(McpToken::find_or_fail(token_c.id).await?.revoked_at.is_none());

    // Revoke --all
    app.command("mcp:revoke-token --all").await.assert_successful();
    assert!(McpToken::find_or_fail(token_c.id).await?.revoked_at.is_some());

    Ok(())
}

#[laravel::test(app = cli_app)]
async fn site_check_command_passes_for_production_and_checks_staging_noindex(app: Application) -> laravel::Result<()> {
    // Production site passing all checks
    let prod_http = client::fake().with("*", |request: &Request| {
        respond_for_site(request, "https://fergusonlivestock.com.au", false, false)
    });

    app.command("site:check https://fergusonlivestock.com.au")
        .await
        .assert_successful();
    drop(prod_http);

    // Staging site with X-Robots-Tag: noindex passes (and skips www redirect)
    let staging_ok_http = client::fake().with("*", |request: &Request| {
        respond_for_site(request, "https://staging.fergusonlivestock.com.au", true, true)
    });

    app.command("site:check https://staging.fergusonlivestock.com.au --staging")
        .await
        .assert_successful();
    drop(staging_ok_http);

    // Staging site missing X-Robots-Tag: noindex fails
    let staging_bad_http = client::fake().with("*", |request: &Request| {
        respond_for_site(request, "https://staging.fergusonlivestock.com.au", true, false)
    });

    app.command("site:check https://staging.fergusonlivestock.com.au --staging")
        .await
        .assert_failed();
    drop(staging_bad_http);

    Ok(())
}

#[laravel::test(app = cli_app)]
async fn response_cache_clear_command_bumps_cache_version(app: Application) -> laravel::Result<()> {
    let before = laravel::cache::get::<i64>(marketing_response_cache::VERSION_KEY)
        .await?
        .unwrap_or(0);

    app.command("response-cache:clear")
        .await
        .assert_successful()
        .assert_error_output_contains("Marketing response cache cleared.");

    let after = laravel::cache::get::<i64>(marketing_response_cache::VERSION_KEY)
        .await?
        .unwrap_or(0);

    assert_eq!(after, before + 1);

    Ok(())
}

#[laravel::test(app = cli_app)]
async fn prepare_rust_cutover_upgrades_php_schema_and_is_idempotent(app: Application) -> laravel::Result<()> {
    // On an already-migrated Rust database, the command is a safe no-op.
    app.command("db:prepare-rust-cutover --force")
        .await
        .assert_successful()
        .assert_error_output_contains("already prepared");

    // Simulate a live PHP Laravel database: unreadable PHP-encrypted MFA fields, PHP framework tables,
    // missing Rust-only tables, and PHP-style migration records.
    let admin = User::factory().admin().create().await?;
    db::query!(
        "UPDATE users
         SET app_authentication_secret = 'legacy-php-ciphertext',
             app_authentication_recovery_codes = 'legacy-php-recovery-codes'
         WHERE id = {admin.id}"
    )
    .update()
    .await?;

    db::query!("DROP TABLE IF EXISTS awards, webauthn_credentials, workflow_attributes, workflow_resumes, workflow_waits, workflow_steps, workflow_runs")
        .statement()
        .await?;
    db::query!("DROP TABLE IF EXISTS job_batch_jobs, job_batches, failed_jobs, jobs, cache_locks, cache, sessions")
        .statement()
        .await?;
    db::query!(
        "CREATE TABLE sessions (
            id varchar(255) primary key,
            user_id bigint,
            ip_address varchar(45),
            user_agent text,
            payload text not null,
            last_activity integer not null
        )"
    )
    .statement()
    .await?;
    db::query!(
        "CREATE TABLE failed_jobs (
            id bigserial primary key,
            uuid varchar(255) unique not null,
            connection text not null,
            queue text not null,
            payload text not null,
            exception text not null,
            failed_at timestamp not null default current_timestamp
        )"
    )
    .statement()
    .await?;
    db::query!("DELETE FROM migrations").statement().await?;
    db::query!(
        "INSERT INTO migrations (migration, batch) VALUES
            ('0001_01_01_000000_create_users_table', 1),
            ('2026_09_28_004118_create_products_table', 1)"
    )
    .insert()
    .await?;

    // Running User::find before cutover would fail decrypting legacy PHP ciphertext.
    assert!(User::find(admin.id).await.is_err());

    app.command("db:prepare-rust-cutover --force")
        .await
        .assert_successful()
        .assert_error_output_contains("Prepared database for Laravel for Rust");

    // Legacy MFA ciphertext is cleared, so User loads cleanly.
    let loaded = User::find_or_fail(admin.id).await?;
    assert!(loaded.app_authentication_secret.is_none());
    assert!(loaded.app_authentication_recovery_codes.is_none());

    // New Rust tables and replaced framework tables are usable.
    assert_eq!(WebauthnCredential::query().count().await?, 0);
    let workflow_count = db::query!("SELECT COUNT(*) FROM workflow_runs")
        .scalar::<i64>()
        .await?
        .unwrap_or(-1);
    assert_eq!(workflow_count, 0);
    let failed_jobs_has_job_id = db::query!(
        "SELECT EXISTS(
            SELECT 1 FROM information_schema.columns
            WHERE table_name = 'failed_jobs' AND column_name = 'job_id'
        )"
    )
    .scalar::<bool>()
    .await?
    .unwrap_or(false);
    assert!(failed_jobs_has_job_id);

    // Pending migrations must apply without recreating existing tables.
    app.command("migrate --force").await.assert_successful();
    app.assert_database_count("awards", 39).await;

    // Re-running cutover is a clean no-op.
    app.command("db:prepare-rust-cutover --force")
        .await
        .assert_successful()
        .assert_error_output_contains("already prepared");

    Ok(())
}
