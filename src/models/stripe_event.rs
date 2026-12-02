use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

#[model(table = "stripe_events")]
pub struct StripeEvent {
    #[key]
    pub id: String,
    #[column("type")]
    #[serde(rename = "type")]
    pub event_type: String,
    pub payload: serde_json::Value,
    pub received_at: Timestamp,
    pub processed_at: Option<Timestamp>,
    #[default]
    pub attempts: i32,
    pub last_error: Option<String>,
}

impl StripeEvent {
    pub fn object(&self) -> Option<&serde_json::Map<String, serde_json::Value>> {
        self.payload.get("data")?.get("object")?.as_object()
    }
}

#[factory(StripeEvent)]
pub struct StripeEventFactory;

impl StripeEventFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<StripeEvent> {
        create!(StripeEvent {
            id: format!("evt_{}", fake.unique().alphanumeric(20)),
            event_type: "checkout.session.completed",
            payload: serde_json::json!({ "data": { "object": {} } }),
            received_at: laravel::now(),
        })
    }
}
