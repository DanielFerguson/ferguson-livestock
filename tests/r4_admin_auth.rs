use std::sync::atomic::{AtomicU64, Ordering};

use app::models::{User, WebauthnCredential};
use laravel::db;
use laravel::db::sqlx::AssertSqlSafe;
use laravel::model::create;
use laravel::testing::prelude::*;

static ADMIN_TEST_DB_COUNTER: AtomicU64 = AtomicU64::new(0);

fn admin_testing_app() -> Application {
    app::testing::configure_slice()
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_URL", "https://fergusonlivestock.com.au"),
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
        ])
        .with_routing(|routing, _| {
            routing.web(app::http::handlers::admin::routes);
        })
        .create()
}

fn non_refresh_admin_app(env: &str, db_url: &str) -> Application {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<laravel::model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing.web(app::http::handlers::admin::routes);
        })
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", env),
            ("APP_DEBUG", "true"),
            ("APP_URL", "http://localhost:8000"),
            ("BCRYPT_ROUNDS", "4"),
            ("BROADCAST_CONNECTION", "discard"),
            ("CACHE_STORE", "memory"),
            ("DB_CONNECTION", "postgres"),
            ("FEATURE_STORE", "memory"),
            ("INERTIA_SSR", "false"),
            ("LOG_CHANNEL", "stderr"),
            ("MAIL_MAILER", "log"),
            ("OTEL_SDK_DISABLED", "true"),
            ("QUEUE_CONNECTION", "sync"),
            ("SEARCH_ENGINE", "database"),
            ("SESSION_DRIVER", "memory"),
            ("SHOP_ADMIN_EMAIL", "admin@fergusonlivestock.com.au"),
            ("SMS_SENDER", "log"),
            ("WORKFLOW_STORE", "memory"),
        ])
        .with_env("DATABASE_URL", db_url)
        .create()
}

struct EphemeralAdminDb {
    admin_url: String,
    db_name: String,
    db_url: String,
}

impl EphemeralAdminDb {
    async fn create() -> laravel::Result<Self> {
        let base = std::env::var("TEST_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .ok()
            .filter(|url| !url.trim().is_empty())
            .unwrap_or_else(|| "postgres://root@127.0.0.1:5432/ferguson_livestock_testing".to_owned());
        let (prefix, _) = base.rsplit_once('/').expect("DATABASE_URL must have database path");
        let seq = ADMIN_TEST_DB_COUNTER.fetch_add(1, Ordering::Relaxed);
        let db_name = format!("ferguson_livestock_r4_{}_{}", std::process::id(), seq);
        let admin_url = format!("{prefix}/postgres");
        let db_url = format!("{prefix}/{db_name}");

        let admin_pool = db::sqlx::PgPool::connect(&admin_url).await?;
        db::sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{db_name}\"")))
            .execute(&admin_pool)
            .await?;
        db::sqlx::query(AssertSqlSafe(format!("CREATE DATABASE \"{db_name}\"")))
            .execute(&admin_pool)
            .await?;
        admin_pool.close().await;

        let migrate_app = non_refresh_admin_app("testing", &db_url);
        migrate_app.command("migrate").await.assert_successful();
        drop(migrate_app);

        Ok(Self {
            admin_url,
            db_name,
            db_url,
        })
    }

    async fn cleanup(self) -> laravel::Result<()> {
        let admin_pool = db::sqlx::PgPool::connect(&self.admin_url).await?;
        db::sqlx::query(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()",
        )
        .bind(&self.db_name)
        .execute(&admin_pool)
        .await?;
        db::sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{}\"", self.db_name)))
            .execute(&admin_pool)
            .await?;
        admin_pool.close().await;
        Ok(())
    }
}

#[laravel::test(app = admin_testing_app)]
async fn guest_is_redirected_to_admin_login_and_non_admin_is_forbidden(app: Application) -> laravel::Result<()> {
    app.get("/admin").await.assert_redirect_to("/admin/login");

    app.get("/admin/login")
        .await
        .assert_inertia()
        .component("admin/Auth/Login")
        .equals("hasPasskeys", false);

    let non_admin = create!(User::factory() {
        email: "customer@example.com",
        password: "secret-password",
    })
    .await?;

    app.post("/admin/login")
        .form([("email", "customer@example.com"), ("password", "secret-password")])
        .await
        .assert_invalid(&["email"]);

    app.get("/admin").acting_as(&non_admin).await.assert_forbidden();

    app.get("/admin")
        .acting_as(&non_admin)
        .header("accept", "application/json")
        .await
        .assert_forbidden()
        .assert_json_path("message", "You are not authorized to access the admin panel.");

    app.get("/admin")
        .header("accept", "application/json")
        .await
        .assert_unauthorized();

    app.post("/admin/login/passkey/verify")
        .json(json!({ "invalid": true }))
        .await
        .assert_unprocessable()
        .assert_json_path("message", "Invalid passkey credential.");

    Ok(())
}

