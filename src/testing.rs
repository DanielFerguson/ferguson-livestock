use laravel::Application;
use laravel::config::Config;
use laravel::foundation::ApplicationBuilder;
use laravel::routing::Routing;

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    apply_test_defaults(crate::configure())
}

/// Base application builder for slice tests that register their own routes without colliding with default `routes::web`.
pub fn configure_slice() -> ApplicationBuilder {
    apply_test_defaults(crate::app::configure_base())
}

pub fn create_with_routing(register: impl FnOnce(&mut Routing, &Config) + 'static) -> Application {
    configure_slice().with_routing(register).create()
}

fn apply_test_defaults(builder: ApplicationBuilder) -> ApplicationBuilder {
    let test_database_url = std::env::var("TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| "postgres://root@127.0.0.1:5432/ferguson_livestock_testing".to_owned());

    builder
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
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
        .with_env("DATABASE_URL", test_database_url)
        .refresh_database()
}
