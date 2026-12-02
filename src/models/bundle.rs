use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{DropItem, Product, ProductType};

#[model]
pub struct Bundle {
    pub id: i64,
    pub product_id: i64,
    pub component_product_id: i64,
    pub units: i16,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub product: BelongsTo<Product>,
    #[belongs_to(foreign_key = "component_product_id")]
    pub component: BelongsTo<Product>,
}

impl Bundle {
    pub async fn problems_for(product: &Product, component: &Product, units: i16) -> laravel::Result<Vec<String>> {
        let mut problems = Vec::new();

        if units < 1 {
            problems.push("A bundle uses at least 1 unit of its component.".to_owned());
        }

        if product.product_type == ProductType::Delivery {
            problems.push("The delivery fee cannot be a bundle.".to_owned());
        }

        if component.id == product.id {
            problems.push("A product cannot be a bundle of itself.".to_owned());
        }

        if component.product_type == ProductType::Delivery {
            problems.push("A bundle cannot be made of the delivery fee.".to_owned());
        }

        if Self::query().filter(Self::product_id.eq(component.id)).exists().await? {
            problems.push(format!(
                "{} is itself a bundle. A bundle must be made of a product that has its own stock.",
                component.name
            ));
        }

        if Self::query()
            .filter(Self::component_product_id.eq(product.id))
            .exists()
            .await?
        {
            problems.push(format!(
                "Other bundles are made from {}, so it cannot be a bundle itself.",
                product.name
            ));
        }

        let already_bundle = Self::query().filter(Self::product_id.eq(product.id)).exists().await?;

        if !already_bundle
            && DropItem::query()
                .filter(DropItem::product_id.eq(product.id) & DropItem::quantity.is_not_null())
                .exists()
                .await?
        {
            problems.push(format!(
                "{} is already on a drop with its own stock, so it cannot become a bundle.",
                product.name
            ));
        }

        Ok(problems)
    }
}

#[factory(Bundle)]
pub struct BundleFactory;

impl BundleFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<Bundle> {
        create!(Bundle {
            product: Product::factory(),
            component: Product::factory(),
            units: 2_i16,
        })
    }
}
