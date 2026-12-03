use laravel::auth::Authenticated;
use laravel::http::{Json, Redirect, Response};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::actions::drops::{
    SaveDropInput, SetDropItemInput, announce as announce_drop, close_now as close_drop_now, delete as delete_drop,
    disable_early_access as disable_drop_early_access, duplicate as duplicate_drop,
    enable_early_access as enable_drop_early_access, publish as publish_drop, remove_item as remove_drop_item,
    save as save_drop, set_item as set_drop_item, unpublish as unpublish_drop,
};
use crate::actions::preflight::RunDropPreflight;
use crate::config::shop;
use crate::models::{Bundle, Drop, DropItem, DropStatus, Product, ProductType, User};
use crate::services::PaymentGateway;
use crate::support::drop_revenue::DropRevenue;
use crate::support::errors::DomainError;
use crate::support::money;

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

#[laravel::input]
#[validate(authenticated)]
pub struct SetDropItemRequest {
    #[validate(required)]
    pub product_id: i64,
    #[validate(required)]
    pub stripe_price_id: String,
    #[validate(required, min_value(0))]
    pub price_cents: i32,
    pub quantity: Option<i32>,
    #[validate(min_value(1))]
    pub max_per_order: Option<i16>,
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
            opens_at: format_melbourne_with_tz(drop.opens_at),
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
    let opens_at = parse_melbourne_datetime(&input.opens_at).ok_or_else(|| {
        laravel::validation::InvalidInput::new().with("opens_at", "Enter a valid opening date and time.")
    })?;
    let closes_at = match input.closes_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(parse_melbourne_datetime(raw).ok_or_else(|| {
            laravel::validation::InvalidInput::new().with("closes_at", "Enter a valid closing date and time.")
        })?),
        None => None,
    };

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

    Ok(Redirect::to(format!("/admin/drops/{}/edit", saved.id)))
}

