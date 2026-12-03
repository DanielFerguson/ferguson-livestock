use laravel::mail::{Mailable, Message};
use laravel::prelude::*;
use laravel::view::{data, view};

use crate::mail::order_confirmation::line_rows;
use crate::models::{Order, OrderItem};
use crate::support::money;

pub struct LatePaymentNotification {
    pub order: Order,
    pub refunded: bool,
}

impl LatePaymentNotification {
    pub fn new(order: Order, refunded: bool) -> Self {
        Self { order, refunded }
    }

    pub async fn for_order(mut order: Order, refunded: bool) -> laravel::Result<Self> {
        order.load_missing(Order::items.with(OrderItem::product)).await?;
        Ok(Self { order, refunded })
    }
}

impl Mailable for LatePaymentNotification {
    fn build(&self) -> laravel::Result<Message> {
        let outcome = if self.refunded { "refunded" } else { "needs you" };

        Ok(Message::new()
            .subject(format!("Paid too late, {outcome}: order {}", self.order.reference()))
            .view(view(
                "mail.orders.late-payment",
                data! {
                    reference => self.order.reference(),
                    customer_name => self.order.customer_name.as_deref().unwrap_or(""),
                    email => self.order.email.as_deref().unwrap_or(""),
                    phone => self.order.phone.as_deref().unwrap_or(""),
                    refunded => self.refunded,
                    payment_intent_id => self.order.stripe_payment_intent_id.as_deref().unwrap_or("unknown"),
                    line_rows => line_rows(&self.order),
                    formatted_total => money::format(self.order.total),
                    has_refunded => self.order.amount_refunded > 0,
                    formatted_refunded => money::format(self.order.amount_refunded),
                },
            )))
    }
}
