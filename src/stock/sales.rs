use laravel::model::Relation;

use crate::models::{Drop, DropItem, OrderItem, OrderStatus};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemSales {
    pub sold: i32,
    pub given_away: i32,
    pub at_checkout: i32,
    pub left: Option<i32>,
    pub revenue: i32,
}

pub struct DropSales;

impl DropSales {
    pub async fn for_item(item: &DropItem) -> laravel::Result<ItemSales> {
        let mut item = item.clone();
        item.load_missing(DropItem::order_items.with(OrderItem::order)).await?;

        let mut sold = 0;
        let mut given_away = 0;
        let mut at_checkout = 0;
        let mut revenue = 0;

        for line in &item.order_items {
            match line.order.status {
                OrderStatus::Paid | OrderStatus::Fulfilled | OrderStatus::CashOwed => {
                    if line.free {
                        given_away += line.quantity;
                    } else {
                        sold += line.quantity;
                        revenue += line.line_total();
                    }
                }
                OrderStatus::Pending | OrderStatus::Processing => {
                    at_checkout += line.quantity;
                }
                OrderStatus::Expired | OrderStatus::Failed => {}
            }
        }

        Ok(ItemSales {
            sold,
            given_away,
            at_checkout,
            left: if item.has_own_stock() { item.available } else { None },
            revenue,
        })
    }

    pub fn left(drop: &Drop, item: &DropItem) -> i32 {
        if item.has_own_stock() {
            return item.available.unwrap_or(0);
        }

        let Some(bundle) = item.product.bundle.as_ref() else {
            return 0;
        };

        let Some(component) = drop
            .items
            .iter()
            .find(|candidate| candidate.product_id == bundle.component_product_id)
        else {
            return 0;
        };

        component.available.unwrap_or(0) / i32::from(bundle.units).max(1)
    }
}
