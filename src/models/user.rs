use laravel::auth::{Authenticatable, RememberToken, policy};
use laravel::crypt::Encrypted;
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use rand::Rng;
use rand::distr::Alphanumeric;
use subtle::ConstantTimeEq;

use crate::config::shop::ShopConfig;
use crate::models::{McpToken, PushSubscription, WebauthnCredential};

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

    pub async fn push_subscriptions(&self) -> laravel::Result<Vec<PushSubscription>> {
        PushSubscription::for_user(self).await
    }

    pub async fn regenerate_recovery_codes(&mut self) -> laravel::Result<Vec<String>> {
        let codes = {
            let mut codes = Vec::with_capacity(8);
            let mut rng = rand::rng();

            for _ in 0..8 {
                let raw: String = (&mut rng)
                    .sample_iter(&Alphanumeric)
                    .take(8)
                    .map(char::from)
                    .collect::<String>()
                    .to_ascii_uppercase();
                codes.push(format!("{}-{}", &raw[..4], &raw[4..]));
            }

            codes
        };

        let serialized = serde_json::to_string(&codes)?;
        update!(self {
            app_authentication_recovery_codes: Some(serialized),
        })
        .await?;

        Ok(codes)
    }

    pub async fn verify_recovery_code(&mut self, code: &str) -> laravel::Result<bool> {
        let Some(encrypted) = &self.app_authentication_recovery_codes else {
            return Ok(false);
        };

        let Ok(mut codes) = serde_json::from_str::<Vec<String>>(encrypted) else {
            return Ok(false);
        };

        let normalized_input = normalize_recovery_code(code);
        if normalized_input.is_empty() {
            return Ok(false);
        }

        let matched_index = codes.iter().position(|stored| {
            let normalized_stored = normalize_recovery_code(stored);
            normalized_stored.len() == normalized_input.len()
                && bool::from(normalized_stored.as_bytes().ct_eq(normalized_input.as_bytes()))
        });

        let Some(idx) = matched_index else {
            return Ok(false);
        };

        codes.remove(idx);
        let serialized = serde_json::to_string(&codes)?;
        update!(self {
            app_authentication_recovery_codes: Some(serialized),
        })
        .await?;

        Ok(true)
    }
}

fn normalize_recovery_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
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
