use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::Order;

#[model(table = "order_feedback")]
pub struct OrderFeedback {
    pub id: i64,
    pub order_id: i64,
    pub rating: i16,
    pub comment: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub order: BelongsTo<Order>,
}

impl OrderFeedback {
    pub fn stars(&self) -> String {
        let filled = self.rating.clamp(0, 5) as usize;
        format!("{}{}", "★".repeat(filled), "☆".repeat(5 - filled))
    }
}

#[factory(OrderFeedback)]
pub struct OrderFeedbackFactory;

impl OrderFeedbackFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<OrderFeedback> {
        create!(OrderFeedback {
            order: Order::factory().paid(),
            rating: 5_i16,
            comment: Some(fake.sentence()),
        })
    }
}
