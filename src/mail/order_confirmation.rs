use laravel::mail::{Mailable, Message};
use laravel::prelude::*;
use laravel::view::{data, view};
use serde::Serialize;

use crate::config::shop::{self, ShopConfig};
use crate::models::{Order, OrderItem};
use crate::support::money;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct MailLineRow {
    pub name: String,
    pub quantity: i32,
    pub total: String,
}

pub(crate) fn line_rows(order: &Order) -> Vec<MailLineRow> {
    order
        .items
        .iter()
        .map(|item| MailLineRow {
            name: item.product.name.clone(),
            quantity: item.quantity,
            total: if item.free {
                "Free".to_owned()
            } else {
                money::format(item.line_total())
            },
        })
        .collect()
}

pub struct OrderConfirmation {
    pub order: Order,
}

impl OrderConfirmation {
    pub fn new(order: Order) -> Self {
        Self { order }
    }

    pub async fn for_order(mut order: Order) -> laravel::Result<Self> {
        order
            .load_missing((Order::drop, Order::items.with(OrderItem::product)))
            .await?;

        Ok(Self { order })
    }
}

impl Mailable for OrderConfirmation {
    fn build(&self) -> laravel::Result<Message> {
        let config = laravel::config();
        let shop = config.section::<ShopConfig>();
        let address = self.order.shipping_address.as_ref();

        Ok(Message::new()
            .reply_to((shop.email().to_owned(), shop::NAME.to_owned()))
            .subject(format!("Your {} order {}", shop::NAME, self.order.reference()))
            .view(view(
                "mail.orders.confirmation",
                data! {
                    reference => self.order.reference(),
                    first_name => self.order.first_name(),
                    status => self.order.status,
                    is_refunded_in_full => self.order.is_refunded_in_full(),
                    delivery_method => self.order.delivery_method,
                    delivery_night => self.order.delivery_night(Some(&*self.order.drop)),
                    pickup_times => self.order.drop.pickup_times(),
                    street => shop::LOCATION_STREET,
                    locality => shop::LOCATION_LOCALITY,
                    farm_map_url => format!("{}/farm", shop.canonical_url()),
                    address_line1 => address.and_then(|a| a.line1.as_deref()),
                    address_line2 => address.and_then(|a| a.line2.as_deref()),
                    address_city => address.and_then(|a| a.city.as_deref()),
                    address_postal_code => address.and_then(|a| a.postal_code.as_deref()),
                    page_url => self.order.page_url(),
                    shop_phone => shop::PHONE_DISPLAY,
                    shop_name => shop::NAME,
                    line_rows => line_rows(&self.order),
                    formatted_total => money::format(self.order.total),
                    has_refunded => self.order.amount_refunded > 0,
                    formatted_refunded => money::format(self.order.amount_refunded),
                },
            )))
    }
}
