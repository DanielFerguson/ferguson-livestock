use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::actions::drops::{
    SaveDropInput, delete as delete_drop, publish as publish_drop, save as save_drop, unpublish as unpublish_drop,
};
use crate::config::shop;
use crate::http::handlers::admin::stripe_prices;
use crate::models::{Bundle, Drop, DropItem, DropStatus, Product, ProductType};
use crate::support::drop_revenue::DropRevenue;
use crate::support::errors::DomainError;
use crate::support::{melbourne, money};

#[laravel::input]
#[validate(authenticated)]
pub struct SaveDropRequest {
    #[validate(required, max_length(100))]
    pub name: String,
    #[validate(required)]
    pub opens_at: String,
    pub closes_at: Option<String>,
    #[serde(default)]
    pub delivery_days: Vec<String>,
    #[serde(default)]
    pub published: bool,
    #[serde(default)]
    pub announced: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropListRow {
    pub id: i64,
    pub name: String,
    pub opens_at: String,
    pub status: DropStatus,
    pub status_label: String,
    pub status_color: String,
    pub is_open: bool,
    pub preflight_label: String,
    pub preflight_color: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropItemRow {
    pub id: i64,
    pub product_id: i64,
    pub product_name: String,
    pub product_type: ProductType,
    pub stripe_price_id: String,
    pub price_cents: i32,
    pub price_formatted: String,
    pub quantity: Option<i32>,
    pub available: Option<i32>,
    pub committed: i32,
    pub max_per_order: i16,
    pub has_own_stock: bool,
    pub is_bundle: bool,
    pub shared_stock_note: Option<String>,
    pub can_remove: bool,
    pub remove_blocker: Option<String>,
}

pub async fn index() -> laravel::Result<Page> {
    let drops = Drop::query()
        .with(Drop::items)
        .order_by(Drop::opens_at.desc())
        .order_by(Drop::id.desc())
        .get()
        .await?;

    let mut rows = Vec::with_capacity(drops.len());
    for drop in drops {
        let status = drop.status().await?;
        let (preflight_label, preflight_color) = match &drop.preflight_report {
            None => ("Not run".to_owned(), "gray".to_owned()),
            Some(report) if report.passed => ("Passed".to_owned(), "success".to_owned()),
            Some(report) => (format!("{} to fix", report.problems.len()), "danger".to_owned()),
        };

        rows.push(DropListRow {
            id: drop.id,
            name: drop.name,
            opens_at: melbourne::datetime_with_tz(drop.opens_at),
            status,
            status_label: status.label().to_owned(),
            status_color: status.color().to_owned(),
            is_open: status.is_open(),
            preflight_label,
            preflight_color,
        });
    }

    Ok(inertia::render(
        "admin/Drops/Index",
        props! {
            drops => rows,
        },
    ))
}

pub async fn create() -> laravel::Result<Page> {
    Ok(inertia::render("admin/Drops/Create", props! {}))
}

pub async fn store(Valid(input): Valid<SaveDropRequest>) -> laravel::Result<Redirect> {
    let (opens_at, closes_at) = parse_drop_window(&input.opens_at, input.closes_at.as_deref())?;

    let delivery_days: Vec<String> = input
        .delivery_days
        .iter()
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty())
        .collect();

    let mut saved = match save_drop(
        None,
        SaveDropInput {
            name: Some(input.name),
            opens_at: Some(opens_at),
            closes_at: Some(closes_at),
            delivery_days: Some(delivery_days),
            announced: if input.published { None } else { Some(input.announced) },
        },
    )
    .await
    {
        Ok(drop) => drop,
        Err(err) => return handle_drop_error(err),
    };

    if input.published
        && let Err(err) = publish_drop(&mut saved).await
    {
        inertia::flash("toast_error", err.to_string())?;
    } else {
        inertia::flash("toast", format!("Created {}", saved.name))?;
    }

    Ok(redirect!(edit, &saved))
}

pub async fn edit(mut drop: Drop) -> laravel::Result<Page> {
    drop.load(Drop::items.with(DropItem::product.with(Product::bundle.with(Bundle::component))))
        .await?;

    let status = drop.status().await?;
    let accepts_early = drop.accepts_early_orders().await?;
    let has_ended = drop.has_ended().await?;
    let can_delete = drop.why_it_cant_be_deleted().await?.is_none();
    let revenue = DropRevenue::for_drop(&drop).await?;

    let mut items_sorted = drop.items.to_vec();
    items_sorted.sort_by_key(|item| (item.product.sort, item.id));

    let mut item_rows = Vec::with_capacity(items_sorted.len());
    for item in items_sorted {
        let remove_blocker = item.why_it_cant_be_removed().await?;
        let shared_stock_note = item.product.bundle.as_ref().map(|b| {
            format!(
                "A bundle of {} × {}. It uses that product's stock, so add {} to this drop too.",
                b.units, b.component.name, b.component.name
            )
        });

        item_rows.push(DropItemRow {
            id: item.id,
            product_id: item.product_id,
            product_name: item.product.name.clone(),
            product_type: item.product.product_type,
            stripe_price_id: item.stripe_price_id.clone(),
            price_cents: item.price,
            price_formatted: money::format(item.price),
            quantity: item.quantity,
            available: item.available,
            committed: item.committed(),
            max_per_order: item.max_per_order,
            has_own_stock: item.product.has_own_stock(),
            is_bundle: item.product.is_bundle(),
            shared_stock_note,
            can_remove: remove_blocker.is_none(),
            remove_blocker,
        });
    }

    let products = Product::query()
        .with(Product::bundle.with(Bundle::component))
        .order_by(Product::sort)
        .order_by(Product::id)
        .get()
        .await?;

    let product_options: Vec<serde_json::Value> = products
        .into_iter()
        .map(|p| {
            let shared_note = p.bundle.as_ref().map(|b| {
                format!(
                    "A bundle of {} × {}. It uses that product's stock.",
                    b.units, b.component.name
                )
            });
            json!({
                "id": p.id,
                "name": p.name,
                "productType": p.product_type,
                "hasOwnStock": p.has_own_stock(),
                "isBundle": p.is_bundle(),
                "sharedStockNote": shared_note,
            })
        })
        .collect();

    let stripe_prices = stripe_prices::load_options().await;

    let early_access_url = if accepts_early {
        drop.early_access_token.as_deref().map(|token| {
            format!(
                "{}/early/{token}",
                laravel::config().section::<shop::ShopConfig>().canonical_url()
            )
        })
    } else {
        None
    };

    let preflight_description = match &drop.preflight_report {
        None => "Not run yet. It runs automatically 10 minutes before the drop opens, or use “Run pre-flight check”."
            .to_owned(),
        Some(report) => {
            let checked = report
                .checked_at
                .parse::<Timestamp>()
                .ok()
                .map(melbourne::time_and_date)
                .unwrap_or_else(|| report.checked_at.clone());
            if report.passed {
                format!("Passed at {checked}.")
            } else {
                format!("Found problems at {checked}: {}", report.problems.join(" "))
            }
        }
    };

    let avg_order_cents = if revenue.orders > 0 {
        ((revenue.revenue as f64 / revenue.orders as f64) / 100.0).round() as i64 * 100
    } else {
        0
    };

    let revenue_prop = json!({
        "revenueCents": revenue.revenue,
        "revenueFormatted": format_cents(revenue.revenue),
        "refundedCents": revenue.refunded,
        "refundedFormatted": format_cents(revenue.refunded),
        "orders": revenue.orders,
        "beefCents": revenue.beef,
        "beefFormatted": format_cents(revenue.beef),
        "deliveryFeesCents": revenue.delivery_fees,
        "deliveryFeesFormatted": format_cents(revenue.delivery_fees),
        "averageOrderFormatted": if revenue.orders > 0 { format_cents(avg_order_cents) } else { "—".to_owned() },
        "cashOwedCents": revenue.cash_owed,
        "cashOwedFormatted": format_cents(revenue.cash_owed),
        "cashOrders": revenue.cash_orders,
        "atCheckoutCents": revenue.at_checkout,
        "atCheckoutFormatted": format_cents(revenue.at_checkout),
        "ordersAtCheckout": revenue.orders_at_checkout,
    });

    Ok(inertia::render(
        "admin/Drops/Edit",
        props! {
            drop => json!({
                "id": drop.id,
                "name": drop.name,
                "opensAt": melbourne::input(drop.opens_at),
                "closesAt": drop.closes_at.map(melbourne::input),
                "published": drop.published_at.is_some(),
                "announced": drop.announced_at.is_some(),
                "deliveryDays": drop.delivery_days.0,
                "status": status,
                "statusLabel": status.label(),
                "statusColor": status.color(),
                "isOpen": status.is_open(),
                "canUnpublish": status == DropStatus::Scheduled,
                "acceptsEarlyOrders": accepts_early,
                "hasEarlyToken": drop.early_access_token.is_some(),
                "earlyAccessUrl": early_access_url,
                "hasEnded": has_ended,
                "canDelete": can_delete,
                "preflightReport": drop.preflight_report,
                "preflightDescription": preflight_description,
            }),
            items => item_rows,
            revenue => revenue_prop,
            productOptions => product_options,
            stripePrices => stripe_prices,
        },
    ))
}

pub async fn update(mut drop: Drop, Valid(input): Valid<SaveDropRequest>) -> laravel::Result<Redirect> {
    let (opens_at, closes_at) = parse_drop_window(&input.opens_at, input.closes_at.as_deref())?;

    let delivery_days: Vec<String> = input
        .delivery_days
        .iter()
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty())
        .collect();

