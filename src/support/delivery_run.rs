use std::cmp::Ordering;

use laravel::prelude::*;
use serde::Serialize;

use crate::models::{DeliveryMethod, Drop, Order, OrderItem, OrderStatus, ProductType};
use crate::support::australian_mobile;
use crate::support::money;
use crate::support::spreadsheet::SpreadsheetCell;

const CSV_COLUMNS: [&str; 12] = [
    "order",
    "name",
    "phone",
    "email",
    "method",
    "day",
    "address",
    "suburb",
    "postcode",
    "items",
    "total",
    "cash_to_collect",
];

#[derive(Clone, Debug, Serialize)]
pub struct DeliveryRun {
    pub drop: Drop,
    pub deliveries: Vec<Order>,
    pub pickups: Vec<Order>,
}

impl DeliveryRun {
    pub async fn for_drop(drop: &Drop) -> laravel::Result<Self> {
        let orders = Order::query()
            .filter(
                Order::drop_id.eq(drop.id)
                    & Order::status.is_in([OrderStatus::Paid, OrderStatus::Fulfilled, OrderStatus::CashOwed]),
            )
            .with(Order::items.with(OrderItem::product))
            .get()
            .await?;

        let mut deliveries = Vec::new();
        let mut pickups = Vec::new();

        for order in orders {
            if order.delivery_method == DeliveryMethod::Delivery {
                deliveries.push(order);
            } else {
                pickups.push(order);
            }
        }

        deliveries.sort_by(compare_deliveries);
        pickups.sort_by(|a, b| {
            let a_name = a.customer_name.as_deref().unwrap_or("").to_ascii_lowercase();
            let b_name = b.customer_name.as_deref().unwrap_or("").to_ascii_lowercase();
            a_name.cmp(&b_name).then_with(|| a.id.cmp(&b.id))
        });

        Ok(Self {
            drop: drop.clone(),
            deliveries,
            pickups,
        })
    }

    pub fn items(order: &Order) -> String {
        order
            .items
            .iter()
            .filter(|item| item.product.product_type != ProductType::Delivery)
            .map(|item| {
                let suffix = if item.free { " (free)" } else { "" };
                format!("{} × {}{suffix}", item.quantity, item.product.name)
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn cash_to_collect(order: &Order) -> Option<String> {
        (order.status == OrderStatus::CashOwed).then(|| money::format(order.total))
    }

    pub fn to_csv(&self) -> laravel::Result<String> {
        let mut writer = csv::Writer::from_writer(Vec::new());
        writer.write_record(CSV_COLUMNS)?;

        for order in self.deliveries.iter().chain(self.pickups.iter()) {
            let addr = order.shipping_address.as_ref();
            let street = addr
                .map(|a| {
                    format!(
                        "{} {}",
                        a.line1.as_deref().unwrap_or(""),
                        a.line2.as_deref().unwrap_or("")
                    )
                    .trim()
                    .to_owned()
                })
                .unwrap_or_default();

            let phone_display = order.phone.as_deref().map(australian_mobile::readable);

            writer.write_record([
                order.reference(),
                SpreadsheetCell::safe(order.customer_name.as_deref()).unwrap_or_default(),
                SpreadsheetCell::safe(phone_display.as_deref()).unwrap_or_default(),
                SpreadsheetCell::safe(order.email.as_deref()).unwrap_or_default(),
                order.delivery_method.label().to_owned(),
                order.delivery_night_short().unwrap_or_default(),
                SpreadsheetCell::safe(Some(&street)).unwrap_or_default(),
                SpreadsheetCell::safe(addr.and_then(|a| a.city.as_deref())).unwrap_or_default(),
                SpreadsheetCell::safe(addr.and_then(|a| a.postal_code.as_deref())).unwrap_or_default(),
                Self::items(order),
                money::format(order.total),
                Self::cash_to_collect(order).unwrap_or_default(),
            ])?;
        }

        let bytes = writer
            .into_inner()
            .map_err(|err| laravel::Error::msg(format!("Failed to finalize delivery run CSV: {}", err.error())))?;

        Ok(String::from_utf8(bytes)?)
    }
}

fn compare_deliveries(a: &Order, b: &Order) -> Ordering {
    let day_a = a
        .delivery_day
        .map(|d| d.format("%Y-%m-%d"))
        .unwrap_or_else(|| "9999-12-31".to_owned());
    let day_b = b
        .delivery_day
        .map(|d| d.format("%Y-%m-%d"))
        .unwrap_or_else(|| "9999-12-31".to_owned());

    let city_a = a
        .shipping_address
        .as_ref()
        .and_then(|addr| addr.city.as_deref())
        .unwrap_or("")
        .to_ascii_lowercase();
    let city_b = b
        .shipping_address
        .as_ref()
        .and_then(|addr| addr.city.as_deref())
        .unwrap_or("")
        .to_ascii_lowercase();

    let post_a = a
        .shipping_address
        .as_ref()
        .and_then(|addr| addr.postal_code.as_deref())
        .unwrap_or("");
    let post_b = b
        .shipping_address
        .as_ref()
        .and_then(|addr| addr.postal_code.as_deref())
        .unwrap_or("");

    day_a
        .cmp(&day_b)
        .then_with(|| city_a.cmp(&city_b))
        .then_with(|| post_a.cmp(post_b))
        .then_with(|| a.id.cmp(&b.id))
}
