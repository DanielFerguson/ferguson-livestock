use laravel::mail::{Mailable, Message};
use laravel::prelude::*;
use laravel::view::{data, view};

use crate::mail::order_confirmation::line_rows;
use crate::models::{Order, OrderItem};
use crate::support::money;

pub struct NewOrderNotification {
    pub order: Order,
}

impl NewOrderNotification {
    pub fn new(order: Order) -> Self {
        Self { order }
    }

    pub async fn for_order(mut order: Order) -> laravel::Result<Self> {
        order.load_missing(Order::items.with(OrderItem::product)).await?;
        Ok(Self { order })
    }
}

impl Mailable for NewOrderNotification {
    fn build(&self) -> laravel::Result<Message> {
        let address = self.order.shipping_address.as_ref();
        let customer_name = self.order.customer_name.as_deref().unwrap_or("");
        let delivery_day_label = self
            .order
            .delivery_day
            .map_or_else(|| "either night".to_owned(), |day| day.format("%A %-d %B"));

        Ok(Message::new()
            .subject(format!("New order {}: {customer_name}", self.order.reference()))
            .view(view(
                "mail.orders.new-order",
                data! {
                    reference => self.order.reference(),
                    customer_name,
                    email => self.order.email.as_deref().unwrap_or(""),
                    phone => self.order.phone.as_deref().unwrap_or(""),
                    delivery_method => self.order.delivery_method,
                    delivery_day_label,
                    address_line1 => address.and_then(|a| a.line1.as_deref()),
                    address_line2 => address.and_then(|a| a.line2.as_deref()),
                    address_city => address.and_then(|a| a.city.as_deref()),
                    address_postal_code => address.and_then(|a| a.postal_code.as_deref()),
                    line_rows => line_rows(&self.order),
                    formatted_total => money::format(self.order.total),
                    has_refunded => self.order.amount_refunded > 0,
                    formatted_refunded => money::format(self.order.amount_refunded),
                },
            )))
    }
}
