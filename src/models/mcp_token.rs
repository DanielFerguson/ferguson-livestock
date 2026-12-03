use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use rand::Rng;
use rand::distr::Alphanumeric;
use sha2::{Digest, Sha256};

use crate::models::User;

#[model]
pub struct McpToken {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    #[serde(skip)]
    pub token_hash: String,
    pub last_used_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub user: BelongsTo<User>,
}

impl McpToken {
    pub const PREFIX: &'static str = "flmcp_";

    pub async fn issue(
        user: &User,
        name: impl Into<String>,
        expires_at: Option<Timestamp>,
    ) -> laravel::Result<(Self, String)> {
        let suffix: String = rand::rng()
            .sample_iter(&Alphanumeric)
            .take(48)
            .map(char::from)
            .collect();
        let plain_text = format!("{}{suffix}", Self::PREFIX);
        let token_hash = Self::hash(&plain_text);

        let token = create!(McpToken {
            user,
            name: name.into(),
            token_hash,
            expires_at,
        })
        .await?;

        Ok((token, plain_text))
    }

    pub fn hash(plain_text: &str) -> String {
        let digest = Sha256::digest(plain_text.as_bytes());
        hex::encode(digest)
    }

    pub async fn find_usable(plain_text: &str) -> laravel::Result<Option<Self>> {
        if !plain_text.starts_with(Self::PREFIX) {
            return Ok(None);
        }

        let token_hash = Self::hash(plain_text);

        let Some(token) = Self::query()
            .with(Self::user)
            .filter(Self::token_hash.eq(token_hash))
            .first()
            .await?
        else {
            return Ok(None);
        };

        Ok(token.is_usable().then_some(token))
    }

    pub async fn find_by_plain_text(plain_text: &str) -> laravel::Result<Option<Self>> {
        Self::find_usable(plain_text).await
    }

    pub async fn touch_last_used(&mut self) -> laravel::Result<()> {
        update!(self {
            last_used_at: Some(laravel::now().timestamp()),
        })
        .await?;

        Ok(())
    }

    pub fn is_usable(&self) -> bool {
        self.revoked_at.is_none() && self.expires_at.is_none_or(|exp| exp.is_future())
    }
}

#[factory(McpToken)]
pub struct McpTokenFactory;

impl McpTokenFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<McpToken> {
        let raw = format!("{}{}", McpToken::PREFIX, fake.unique().alphanumeric(48));

        create!(McpToken {
            user: User::factory(),
            name: "Claude Code",
            token_hash: McpToken::hash(&raw),
        })
    }
}
