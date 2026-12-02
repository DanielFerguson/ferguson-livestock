mod admin_user;
mod demo_drop;
mod products;

pub use admin_user::admin_user;
pub use demo_drop::demo_drop;
pub use products::products;

use laravel::db::seeder;

#[seeder(default, without_events)]
pub async fn database() -> laravel::Result<()> {
    products().await?;

    if laravel::config().app.env.is_local() {
        admin_user().await?;
        demo_drop().await?;
    }

    Ok(())
}