pub async fn edit(Params(drop_id): Params<i64>) -> laravel::Result<Page> {
    let mut drop = Drop::query()
        .filter(Drop::id.eq(drop_id))
        .with(Drop::items.with(DropItem::product.with(Product::bundle.with(Bundle::component))))
        .first()
        .await?
        .or_abort(404)?;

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

    let stripe_prices = load_stripe_price_options().await;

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
                .map(format_melbourne)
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

    drop.load_missing(Drop::items).await?;

    Ok(inertia::render(
        "admin/Drops/Edit",
        props! {
            drop => json!({
                "id": drop.id,
                "name": drop.name,
                "opensAt": format_melbourne_input(drop.opens_at),
                "closesAt": drop.closes_at.map(format_melbourne_input),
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

pub async fn update(Params(drop_id): Params<i64>, Valid(input): Valid<SaveDropRequest>) -> laravel::Result<Redirect> {
    let mut drop = Drop::find_or_fail(drop_id).await?;

    let opens_at = parse_melbourne_datetime(&input.opens_at).ok_or_else(|| {
        laravel::validation::InvalidInput::new().with("opens_at", "Enter a valid opening date and time.")
    })?;
    let closes_at = match input.closes_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(parse_melbourne_datetime(raw).ok_or_else(|| {
            laravel::validation::InvalidInput::new().with("closes_at", "Enter a valid closing date and time.")
        })?),
        None => None,
    };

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

    Ok(Redirect::to(format!("/admin/drops/{}/edit", drop.id)))
}

pub async fn destroy(Params(drop_id): Params<i64>) -> laravel::Result<Redirect> {
    let mut drop = Drop::find_or_fail(drop_id).await?;

    if let Err(err) = delete_drop(&mut drop).await {
        inertia::flash("toast_error", err.to_string())?;
        return Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")));
    }

    inertia::flash("toast", "Drop deleted")?;

    Ok(Redirect::to("/admin/drops"))
}

pub async fn save_item(
    Params(drop_id): Params<i64>,
    Valid(input): Valid<SetDropItemRequest>,
) -> laravel::Result<Redirect> {
    let drop = Drop::find_or_fail(drop_id).await?;
    let product = Product::find_or_fail(input.product_id).await?;

    if let Err(err) = set_drop_item(
        &drop,
        &product,
        SetDropItemInput {
            stripe_price_id: Some(input.stripe_price_id.trim().to_owned()),
            price_cents: Some(input.price_cents),
            quantity: input.quantity,
            max_per_order: input.max_per_order,
        },
    )
    .await
    {
        inertia::flash("toast_error", err.to_string())?;
        return Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")));
    }

    inertia::flash("toast", format!("Saved {} on drop", product.name))?;

    Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")))
}

pub async fn remove_item(Params((drop_id, item_id)): Params<(i64, i64)>) -> laravel::Result<Redirect> {
    let item = DropItem::query()
        .filter(DropItem::id.eq(item_id) & DropItem::drop_id.eq(drop_id))
        .first()
        .await?
        .or_abort(404)?;

    if let Err(err) = remove_drop_item(&item).await {
        inertia::flash("toast_error", err.to_string())?;
        return Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")));
    }

    inertia::flash("toast", "Product removed from drop")?;

    Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")))
}

pub async fn preflight(Params(drop_id): Params<i64>) -> laravel::Result<Redirect> {
    let mut drop = Drop::find_or_fail(drop_id).await?;
    let report = RunDropPreflight::run(&mut drop).await?;

    if report.passed {
        inertia::flash(
            "toast",
            "Ready to open: Every price, the stock, delivery and the Stripe webhook check out.",
        )?;
    } else {
        inertia::flash(
            "toast_error",
            format!("Fix before opening: {}", report.problems.join(" ")),
        )?;
    }

    Ok(Redirect::back())
}

pub async fn publish(Params(drop_id): Params<i64>) -> laravel::Result<Redirect> {
    let mut drop = Drop::find_or_fail(drop_id).await?;
    if let Err(err) = publish_drop(&mut drop).await {
        inertia::flash("toast_error", err.to_string())?;
    } else {
        inertia::flash("toast", "Drop published")?;
    }

    Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")))
}

pub async fn unpublish(Params(drop_id): Params<i64>) -> laravel::Result<Redirect> {
    let mut drop = Drop::find_or_fail(drop_id).await?;
    if let Err(err) = unpublish_drop(&mut drop).await {
        inertia::flash("toast_error", err.to_string())?;
    } else {
        inertia::flash("toast", "Drop moved back to draft")?;
    }

    Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")))
}

pub async fn close_now(Params(drop_id): Params<i64>) -> laravel::Result<Redirect> {
    let mut drop = Drop::find_or_fail(drop_id).await?;
    close_drop_now(&mut drop).await?;
    inertia::flash("toast", "The drop is closed")?;

    Ok(Redirect::back())
}

pub async fn duplicate(Params(drop_id): Params<i64>) -> laravel::Result<Redirect> {
    let drop = Drop::find_or_fail(drop_id).await?;
    let copy = duplicate_drop(&drop).await?;
    inertia::flash("toast", "Draft copy created")?;

    Ok(Redirect::to(format!("/admin/drops/{}/edit", copy.id)))
}

pub async fn announce(
    Authenticated(user): Authenticated<User>,
    Params(drop_id): Params<i64>,
) -> laravel::Result<Redirect> {
    let drop = Drop::find_or_fail(drop_id).await?;
    let broadcast = announce_drop(&drop, Some(user.id)).await?;
    inertia::flash(
        "toast",
        "Announcement drafted. Check the wording, send yourself a test, then schedule it for when the drop opens.",
    )?;

    Ok(Redirect::to(format!("/admin/sms-broadcasts/{}/edit", broadcast.id)))
}

pub async fn enable_early_access(Params(drop_id): Params<i64>, request: Request) -> laravel::Result<Redirect> {
    #[laravel::input]
    #[validate(authenticated)]
    #[derive(Default)]
    struct EarlyAccessBody {
        #[serde(default)]
        new_link: bool,
    }

    let body: EarlyAccessBody = request.parse().unwrap_or_default();
    let mut drop = Drop::find_or_fail(drop_id).await?;

    match enable_drop_early_access(&mut drop, body.new_link).await {
        Ok(_) => {
            let msg = if body.new_link {
                "New link made. Copy it below."
            } else {
                "Early access is on. Copy the link below."
            };
            inertia::flash("toast", msg)?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")))
}

pub async fn disable_early_access(Params(drop_id): Params<i64>) -> laravel::Result<Redirect> {
    let mut drop = Drop::find_or_fail(drop_id).await?;

    match disable_drop_early_access(&mut drop).await {
        Ok(_) => {
            inertia::flash("toast", "Early access is off.")?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(Redirect::to(format!("/admin/drops/{drop_id}/edit")))
}

pub async fn active_prices() -> laravel::Result<Response> {
    Ok(Json(load_stripe_price_options().await).into_response())
}

async fn load_stripe_price_options() -> Vec<serde_json::Value> {
    let Ok(gateway) = laravel::resolve::<dyn PaymentGateway>().await else {
        return Vec::new();
    };
    let Ok(mut prices) = gateway.active_prices().await else {
        return Vec::new();
    };

    prices.sort_by(|a, b| {
        let a_name = a.product_name.as_deref().unwrap_or("").to_ascii_lowercase();
        let b_name = b.product_name.as_deref().unwrap_or("").to_ascii_lowercase();
        a_name.cmp(&b_name).then_with(|| a.unit_amount.cmp(&b.unit_amount))
    });

    prices
        .into_iter()
        .map(|price| {
            let mut label_parts = Vec::new();
            if let Some(ref name) = price.product_name
                && !name.is_empty()
            {
                label_parts.push(name.clone());
            }
            if let Some(amount) = price.unit_amount {
                label_parts.push(money::format(amount));
            }
            label_parts.push(price.id.clone());

            json!({
                "id": price.id,
                "label": label_parts.join(" · "),
                "unitAmount": price.unit_amount,
                "productName": price.product_name,
            })
        })
        .collect()
}

fn format_cents(cents: i64) -> String {
    money::format(cents.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

fn handle_drop_error(err: laravel::Error) -> laravel::Result<Redirect> {
    if let Some(DomainError::CannotChangeDrop(message)) = err.downcast_ref::<DomainError>() {
        invalid!(opens_at => message.clone());
    }
    Err(err)
}

pub(crate) fn parse_melbourne_datetime(raw: &str) -> Option<Timestamp> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(ts) = trimmed.parse::<Timestamp>() {
        return Some(ts);
    }

    let normalized = trimmed.replace(' ', "T");
    let dt = DateTime::strptime("%Y-%m-%dT%H:%M", &normalized)
        .or_else(|_| DateTime::strptime("%Y-%m-%dT%H:%M:%S", &normalized))
        .ok()?;

    dt.in_tz(shop::TIMEZONE).ok().map(|z| z.timestamp())
}

fn format_melbourne_input(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%Y-%m-%dT%H:%M"))
        .unwrap_or_else(|_| ts.format("%Y-%m-%dT%H:%M"))
}

fn format_melbourne(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%-I:%M%P %a %-d %b"))
        .unwrap_or_else(|_| ts.format("%-I:%M%P %a %-d %b"))
}

fn format_melbourne_with_tz(ts: Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b %Y, %-I:%M%P %Z"))
        .unwrap_or_else(|_| ts.format("%a %-d %b %Y, %-I:%M%P"))
}
