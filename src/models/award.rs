use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AwardCategory {
    Animal,
    Group,
    Handler,
}

#[model]
pub struct Award {
    pub id: i64,
    pub category: AwardCategory,
    pub animal: Option<String>,
    pub event: String,
    pub year: i16,
    pub title: String,
    pub featured: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Award {
    pub async fn results() -> laravel::Result<Vec<Self>> {
        Self::query().order_by(Self::year.desc()).order_by(Self::id).get().await
    }
}
