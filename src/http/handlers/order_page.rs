use std::collections::BTreeMap;

use laravel::head::{self, Robots};
use laravel::http::Request;
use laravel::prelude::*;
use laravel::view::View;
use serde::Serialize;
use serde_json::json;

use crate::http::handlers::pages;
use crate::models::{Drop, DropItem, DropStatus, Product, ProductType};
use crate::stock::snapshot::DropSnapshot;
use crate::support::fonts::FontAssets;
use crate::support::melbourne;
use crate::support::money;
use crate::support::responsive_images::ResponsiveImages;
use crate::support::stock_label;

#[derive(Clone, Debug, Serialize)]
pub struct OrderFormBox {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub best_for: String,
    pub contents: Vec<String>,
    pub freezer_guidance: String,
    pub price: i32,
    pub price_formatted: String,
    pub per_kg_formatted: Option<String>,
    pub available: i32,
    pub stock_label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OrderFormExtra {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub price: i32,
    pub price_formatted: String,
    pub available: i32,
    pub stock_label: String,
    pub max_per_order: i16,
}

#[derive(Clone, Debug, Serialize)]
pub struct OrderFormDeliveryFee {
    pub id: i64,
    pub price: i32,
    pub price_formatted: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OrderFormDeliveryDay {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OrderFormItemJs {
    pub slug: String,
    pub name: String,
    pub price: i32,
    pub max: i16,
    pub available: i32,
    pub pool: String,
    pub units: i32,
    pub box_item: bool,
}

pub async fn show(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let mut drop = Drop::featured().await?;
    if let Some(ref mut d) = drop {
        d.load(Drop::items.with(DropItem::product.with(Product::bundle)))
            .await?;
        if d.status().await? == DropStatus::Closed {
            drop = None;
        }
    }

    let announced_label = if drop.is_none() {
        Drop::announced().await?.map(|d| d.announced_label())
    } else {
        None
    };

    render_order_page(&request, &fonts, &images, drop.as_ref(), announced_label, None).await
}

pub(crate) async fn render_order_page(
    request: &Request,
    fonts: &FontAssets,
    images: &ResponsiveImages,
    drop: Option<&Drop>,
    announced_label: Option<String>,
    early_access_token: Option<&str>,
) -> laravel::Result<View> {
    head::merge(
        pages::page_head(
            request,
            "Order Beef Boxes and Cuts",
            "Order Ferguson Livestock Murray Grey beef boxes and individual cuts when a drop is open.",
        )
        .robots([Robots::NoIndex, Robots::Follow]),
    );

    let mut base = pages::base_layout_data(request, fonts, images, &["source-sans", "cormorant"]);
    let is_early_access = early_access_token.is_some();

    let (scripts, drop_status_url, drop_poll_ms_override, ad_tracking, meta_events) = match (drop, early_access_token) {
        (Some(d), Some(token)) => (
            json!(["resources/js/order-form.js"]),
            json!(format!("/early/{token}/stock")),
            Some(10000_u64),
            json!(false),
            json!([["ViewContent", { "content_name": d.name }, null]]),
        ),
        (Some(d), None) => (
            json!(["resources/js/order-form.js"]),
            serde_json::Value::Null,
            None,
            json!(true),
            json!([["ViewContent", { "content_name": d.name }, null]]),
        ),
        (None, _) => (json!([]), serde_json::Value::Null, None, json!(true), json!([])),
    };

    if let Some(obj) = base.as_object_mut() {
        obj.insert("extra_scripts".to_owned(), scripts);
        obj.insert("drop_status_url".to_owned(), drop_status_url);
        if let Some(poll_ms) = drop_poll_ms_override {
            obj.insert("drop_poll_ms".to_owned(), json!(poll_ms));
        }
        obj.insert("ad_tracking".to_owned(), ad_tracking);
        obj.insert("meta_events".to_owned(), meta_events);
        obj.insert("announced_label".to_owned(), json!(announced_label));
        obj.insert("early_access_token".to_owned(), json!(early_access_token));
        obj.insert("is_early_access".to_owned(), json!(is_early_access));

        if let Some(drop) = drop {
            let order_form = build_order_form_data(drop, early_access_token).await?;
            obj.insert("drop".to_owned(), order_form);
        } else {
            obj.insert("drop".to_owned(), serde_json::Value::Null);
            let live_drop = pages::LiveDropView::current().await?;
            obj.insert("live_drop".to_owned(), serde_json::to_value(live_drop)?);
        }
    }

    Ok(view("pages.order", base))
}

async fn build_order_form_data(drop: &Drop, early_access_token: Option<&str>) -> laravel::Result<serde_json::Value> {
    let early_access = early_access_token.is_some();
    let (stock_items, held) = if early_access {
        let stock = DropSnapshot::stock_of(drop).await?;
        (stock.items, stock.held)
    } else {
        let snapshot = DropSnapshot::current().await?;
        (snapshot.items, snapshot.held)
    };

    let status = drop.status().await?;
    let status_str = match status {
        DropStatus::Draft => "draft",
        DropStatus::Announced => "announced",
        DropStatus::Scheduled => "scheduled",
        DropStatus::Live => "live",
        DropStatus::SoldOut => "sold_out",
        DropStatus::Closed => "closed",
    };
    let is_open = status.is_open() || (early_access && drop.accepts_early_orders().await?);

    let mut sorted_items: Vec<&DropItem> = drop.items.iter().collect();
    sorted_items.sort_by_key(|item| (item.product.sort, item.id));

    let available_of = |item: &DropItem| -> i32 {
        stock_items
            .get(&item.product.slug)
            .map(|entry| entry.available)
            .unwrap_or(0)
    };

    let boxes: Vec<OrderFormBox> = sorted_items
        .iter()
        .filter(|item| item.product.product_type == ProductType::Box)
        .map(|item| {
            let available = available_of(item);
            let weight = item
                .product
                .box_details
                .as_ref()
                .map(|b| i32::from(b.weight_kg))
                .unwrap_or(0);
            let per_kg_formatted = (weight > 0).then(|| money::per_kg(item.price / weight));
            let details = item.product.box_details.as_ref();
            OrderFormBox {
                id: item.id,
                slug: item.product.slug.clone(),
                name: item.product.name.clone(),
                best_for: details.map(|b| b.best_for.clone()).unwrap_or_default(),
                contents: details.map(|b| b.contents.clone()).unwrap_or_default(),
                freezer_guidance: details.map(|b| b.freezer_guidance.clone()).unwrap_or_default(),
                price: item.price,
                price_formatted: money::format(item.price),
                per_kg_formatted,
                available,
                stock_label: stock_label::text(available),
            }
        })
        .collect();

    let extras: Vec<OrderFormExtra> = sorted_items
        .iter()
        .filter(|item| item.product.product_type == ProductType::Extra)
        .map(|item| {
            let available = available_of(item);
            OrderFormExtra {
                id: item.id,
                slug: item.product.slug.clone(),
                name: item.product.name.clone(),
                description: item.product.description.clone(),
                price: item.price,
                price_formatted: money::format(item.price),
                available,
                stock_label: stock_label::text(available),
                max_per_order: item.max_per_order,
            }
        })
        .collect();

    let delivery_fee = sorted_items
        .iter()
        .find(|item| item.product.product_type == ProductType::Delivery)
        .map(|item| OrderFormDeliveryFee {
            id: item.id,
            price: item.price,
            price_formatted: money::format(item.price),
        });

    let mut items_js: BTreeMap<i64, serde_json::Value> = BTreeMap::new();
    for item in &sorted_items {
        if item.product.product_type == ProductType::Delivery {
            continue;
        }
        let snap = stock_items.get(&item.product.slug);
        items_js.insert(
            item.id,
            json!({
                "slug": item.product.slug,
                "name": item.product.name,
                "price": item.price,
                "max": item.max_per_order,
                "available": snap.map(|s| s.available).unwrap_or(0),
                "pool": snap.map(|s| s.pool.as_str()).unwrap_or(item.product.slug.as_str()),
                "units": snap.map(|s| s.units).unwrap_or(1),
                "box": item.product.product_type == ProductType::Box,
            }),
        );
    }

    let any_box_left = boxes.iter().any(|b| b.available > 0);
    let any_extra_left = extras.iter().any(|e| e.available > 0);
    let delivery_days: Vec<OrderFormDeliveryDay> = drop
        .delivery_day_choices()
        .into_iter()
        .map(|(value, label)| OrderFormDeliveryDay { value, label })
        .collect();

    let opens_at_iso = drop.opens_at.format("%Y-%m-%dT%H:%M:%SZ");
    let opens_at_formatted = melbourne::long_datetime(drop.opens_at);

    let items_js_json = serde_json::to_string(&items_js)?;

    Ok(json!({
        "id": drop.id,
        "name": drop.name,
        "status": status_str,
        "status_is_open": status.is_open(),
        "open": is_open,
        "opens_at_iso": opens_at_iso,
        "opens_at_formatted": opens_at_formatted,
        "pickup_times": drop.pickup_times(),
        "delivery_weekdays": drop.delivery_weekdays(),
        "delivery_days": delivery_days,
        "boxes": boxes,
        "extras": extras,
        "any_box_left": any_box_left,
        "any_extra_left": any_extra_left,
        "delivery_fee": delivery_fee,
        "items_js": items_js,
        "items_js_json": items_js_json,
        "held": held,
        "early_access": early_access,
        "early_access_token": early_access_token,
    }))
}
