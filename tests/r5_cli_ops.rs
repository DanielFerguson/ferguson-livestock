use app::models::{McpToken, User};
use app::support::public_pages::PublicPages;
use laravel::http::client::{self, FakeResponse, Request};
use laravel::testing::prelude::*;
use serde_json::json;

fn cli_app() -> Application {
    app::testing::configure_slice()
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
