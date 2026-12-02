use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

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
