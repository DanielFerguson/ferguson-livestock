use laravel::config::database::{ConnectionConfig, Database};
use laravel::config::{self, Env};

#[config::section]
fn database(env: &Env) -> Database {
    let mut database = Database::from_env(env);
    let url = postgres_url(env);

    database
        .add_connection("postgres", ConnectionConfig::new(url.clone()))
        .apply_env(env);

    // Support existing `.env` files that still specify `DB_CONNECTION=pgsql`.
    database
        .add_connection("pgsql", ConnectionConfig::new(url))
        .apply_env(env);

    database
}

fn postgres_url(env: &Env) -> String {
    if let Some(url) = env.get::<String>("DATABASE_URL").filter(|v| !v.trim().is_empty()) {
        return url;
    }

    let host = env
        .get::<String>("DB_HOST")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_owned());
    let port = env
        .get::<String>("DB_PORT")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "5432".to_owned());
    let db = env
        .get::<String>("DB_DATABASE")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "ferguson_livestock".to_owned());
    let user = env
        .get::<String>("DB_USERNAME")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "root".to_owned());
    let password = env.get::<String>("DB_PASSWORD").unwrap_or_default();

    if password.is_empty() {
        format!("postgres://{user}@{host}:{port}/{db}")
    } else {
        format!("postgres://{user}:{password}@{host}:{port}/{db}")
    }
}
