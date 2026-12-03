use laravel::db::seeder;
use laravel::model::create;

use crate::config::shop::ShopConfig;
use crate::models::User;

#[seeder]
pub async fn admin_user() -> laravel::Result<()> {
    let config = laravel::config();
    let shop = config.section::<ShopConfig>();
    let email = shop
        .admin_email
        .clone()
        .filter(|e| !e.trim().is_empty())
        .ok_or_else(|| laravel::Error::msg("Set SHOP_ADMIN_EMAIL before seeding the admin user."))?;

    let password = shop
        .admin_password
        .clone()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| {
            if laravel::config().app.env.is_local() {
                "password".to_owned()
            } else {
                laravel::str::ulid().to_string()
            }
        });

    User::update_or_create(
        User::email.eq(&email),
        create!(User {
            name: "Admin",
            password,
            email_verified_at: laravel::now(),
            ..
        }),
    )
    .await?;

    Ok(())
}