#[laravel::test(app = admin_testing_app)]
async fn non_local_login_requires_passkey_or_recovery_code_challenge(app: Application) -> laravel::Result<()> {
    let mut admin = create!(User::factory().admin() {
        password: "admin-password",
    })
    .await?;
    let codes = admin.regenerate_recovery_codes().await?;

    // Password login succeeds and redirects to the step-up challenge outside local env.
    let login_res = app
        .post("/admin/login")
        .form([("email", admin.email.as_str()), ("password", "admin-password")])
        .await;
    login_res
        .assert_redirect_to("/admin/auth/challenge")
        .assert_authenticated_as(&admin);

    // Without completing challenge, /admin redirects back to /admin/auth/challenge.
    app.get("/admin")
        .with_cookies_from(&login_res)
        .await
        .assert_redirect_to("/admin/auth/challenge");

    // Challenge page renders Inertia component.
    app.get("/admin/auth/challenge")
        .with_cookies_from(&login_res)
        .await
        .assert_inertia()
        .component("admin/Auth/Challenge")
        .equals("hasPasskeys", false)
        .equals("hasRecoveryCodes", true);

    // Invalid recovery code is rejected.
    app.post("/admin/auth/challenge/recovery")
        .with_cookies_from(&login_res)
        .form([("code", "BAD0-CODE")])
        .await
        .assert_invalid(&["code"]);

    // Valid single-use recovery code succeeds and grants access to /admin.
    let verify_res = app
        .post("/admin/auth/challenge/recovery")
        .with_cookies_from(&login_res)
        .form([("code", codes[0].as_str())])
        .await;
    verify_res.assert_redirect_to("/admin");

    app.get("/admin")
        .with_cookies_from(&verify_res)
        .await
        .assert_inertia()
        .component("admin/Dashboard");

    // Consumed recovery code cannot be reused.
    let mut refreshed = User::find_or_fail(admin.id).await?;
    assert!(!refreshed.verify_recovery_code(&codes[0]).await?);

    // Logging out clears session and returns to login.
    let logout_res = app.post("/admin/logout").with_cookies_from(&verify_res).await;
    logout_res.assert_redirect_to("/admin/login").assert_guest();

    Ok(())
}

#[laravel::test(app = admin_testing_app)]
async fn local_login_bypasses_passkey_challenge_and_allows_passkey_management(
    _app: Application,
) -> laravel::Result<()> {
    let ephemeral = EphemeralAdminDb::create().await?;

    let result = {
        let local_app = non_refresh_admin_app("local", &ephemeral.db_url);
        local_app
            .clone()
            .scope(async move || {
                let admin = create!(User::factory().admin() {
                    password: "admin-password",
                })
                .await?;

                let login_res = local_app
                    .post("/admin/login")
                    .form([("email", admin.email.as_str()), ("password", "admin-password")])
                    .await;
                login_res.assert_redirect_to("/admin").assert_authenticated_as(&admin);

                local_app
                    .get("/admin/passkeys")
                    .with_cookies_from(&login_res)
                    .await
                    .assert_inertia()
                    .component("admin/Passkeys/Index")
                    .equals("canDeleteLastPasskey", true);

                // Registration options return WebAuthn creation challenge.
                local_app
                    .post("/admin/passkeys/register/options")
                    .with_cookies_from(&login_res)
                    .json(json!({ "name": "MacBook Pro" }))
                    .await
                    .assert_ok()
                    .assert_json_path("publicKey.rp.name", "Ferguson Livestock");

                // Regenerate recovery codes flashes plaintext codes once.
                let regen_res = local_app
                    .post("/admin/passkeys/recovery-codes")
                    .with_cookies_from(&login_res)
                    .await;
                regen_res.assert_redirect_to("/admin/passkeys");

                local_app
                    .get("/admin/passkeys")
                    .with_cookies_from(&regen_res)
                    .await
                    .assert_inertia()
                    .component("admin/Passkeys/Index")
                    .equals("recoveryCodesRemaining", 8)
                    .has_count("newRecoveryCodes", 8);

                Ok::<_, laravel::Error>(())
            })
            .await
    };

    ephemeral.cleanup().await?;
    result
}

