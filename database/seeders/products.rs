use laravel::db::seeder;
use laravel::model::create;

use crate::config::catalogue::PRODUCTS;
use crate::models::{Bundle, Product};

#[seeder]
pub async fn products() -> laravel::Result<()> {
    for (sort, spec) in PRODUCTS.iter().enumerate() {
        let box_details = spec.box_details.map(|b| b.to_box_details());

        Product::first_or_create(
            Product::slug.eq(spec.slug),
            create!(Product {
                name: spec.name,
                description: spec.description,
                product_type: spec.product_type,
                box_details,
                sort: sort as i16,
                ..
            }),
        )
        .await?;
    }

    for spec in PRODUCTS {
        let Some(bundle) = spec.bundle else {
            continue;
        };

        let product = Product::first_where(Product::slug.eq(spec.slug))
            .await?
            .ok_or_else(|| laravel::Error::msg(format!("Missing seeded product {}", spec.slug)))?;
        let component = Product::first_where(Product::slug.eq(bundle.component_slug))
            .await?
            .ok_or_else(|| laravel::Error::msg(format!("Missing bundle component {}", bundle.component_slug)))?;

        Bundle::first_or_create(
            Bundle::product_id.eq(product.id),
            create!(Bundle {
                component_product_id: component.id,
                units: bundle.units,
                ..
            }),
        )
        .await?;
    }

    Ok(())
}
