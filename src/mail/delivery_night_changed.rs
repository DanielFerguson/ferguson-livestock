use laravel::mail::{Mailable, Message};
use laravel::view::{data, view};

use crate::models::Order;

pub struct DeliveryNightChanged {
    pub order: Order,
    pub previous_night: String,
    pub new_night: String,
}

impl DeliveryNightChanged {
    pub fn new(order: Order, previous_night: impl Into<String>, new_night: impl Into<String>) -> Self {
        Self {
            order,
            previous_night: previous_night.into(),
            new_night: new_night.into(),
        }
    }
}

impl Mailable for DeliveryNightChanged {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject(format!("{} moved to {}", self.order.reference(), self.new_night))
            .view(view(
                "mail.orders.night-changed",
                data! {
                    reference => self.order.reference(),
                    customer_name => self.order.customer_name.as_deref().unwrap_or(""),
                    previous_night => self.previous_night,
                    new_night => self.new_night,
                },
            )))
    }
}
