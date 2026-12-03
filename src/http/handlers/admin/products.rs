use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::actions::products::{SaveProductInput, save as save_product};
use crate::models::{BoxDetails, Product, ProductType};
use crate::support::errors::DomainError;

#[laravel::query]
pub struct ProductFilters {
    #[default]
    pub search: String,
    #[default = "all".to_string()]
    pub bundle: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct SaveProductRequest {
    #[validate(required, max_length(100))]
    pub name: String,
    pub slug: Option<String>,
    pub product_type: Option<ProductType>,
    #[serde(default)]
    pub sort: Option<i16>,
    #[validate(required)]
    pub description: String,
    pub weight_kg: Option<u16>,
    pub best_for: Option<String>,
    pub freezer_guidance: Option<String>,
    #[serde(default)]
    pub contents: Vec<String>,
    pub bundle_component_id: Option<i64>,
    pub bundle_units: Option<i16>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductRow {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub product_type: ProductType,
    pub type_label: String,
    pub sort: i16,
    pub bundle_label: Option<String>,
    pub is_bundle: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentOption {
    pub id: i64,
    pub name: String,
}

pub async fn index(Query(filters): Query<ProductFilters>) -> laravel::Result<Page> {
    let mut query = Product::query()
        .with(Product::bundle.with(crate::models::Bundle::component))
        .order_by(Product::sort)
        .order_by(Product::id);

    let search = filters.search.trim().to_owned();
    if !search.is_empty() {
        query = query.filter(Product::name.contains(&search) | Product::slug.contains(&search));
    }

    match filters.bundle.as_str() {
        "bundles" => query = query.has(Product::bundle),
        "standalone" => query = query.doesnt_have(Product::bundle),
        _ => {}
    }

    let products: Vec<ProductRow> = query
        .get()
        .await?
        .into_iter()
        .map(|product| {
            let bundle_label = product
                .bundle
                .as_ref()
                .map(|b| format!("{} × {}", b.units, b.component.name));
            ProductRow {
                id: product.id,
                slug: product.slug,
                name: product.name,
                description: product.description,
                product_type: product.product_type,
                type_label: product.product_type.label().to_owned(),
                sort: product.sort,
                is_bundle: bundle_label.is_some(),
                bundle_label,
            }
        })
        .collect();

    Ok(inertia::render(
        "admin/Products/Index",
        props! {
            products => products,
            filters => json!({
                "search": search,
                "bundle": filters.bundle,
            }),
        },
    ))
}

pub async fn create() -> laravel::Result<Page> {
    let components = component_options(None).await?;

    Ok(inertia::render(
        "admin/Products/Create",
        props! {
            components => components,
            typeOptions => type_options(),
        },
    ))
}

pub async fn store(Valid(input): Valid<SaveProductRequest>) -> laravel::Result<Redirect> {
    let save_input = build_save_input(&input, None).await?;

    let saved = match save_product(None, save_input).await {
        Ok(product) => product,
        Err(err) => return handle_domain_error(err),
    };

    inertia::flash("toast", format!("Created {}", saved.name))?;

    Ok(Redirect::to(format!("/admin/products/{}/edit", saved.id)))
}

pub async fn edit(Params(product_id): Params<i64>) -> laravel::Result<Page> {
    let product = Product::query()
        .filter(Product::id.eq(product_id))
        .with(Product::bundle.with(crate::models::Bundle::component))
        .first()
        .await?
        .or_abort(404)?;

    let components = component_options(Some(product.id)).await?;

    let box_details = product.box_details.as_ref().map(|details: &BoxDetails| {
        json!({
            "weightKg": details.weight_kg,
            "bestFor": details.best_for,
            "freezerGuidance": details.freezer_guidance,
            "contents": details.contents,
        })
    });

    Ok(inertia::render(
        "admin/Products/Edit",
        props! {
            product => json!({
                "id": product.id,
                "slug": product.slug,
                "name": product.name,
                "description": product.description,
                "productType": product.product_type,
                "typeLabel": product.product_type.label(),
                "sort": product.sort,
                "boxDetails": box_details,
                "bundleComponentId": product.bundle.as_ref().map(|b| b.component_product_id),
                "bundleUnits": product.bundle.as_ref().map(|b| b.units).unwrap_or(1),
            }),
            components => components,
            typeOptions => type_options(),
        },
    ))
}

pub async fn update(
    Params(product_id): Params<i64>,
    Valid(input): Valid<SaveProductRequest>,
) -> laravel::Result<Redirect> {
    let mut product = Product::find_or_fail(product_id).await?;
    let save_input = build_save_input(&input, Some(&product)).await?;

    let saved = match save_product(Some(&mut product), save_input).await {
        Ok(saved) => saved,
        Err(err) => return handle_domain_error(err),
    };

    inertia::flash("toast", format!("Saved {}", saved.name))?;

    Ok(Redirect::to(format!("/admin/products/{}/edit", saved.id)))
}

async fn build_save_input(input: &SaveProductRequest, existing: Option<&Product>) -> laravel::Result<SaveProductInput> {
    let effective_type = existing.map(|p| p.product_type).or(input.product_type);

    let box_details = if effective_type == Some(ProductType::Box) {
        let contents: Vec<String> = input
            .contents
            .iter()
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty())
            .collect();
        Some(json!({
            "weight_kg": input.weight_kg.unwrap_or(0),
            "best_for": input.best_for.as_deref().unwrap_or("").trim(),
            "freezer_guidance": input.freezer_guidance.as_deref().unwrap_or("").trim(),
            "contents": contents,
        }))
    } else {
        None
    };

    let (bundle_of, bundle_units, remove_bundle) = if effective_type == Some(ProductType::Delivery) {
        (None, None, false)
    } else if let Some(component_id) = input.bundle_component_id {
        let component = Product::find(component_id).await?;
        let Some(component) = component else {
            invalid!(bundle_component_id => "Choose a valid component product.");
        };
        (Some(component), Some(input.bundle_units.unwrap_or(1)), false)
    } else {
        let had_bundle = match existing {
            Some(prod) => {
                crate::models::Bundle::query()
                    .filter(crate::models::Bundle::product_id.eq(prod.id))
                    .exists()
                    .await?
            }
            None => false,
        };
        (None, None, had_bundle)
    };

    Ok(SaveProductInput {
        slug: if existing.is_none() {
            input.slug.as_deref().map(|s| s.trim().to_owned())
        } else {
            None
        },
        product_type: if existing.is_none() { input.product_type } else { None },
        name: Some(input.name.trim().to_owned()),
        description: Some(input.description.trim().to_owned()),
        sort: input.sort,
        box_details,
        bundle_of,
        bundle_units,
        remove_bundle,
    })
}

fn handle_domain_error(err: laravel::Error) -> laravel::Result<Redirect> {
    if let Some(DomainError::CannotChangeDrop(message)) = err.downcast_ref::<DomainError>() {
        invalid!(name => message.clone());
    }

    Err(err)
}

async fn component_options(exclude_id: Option<i64>) -> laravel::Result<Vec<ComponentOption>> {
    let mut query = Product::query()
        .filter(Product::product_type.ne(ProductType::Delivery))
        .doesnt_have(Product::bundle)
        .order_by(Product::sort)
        .order_by(Product::id);

    if let Some(id) = exclude_id {
        query = query.filter(Product::id.ne(id));
    }

    Ok(query
        .get()
        .await?
        .into_iter()
        .map(|p| ComponentOption { id: p.id, name: p.name })
        .collect())
}

fn type_options() -> Vec<serde_json::Value> {
    [ProductType::Box, ProductType::Extra, ProductType::Delivery]
        .into_iter()
        .map(|kind| {
            json!({
                "value": kind,
                "label": kind.label(),
            })
        })
        .collect()
}
