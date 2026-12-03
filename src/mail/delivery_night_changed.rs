use laravel::mail::Mailable;

use crate::models::Order;

#[derive(Mailable)]
#[mail(subject = "{reference} moved to {new_night}", view = "mail.orders.night-changed")]
pub struct DeliveryNightChanged {
    pub order: Order,
    pub reference: String,
    pub customer_name: String,
    pub previous_night: String,
    pub new_night: String,
}

impl DeliveryNightChanged {
    pub fn new(order: Order, previous_night: impl Into<String>, new_night: impl Into<String>) -> Self {
        let reference = order.reference();
        let customer_name = order.customer_name.clone().unwrap_or_default();

        Self {
            order,
            reference,
            customer_name,
            previous_night: previous_night.into(),
            new_night: new_night.into(),
        }
    }
}
