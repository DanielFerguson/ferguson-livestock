use laravel::db;
use laravel::model::{Faker, HasMany, HasOne, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{Bundle, DropItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ProductType {
    Box,
    Extra,
    Delivery,
}

impl ProductType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Box => "Beef box",
            Self::Extra => "Individual cut",
            Self::Delivery => "Delivery fee",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, db::Json)]
pub struct BoxDetails {
    pub weight_kg: u16,
    pub contents: Vec<String>,
    pub best_for: String,
    pub freezer_guidance: String,
}

#[model]
pub struct Product {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub description: String,
    #[column("type")]
    #[serde(rename = "type")]
    pub product_type: ProductType,
    pub stock_product_id: Option<i64>,
    #[default]
    pub stock_units: i16,
    pub box_details: Option<BoxDetails>,
    #[default]
    pub sort: i16,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_one]
    pub bundle: HasOne<Option<Bundle>>,
    #[has_many]
    pub drop_items: HasMany<DropItem>,
}

impl Product {
    pub fn bundle_of(&self) -> Option<&Bundle> {
        self.bundle.as_ref()
    }

    pub fn is_box(&self) -> bool {
        self.product_type == ProductType::Box
    }

    pub fn is_extra(&self) -> bool {
        self.product_type == ProductType::Extra
    }

    pub fn is_delivery(&self) -> bool {
        self.product_type == ProductType::Delivery
    }

    pub fn is_bundle(&self) -> bool {
        self.bundle.is_some()
    }

    pub fn has_own_stock(&self) -> bool {
        self.product_type != ProductType::Delivery && !self.is_bundle()
    }
}

#[factory(Product)]
pub struct ProductFactory;

impl ProductFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Product> {
        let slug = format!("product-{}", fake.unique().alphanumeric(8).to_ascii_lowercase());

        create!(Product {
            slug,
            name: fake.words(2),
            description: fake.sentence(),
            product_type: ProductType::Extra,
        })
    }

    pub fn beef_box(self, weight_kg: u16) -> Self {
        self.state(move |product, _| {
            product.product_type(ProductType::Box).box_details(Some(BoxDetails {
                weight_kg,
                contents: vec!["Mixed Murray Grey cuts".to_owned()],
                best_for: "Households".to_owned(),
                freezer_guidance: "One freezer drawer.".to_owned(),
            }))
        })
    }

    pub fn extra(self) -> Self {
        self.state(|product, _| product.product_type(ProductType::Extra))
    }

    pub fn delivery(self) -> Self {
        self.state(|product, _| product.product_type(ProductType::Delivery))
    }
}
