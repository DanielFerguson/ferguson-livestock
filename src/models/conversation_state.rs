use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Enum, rmcp::schemars::JsonSchema,
)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum ConversationFilter {
    #[default]
    All,
    NeedsReply,
    Unread,
}

impl ConversationFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::NeedsReply => "Needs reply",
            Self::Unread => "Unread",
        }
    }
}

#[model]
pub struct ConversationState {
    pub id: i64,
    pub contact_phone: String,
    pub follow_up_at: Option<Timestamp>,
    pub done_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl ConversationState {
    pub async fn follow_up(phone: &str) -> laravel::Result<Self> {
        Self::update_or_create(
            Self::contact_phone.eq(phone),
            create!(ConversationState {
                follow_up_at: laravel::now(),
                done_at: None::<Timestamp>,
                ..
            }),
        )
        .await
    }

    pub async fn clear_follow_up(phone: &str) -> laravel::Result<()> {
        update!(Self::query().filter(Self::contact_phone.eq(phone)) {
            follow_up_at: None::<Timestamp>,
        })
        .await?;

        Ok(())
    }

    pub async fn mark_done(phone: &str) -> laravel::Result<Self> {
        Self::update_or_create(
            Self::contact_phone.eq(phone),
            create!(ConversationState {
                follow_up_at: None::<Timestamp>,
                done_at: laravel::now(),
                ..
            }),
        )
        .await
    }
}

#[factory(ConversationState)]
pub struct ConversationStateFactory;

impl ConversationStateFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ConversationState> {
        create!(ConversationState {
            contact_phone: format!("+614{:08}", fake.unique().number(10_000_000..=99_999_999)),
        })
    }
}
