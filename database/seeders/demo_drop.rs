use laravel::db::{Json, seeder};
use laravel::model::create;
use laravel::prelude::*;
use laravel::time::ToSpan;

use crate::config::{catalogue, shop};
use crate::models::{Drop, DropItem, Product, ProductType};

#[seeder]
pub async fn demo_drop() -> laravel::Result<()> {
    super::products().await?;

    let now = laravel::now();
    let local_today = now
        .in_tz(shop::TIMEZONE)
        .map(|z| z.date())
        .unwrap_or_else(|_| now.date());

    let mut next_saturday = local_today.plus(1.day());
    while next_saturday.format("%A") != "Saturday" {
        next_saturday = next_saturday.plus(1.day());
    }

    let drop = create!(Drop {
        name: "Demo drop",
        opens_at: now.minus(1.hour()),
        published_at: now,
        delivery_days: Json(vec![next_saturday.format("%Y-%m-%d")]),
    })
    .await?;

    let products = Product::query()
        .with(Product::bundle)
        .order_by(Product::sort)
        .get()
        .await?;

    for product in products {
        let price = catalogue::find_seed(&product.slug)
            .map(|seed| seed.suggested_price_cents)
            .unwrap_or(1000);
        let quantity = if product.has_own_stock() {
            Some(if product.product_type == ProductType::Box {
                5
            } else {
                10
            })
        } else {
            None
        };
        let max_per_order = if product.product_type == ProductType::Box {
            1
        } else {
            10
        };

        create!(DropItem {
            drop: &drop,
            product_id: product.id,
            price,
            stripe_price_id: format!("price_demo_{}", product.slug),
            quantity,
            available: quantity,
            max_per_order,
        })
        .await?;
    }

    Ok(())
}
