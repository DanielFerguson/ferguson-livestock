use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use uuid::Uuid;

use crate::models::{USER_SUBSCRIBABLE_TYPE, User};

#[model]
pub struct Notification {
    #[key]
    pub id: Uuid,
    #[column("type")]
    #[serde(rename = "type")]
    pub notification_type: String,
    pub notifiable_type: String,
    pub notifiable_id: i64,
    pub data: serde_json::Value,
    pub read_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Notification {
    pub async fn for_user(user: &User) -> laravel::Result<Vec<Self>> {
        Self::query()
            .filter(Self::notifiable_type.eq(USER_SUBSCRIBABLE_TYPE) & Self::notifiable_id.eq(user.id))
            .order_by(Self::created_at.desc())
            .order_by(Self::id.desc())
            .get()
            .await
    }

    pub async fn unread_count_for_user(user: &User) -> laravel::Result<u64> {
        Self::query()
            .filter(
                Self::notifiable_type.eq(USER_SUBSCRIBABLE_TYPE)
                    & Self::notifiable_id.eq(user.id)
                    & Self::read_at.is_null(),
            )
            .count()
            .await
    }

    pub async fn record_for_user(
        user: &User,
        notification_type: impl Into<String>,
        data: serde_json::Value,
    ) -> laravel::Result<Self> {
        create!(Notification {
            id: Uuid::new_v4(),
            notification_type: notification_type.into(),
            notifiable_type: USER_SUBSCRIBABLE_TYPE,
            notifiable_id: user.id,
            data,
        })
        .await
    }

    pub async fn mark_read(&mut self) -> laravel::Result<()> {
        if self.read_at.is_none() {
            update!(self {
                read_at: Some(laravel::now().timestamp()),
            })
            .await?;
        }

        Ok(())
    }

    pub async fn mark_all_read_for_user(user: &User) -> laravel::Result<u64> {
        let now = laravel::now().timestamp();
        Self::query()
            .filter(
                Self::notifiable_type.eq(USER_SUBSCRIBABLE_TYPE)
                    & Self::notifiable_id.eq(user.id)
                    & Self::read_at.is_null(),
            )
            .update()
            .read_at(Some(now))
            .await
    }
}

#[factory(Notification)]
pub struct NotificationFactory;

impl NotificationFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<Notification> {
        create!(Notification {
            id: Uuid::new_v4(),
            notification_type: "App\\Notifications\\DropPreflightFinished",
            notifiable_type: USER_SUBSCRIBABLE_TYPE,
            notifiable_id: 1_i64,
            data: serde_json::json!({ "title": "Pre-flight passed" }),
        })
    }

    pub fn for_owner(self, user: &User) -> Self {
        let user_id = user.id;
        self.state(move |n, _| n.notifiable_id(user_id))
    }
}
