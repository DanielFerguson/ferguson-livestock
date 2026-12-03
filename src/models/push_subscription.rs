use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use web_push::SubscriptionInfo;

use crate::models::User;

pub const USER_SUBSCRIBABLE_TYPE: &str = r"App\Models\User";

#[model]
pub struct PushSubscription {
    pub id: i64,
    pub subscribable_type: String,
    pub subscribable_id: i64,
    pub endpoint: String,
    pub public_key: Option<String>,
    pub auth_token: Option<String>,
    pub content_encoding: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PushSubscription {
    pub const ENDPOINT_MAX_LENGTH: usize = 500;

    pub async fn for_user(user: &User) -> laravel::Result<Vec<Self>> {
        Self::query()
            .filter(Self::subscribable_type.eq(USER_SUBSCRIBABLE_TYPE) & Self::subscribable_id.eq(user.id))
            .order_by(Self::id)
            .get()
            .await
    }

    pub async fn count_for_user(user: &User) -> laravel::Result<u64> {
        Self::query()
            .filter(Self::subscribable_type.eq(USER_SUBSCRIBABLE_TYPE) & Self::subscribable_id.eq(user.id))
            .count()
            .await
    }

    pub async fn upsert_for_user(
        user: &User,
        endpoint: &str,
        public_key: Option<&str>,
        auth_token: Option<&str>,
        content_encoding: Option<&str>,
    ) -> laravel::Result<Self> {
        Self::update_or_create(
            Self::endpoint.eq(endpoint),
            create!(PushSubscription {
                subscribable_type: USER_SUBSCRIBABLE_TYPE,
                subscribable_id: user.id,
                public_key: public_key.map(str::to_owned),
                auth_token: auth_token.map(str::to_owned),
                content_encoding: content_encoding.map(str::to_owned),
                ..
            }),
        )
        .await
    }

    pub async fn delete_for_user_by_endpoint(user: &User, endpoint: &str) -> laravel::Result<u64> {
        Self::query()
            .filter(
                Self::subscribable_type.eq(USER_SUBSCRIBABLE_TYPE)
                    & Self::subscribable_id.eq(user.id)
                    & Self::endpoint.eq(endpoint),
            )
            .delete()
            .await
    }

    pub async fn delete_by_endpoint(endpoint: &str) -> laravel::Result<u64> {
        Self::query().filter(Self::endpoint.eq(endpoint)).delete().await
    }

    pub fn subscription_info(&self) -> Option<SubscriptionInfo> {
        let p256dh = self.public_key.as_deref()?;
        let auth = self.auth_token.as_deref()?;
        Some(SubscriptionInfo::new(self.endpoint.as_str(), p256dh, auth))
    }
}

#[factory(PushSubscription)]
pub struct PushSubscriptionFactory;

impl PushSubscriptionFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<PushSubscription> {
        create!(PushSubscription {
            subscribable_type: USER_SUBSCRIBABLE_TYPE,
            subscribable_id: 1_i64,
            endpoint: format!("https://web.push.apple.com/{}", fake.unique().alphanumeric(24)),
            public_key: Some("BOr3c2...".to_owned()),
            auth_token: Some("auth-secret".to_owned()),
            content_encoding: Some("aes128gcm".to_owned()),
        })
    }

    pub fn for_owner(self, user: &User) -> Self {
        let user_id = user.id;
        self.state(move |sub, _| sub.subscribable_id(user_id))
    }
}