    let announced_flag = if drop.published_at.is_some() || input.published {
        None
    } else {
        Some(input.announced)
    };

    if let Err(err) = save_drop(
        Some(&mut drop),
        SaveDropInput {
            name: Some(input.name),
            opens_at: Some(opens_at),
            closes_at: Some(closes_at),
            delivery_days: Some(delivery_days),
            announced: announced_flag,
        },
    )
    .await
    {
        return handle_drop_error(err);
    }

    if input.published && drop.published_at.is_none() {
        if let Err(err) = publish_drop(&mut drop).await {
            return handle_drop_error(err);
        }
    } else if !input.published
        && drop.published_at.is_some()
        && let Err(err) = unpublish_drop(&mut drop).await
    {
        return handle_drop_error(err);
    }

    inertia::flash("toast", "Saved")?;

    Ok(redirect!(edit, &drop))
}

pub async fn destroy(mut drop: Drop) -> laravel::Result<Redirect> {
    if let Err(err) = delete_drop(&mut drop).await {
        inertia::flash("toast_error", err.to_string())?;
        return Ok(redirect!(edit, &drop));
    }

    inertia::flash("toast", "Drop deleted")?;

    Ok(redirect!(index))
}

fn format_cents(cents: i64) -> String {
    money::format(cents.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

fn parse_drop_window(opens_at: &str, closes_at: Option<&str>) -> laravel::Result<(Timestamp, Option<Timestamp>)> {
    let Some(opens_at) = melbourne::parse_datetime(opens_at) else {
        invalid!(opens_at => "Enter a valid opening date and time.");
    };
    let closes_at = match closes_at.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => match melbourne::parse_datetime(raw) {
            Some(ts) => Some(ts),
            None => invalid!(closes_at => "Enter a valid closing date and time."),
        },
        None => None,
    };
    Ok((opens_at, closes_at))
}

fn handle_drop_error(err: laravel::Error) -> laravel::Result<Redirect> {
    if let Some(DomainError::CannotChangeDrop(message)) = err.downcast_ref::<DomainError>() {
        invalid!(opens_at => message.clone());
    }
    Err(err)
}
