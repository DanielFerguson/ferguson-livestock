use laravel::db;
use laravel::model::{create, update};
use serde_json::{Map, Value};

use crate::models::{BoxDetails, Bundle, DropItem, Product, ProductType};
use crate::stock::snapshot::{DropSnapshot, clear_marketing_cache};
use crate::support::errors::DomainError;

#[derive(Clone, Debug, Default)]
pub struct SaveProductInput {
    pub slug: Option<String>,
    pub product_type: Option<ProductType>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub sort: Option<i16>,
    pub box_details: Option<Value>,
    pub bundle_of: Option<Product>,
    pub bundle_units: Option<i16>,
    pub remove_bundle: bool,
}

pub async fn set_bundle(product: &Product, component: Option<&Product>, units: Option<i16>) -> laravel::Result<()> {
    let existing = Bundle::first_where(Bundle::product_id.eq(product.id)).await?;

    let Some(component) = component else {
        if existing.is_some()
            && DropItem::query()
                .filter(DropItem::product_id.eq(product.id))
                .exists()
                .await?
        {
            return Err(DomainError::CannotChangeDrop(format!(
                "{} is on a drop as a bundle, so it cannot stop being one. Take it off its drops first.",
                product.name
            ))
            .into());
        }

        if let Some(bundle) = existing {
            Bundle::query().filter(Bundle::id.eq(bundle.id)).delete().await?;
        }

        invalidate_caches().await?;
        return Ok(());
    };

    let units = units.or_else(|| existing.as_ref().map(|b| b.units)).ok_or_else(|| {
        DomainError::CannotChangeDrop(
            "A bundle needs both what it is a bundle of and how many of them (bundle_units).".to_owned(),
        )
    })?;

    let problems = Bundle::problems_for(product, component, units).await?;
    if !problems.is_empty() {
        return Err(DomainError::CannotChangeDrop(problems.join(" ")).into());
    }

    if let Some(mut bundle) = existing {
        update!(bundle {
            component_product_id: component.id,
            units,
        })
        .await?;
    } else {
        create!(Bundle {
            product_id: product.id,
            component_product_id: component.id,
            units,
        })
        .await?;
    }

    invalidate_caches().await?;

    Ok(())
}

