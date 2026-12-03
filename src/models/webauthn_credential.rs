use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use webauthn_rs::prelude::Passkey;

use crate::models::User;

#[model]
pub struct WebauthnCredential {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub credential_id: String,
    #[serde(skip)]
    pub passkey_json: serde_json::Value,
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub user: BelongsTo<User>,
}

impl WebauthnCredential {
    pub fn passkey(&self) -> serde_json::Result<Passkey> {
        serde_json::from_value(self.passkey_json.clone())
    }
}

#[factory(WebauthnCredential)]
pub struct WebauthnCredentialFactory;

impl WebauthnCredentialFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<WebauthnCredential> {
        create!(WebauthnCredential {
            user: User::factory(),
            name: "iPhone",
            credential_id: fake.unique().alphanumeric(32),
            passkey_json: serde_json::json!({}),
        })
    }
}
