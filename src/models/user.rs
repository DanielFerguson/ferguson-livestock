use laravel::auth::{Authenticatable, RememberToken, policy};
use laravel::crypt::Encrypted;
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::config::shop::ShopConfig;
use crate::models::{McpToken, WebauthnCredential};

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    #[serde(skip)]
    pub app_authentication_secret: Option<Encrypted<String>>,
    #[serde(skip)]
    pub app_authentication_recovery_codes: Option<Encrypted<String>>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub mcp_tokens: HasMany<McpToken>,
    #[has_many]
    pub webauthn_credentials: HasMany<WebauthnCredential>,
}

impl User {
    pub fn can_access_admin(&self) -> bool {
        laravel::config().section::<ShopConfig>().is_admin_email(&self.email)
    }

    pub async fn admin() -> laravel::Result<Option<Self>> {
        let Some(email) = laravel::config()
            .section::<ShopConfig>()
            .admin_email
            .as_deref()
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(str::to_ascii_lowercase)
        else {
            return Ok(None);
        };

        Self::query().filter(db::raw!("lower(email) = {email}")).first().await
    }
}

pub struct AdminPolicy;

#[policy]
impl AdminPolicy {
    pub fn access(user: &User) -> bool {
        user.can_access_admin()
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            name: fake.name(),
            email: fake.unique().email(),
            email_verified_at: laravel::now(),
            password: "password",
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }

    pub fn admin(self) -> Self {
        let email = laravel::config()
            .section::<ShopConfig>()
            .admin_email
            .clone()
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| "admin@fergusonlivestock.com.au".to_owned());

        self.state(move |user, _| user.name("Daniel Ferguson").email(&email))
    }
}
