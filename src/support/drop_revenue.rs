use laravel::prelude::*;
use serde::Serialize;

use crate::models::{Drop, Order, OrderItem, OrderStatus, ProductType};

const SOLD: [OrderStatus; 3] = [OrderStatus::Paid, OrderStatus::Fulfilled, OrderStatus::CashOwed];
const AT_CHECKOUT: [OrderStatus; 2] = [OrderStatus::Pending, OrderStatus::Processing];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DropRevenue {
    pub revenue: i64,
    pub refunded: i64,
    pub orders: usize,
    pub beef: i64,
    pub delivery_fees: i64,
    pub cash_owed: i64,
    pub cash_orders: usize,
    pub at_checkout: i64,
    pub orders_at_checkout: usize,
}

impl DropRevenue {
    pub async fn for_drop(drop: &Drop) -> laravel::Result<Self> {
        let statuses = [
            OrderStatus::Paid,
            OrderStatus::Fulfilled,
            OrderStatus::CashOwed,
            OrderStatus::Pending,
            OrderStatus::Processing,
        ];

        let orders = Order::query()
            .filter(Order::drop_id.eq(drop.id) & Order::status.is_in(statuses))
            .with(Order::items.with(OrderItem::product))
            .get()
            .await?;

        let mut sold_total: i64 = 0;
        let mut refunded: i64 = 0;
        let mut sold_count: usize = 0;
        let mut beef: i64 = 0;
        let mut delivery_fees: i64 = 0;
        let mut cash_owed: i64 = 0;
        let mut cash_orders: usize = 0;
        let mut at_checkout: i64 = 0;
        let mut orders_at_checkout: usize = 0;

        for order in &orders {
            if SOLD.contains(&order.status) {
                sold_count += 1;
                sold_total += i64::from(order.total);
                refunded += i64::from(order.amount_refunded);

                if order.status == OrderStatus::CashOwed {
                    cash_owed += i64::from(order.total);
                    cash_orders += 1;
                }

                for item in order.items.iter() {
                    let line_total = i64::from(item.line_total());
                    if item.product.product_type == ProductType::Delivery {
                        delivery_fees += line_total;
                    } else {
                        beef += line_total;
                    }
                }
            } else if AT_CHECKOUT.contains(&order.status) {
                at_checkout += i64::from(order.total);
                orders_at_checkout += 1;
            }
        }

        Ok(Self {
            revenue: sold_total - refunded,
            refunded,
            orders: sold_count,
            beef,
            delivery_fees,
            cash_owed,
            cash_orders,
            at_checkout,
            orders_at_checkout,
        })
    }
}