#[laravel::test(app = admin_testing_app)]
async fn non_local_blocks_deleting_last_passkey_and_allows_deleting_when_two_exist(
    app: Application,
) -> laravel::Result<()> {
    let mut admin = create!(User::factory().admin() {
        password: "admin-password",
    })
    .await?;
    let codes = admin.regenerate_recovery_codes().await?;

    let pk1 = WebauthnCredential::factory()
        .for_(WebauthnCredential::user, &admin)
        .create()
        .name("MacBook")
        .await?;

    let login_res = app
        .post("/admin/login")
        .form([("email", admin.email.as_str()), ("password", "admin-password")])
        .await;
    let verified_res = app
        .post("/admin/auth/challenge/recovery")
        .with_cookies_from(&login_res)
        .form([("code", codes[0].as_str())])
        .await;

    // Cannot delete the last passkey outside local development.
    app.delete(format!("/admin/passkeys/{}", pk1.id))
        .with_cookies_from(&verified_res)
        .await
        .assert_redirect_to("/admin/passkeys");
    app.assert_model_exists(&pk1).await;

    // Adding a second passkey allows deleting the first.
    let _pk2 = WebauthnCredential::factory()
        .for_(WebauthnCredential::user, &admin)
        .create()
        .name("iPhone")
        .await?;

    app.delete(format!("/admin/passkeys/{}", pk1.id))
        .with_cookies_from(&verified_res)
        .await
        .assert_redirect_to("/admin/passkeys");
    app.assert_model_missing(&pk1).await;

    Ok(())
}

#[laravel::test(app = admin_testing_app)]
async fn admin_enroll_command_creates_admin_and_recovery_codes(app: Application) -> laravel::Result<()> {
    app.command(
        "admin:enroll --email=admin@fergusonlivestock.com.au --name='Daniel Ferguson' --password=super-secret-pass --recovery-codes",
    )
    .await
    .assert_successful()
    .assert_error_output_contains("Created admin account")
    .assert_output_contains("-");

    let admin = User::admin().await?.expect("admin user created");
    assert_eq!(admin.name, "Daniel Ferguson");
    assert!(admin.app_authentication_recovery_codes.is_some());

    Ok(())
}

#[laravel::test(app = admin_testing_app)]
async fn recovery_code_login_honors_intended_admin_url(app: Application) -> laravel::Result<()> {
    let mut admin = create!(User::factory().admin() {
        password: "admin-password",
    })
    .await?;
    let codes = admin.regenerate_recovery_codes().await?;

    let guest_res = app.get("/admin/orders").await;
    guest_res.assert_redirect_to("/admin/login");

    let login_res = app
        .post("/admin/login")
        .with_cookies_from(&guest_res)
        .form([("email", admin.email.as_str()), ("password", "admin-password")])
        .await;
    login_res
        .assert_redirect_to("/admin/auth/challenge")
        .assert_authenticated_as(&admin);

    let verify_res = app
        .post("/admin/auth/challenge/recovery")
        .with_cookies_from(&login_res)
        .form([("code", codes[0].as_str())])
        .await;
    verify_res.assert_redirect_to("/admin/orders");

    app.get("/admin/orders")
        .with_cookies_from(&verify_res)
        .await
        .assert_inertia()
        .component("admin/Orders/Index");

    Ok(())
}

#[laravel::test]
async fn inertia_419_redirects_back_with_303_and_status_flash(app: Application) -> laravel::Result<()> {
    let expired = app
        .post("/admin/login")
        .from("/admin/login")
        .header("x-inertia", "true")
        .header("sec-fetch-site", "cross-site")
        .header("x-xsrf-token", "expired-csrf-token")
        .form([
            ("email", "admin@fergusonlivestock.com.au"),
            ("password", "admin-password"),
        ])
        .await;

    expired
        .assert_status(StatusCode::SEE_OTHER)
        .assert_redirect_to("/admin/login")
        .assert_session_has("status", "The page expired. Please try again.");

    app.get("/admin/login")
        .with_cookies_from(&expired)
        .await
        .assert_inertia()
        .component("admin/Auth/Login")
        .equals("status", "The page expired. Please try again.");

    app.post("/admin/login")
        .header("accept", "application/json")
        .header("sec-fetch-site", "cross-site")
        .header("x-xsrf-token", "expired-csrf-token")
        .json(json!({
            "email": "admin@fergusonlivestock.com.au",
            "password": "admin-password",
        }))
        .await
        .assert_status(419);

    Ok(())
}