pub async fn save(mut product: Option<&mut Product>, input: SaveProductInput) -> laravel::Result<Product> {
    if let Some(existing) = product.as_ref() {
        if let Some(ref slug) = input.slug
            && slug != &existing.slug
        {
            return Err(DomainError::CannotChangeDrop(
                "A product's slug cannot change once it is created: the site's code refers to it.".to_owned(),
            )
            .into());
        }

        if let Some(kind) = input.product_type
            && kind != existing.product_type
        {
            return Err(
                DomainError::CannotChangeDrop("A product's type cannot change once it is created.".to_owned()).into(),
            );
        }
    } else {
        if input.product_type.is_none() {
            return Err(DomainError::CannotChangeDrop(
                "A new product needs a type: box, extra or delivery.".to_owned(),
            )
            .into());
        }

        let Some(ref slug) = input.slug else {
            return Err(DomainError::CannotChangeDrop(
                "A new product needs a slug made of letters, numbers, dashes and underscores.".to_owned(),
            )
            .into());
        };

        if !is_valid_slug(slug) {
            return Err(DomainError::CannotChangeDrop(
                "A new product needs a slug made of letters, numbers, dashes and underscores.".to_owned(),
            )
            .into());
        }

        if Product::query().filter(Product::slug.eq(slug)).exists().await? {
            return Err(
                DomainError::CannotChangeDrop(format!("There is already a product with the slug \"{slug}\".")).into(),
            );
        }

        if input.name.is_none() || input.description.is_none() {
            return Err(
                DomainError::CannotChangeDrop("A new product needs a name and a description.".to_owned()).into(),
            );
        }
    }

    if input.remove_bundle && (input.bundle_of.is_some() || input.bundle_units.is_some()) {
        return Err(DomainError::CannotChangeDrop(
            "Either make this a bundle or remove its bundle, not both.".to_owned(),
        )
        .into());
    }

    if let Some(ref name) = input.name {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 100 {
            return Err(DomainError::CannotChangeDrop("A product name must be 1 to 100 characters.".to_owned()).into());
        }
    }

    let effective_type = product
        .as_ref()
        .map(|p| p.product_type)
        .or(input.product_type)
        .expect("checked above");

    let details = merge_box_details(
        effective_type,
        product.as_ref().and_then(|p| p.box_details.as_ref()),
        input.box_details.as_ref(),
    )?;

    let saved = db::transaction(async |_| {
        let mut saved = if let Some(existing) = product.as_deref_mut() {
            let next_name = input.name.clone().unwrap_or_else(|| existing.name.clone());
            let next_description = input
                .description
                .clone()
                .unwrap_or_else(|| existing.description.clone());
            let next_sort = input.sort.unwrap_or(existing.sort);

            update!(existing {
                name: next_name,
                description: next_description,
                sort: next_sort,
                box_details: details.clone(),
            })
            .await?;

            existing.refresh().await?;
            existing.clone()
        } else {
            create!(Product {
                slug: input.slug.clone().expect("checked above"),
                product_type: effective_type,
                name: input.name.clone().expect("checked above"),
                description: input.description.clone().expect("checked above"),
                sort: input.sort.unwrap_or(0),
                box_details: details.clone(),
            })
            .await?
        };

        if input.remove_bundle {
            set_bundle(&saved, None, None).await?;
        } else if input.bundle_of.is_some() || input.bundle_units.is_some() {
            let component = match input.bundle_of.clone() {
                Some(component) => Some(component),
                None => {
                    let bundle = Bundle::query()
                        .filter(Bundle::product_id.eq(saved.id))
                        .with(Bundle::component)
                        .first()
                        .await?;
                    bundle.map(|b| (*b.component).clone())
                }
            };

            let Some(component) = component else {
                return Err(DomainError::CannotChangeDrop(
                    "Say what it is a bundle of (bundle_of_product_id) as well as how many (bundle_units).".to_owned(),
                )
                .into());
            };

            set_bundle(&saved, Some(&component), input.bundle_units).await?;
        }

        saved.refresh().await?;
        Ok(saved)
    })
    .await?;

    invalidate_caches().await?;

    Ok(saved)
}

fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn merge_box_details(
    product_type: ProductType,
    existing: Option<&BoxDetails>,
    changes: Option<&Value>,
) -> laravel::Result<Option<BoxDetails>> {
    if product_type != ProductType::Box {
        if changes.is_some() {
            return Err(DomainError::CannotChangeDrop("Only boxes have box details.".to_owned()).into());
        }
        return Ok(None);
    }

    let mut merged: Map<String, Value> = match existing {
        Some(details) => match serde_json::to_value(details) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        },
        None => Map::new(),
    };

    if let Some(Value::Object(patch)) = changes {
        for (k, v) in patch {
            merged.insert(k.clone(), v.clone());
        }
    } else if changes.is_some() {
        return Err(DomainError::CannotChangeDrop("Box details must be an object.".to_owned()).into());
    }

    for required in ["weight_kg", "best_for", "freezer_guidance", "contents"] {
        let missing = match merged.get(required) {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.trim().is_empty(),
            Some(Value::Array(arr)) => arr.is_empty(),
            _ => false,
        };

        if missing {
            return Err(DomainError::CannotChangeDrop(format!("A box needs {required} in its details.")).into());
        }
    }

    let details: BoxDetails = serde_json::from_value(Value::Object(merged))
        .map_err(|_| DomainError::CannotChangeDrop("Invalid box details.".to_owned()))?;

    Ok(Some(details))
}

async fn invalidate_caches() -> laravel::Result<()> {
    DropSnapshot::forget().await?;
    clear_marketing_cache().await?;
    Ok(())
}
