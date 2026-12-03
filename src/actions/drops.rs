use std::collections::BTreeSet;

use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::{Timestamp, civil::Date};

use crate::actions::broadcasts::{SaveBroadcast, SaveBroadcastInput};
use crate::config::shop;
use crate::jobs::run_drop_preflight::RunDropPreflightWhenDue;
use crate::models::{Bundle, Drop, DropItem, DropStatus, Product, SmsBroadcast};
use crate::services::{PaymentGateway, PriceCheck};
use crate::sms::drop_announcement::DropAnnouncement;
use crate::stock::snapshot::{DropSnapshot, clear_marketing_cache};
use crate::support::errors::DomainError;

#[derive(Clone, Debug, Default)]
pub struct SaveDropInput {
    pub name: Option<String>,
    pub opens_at: Option<Timestamp>,
    pub closes_at: Option<Option<Timestamp>>,
    pub delivery_days: Option<Vec<String>>,
    pub announced: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct SetDropItemInput {
    pub stripe_price_id: Option<String>,
    pub price_cents: Option<i32>,
    pub quantity: Option<i32>,
    pub max_per_order: Option<i16>,
}

pub async fn save(mut drop: Option<&mut Drop>, input: SaveDropInput) -> laravel::Result<Drop> {
    let mut normalized_name = None;
    if let Some(raw_name) = input.name {
        let trimmed = raw_name.trim().to_owned();
        if trimmed.is_empty() || trimmed.chars().count() > 100 {
            return Err(
                DomainError::CannotChangeDrop("A drop needs a name of up to 100 characters.".to_owned()).into(),
            );
        }
        normalized_name = Some(trimmed);
    }

    if drop.is_none() && input.opens_at.is_none() {
        return Err(DomainError::CannotChangeDrop("A new drop needs an opening time.".to_owned()).into());
    }

    if drop.is_none() && normalized_name.is_none() {
        return Err(DomainError::CannotChangeDrop("A new drop needs a name.".to_owned()).into());
    }

    let opens_at = input
        .opens_at
        .or_else(|| drop.as_ref().map(|d| d.opens_at))
        .expect("checked above");

    let closes_at = match input.closes_at {
        Some(value) => value,
        None => drop.as_ref().and_then(|d| d.closes_at),
    };

    if let Some(close) = closes_at
        && close <= opens_at
    {
        return Err(DomainError::CannotChangeDrop("Orders must close after they open.".to_owned()).into());
    }

    let delivery_days = match input.delivery_days {
        Some(days) => Some(validate_delivery_days(&days)?),
        None => None,
    };

    let announced_at_update = match input.announced {
        Some(flag) => {
            if drop.as_ref().is_some_and(|d| d.published_at.is_some()) {
                return Err(DomainError::CannotChangeDrop(
                    "A published drop is already visible to customers; there is nothing to announce.".to_owned(),
                )
                .into());
            }
            if flag {
                Some(Some(
                    drop.as_ref()
                        .and_then(|d| d.announced_at)
                        .unwrap_or_else(|| laravel::now().timestamp()),
                ))
            } else {
                Some(None)
            }
        }
        None => None,
    };

    if let Some(existing) = drop.as_ref()
        && existing.published_at.is_some()
    {
        assert_no_clash(opens_at, closes_at, Some(existing.id)).await?;
    }

    let saved = db::transaction(async |_| {
        if let Some(existing) = drop.as_deref_mut() {
            let next_name = normalized_name.clone().unwrap_or_else(|| existing.name.clone());
            let next_days = db::Json(
                delivery_days
                    .clone()
                    .unwrap_or_else(|| existing.delivery_days.0.clone()),
            );
            let next_announced = announced_at_update.unwrap_or(existing.announced_at);

            update!(existing {
                name: next_name,
                opens_at,
                closes_at,
                delivery_days: next_days,
                announced_at: next_announced,
            })
            .await?;

            existing.refresh().await?;
            Ok(existing.clone())
        } else {
            let name = normalized_name.clone().expect("checked above");
            let days = db::Json(delivery_days.clone().unwrap_or_default());
            let announced_at = announced_at_update.flatten();

            let created = create!(Drop {
                name,
                opens_at,
                closes_at,
                delivery_days: days,
                announced_at,
            })
            .await?;

            Ok(created)
        }
    })
    .await?;

    invalidate_caches().await?;
    RunDropPreflightWhenDue::time_for(&saved).await?;

    Ok(saved)
}

pub async fn assert_no_clash(
    opens_at: Timestamp,
    closes_at: Option<Timestamp>,
    ignoring: Option<i64>,
) -> laravel::Result<()> {
    if let Some(clash) = Drop::conflicting_with(opens_at, closes_at, ignoring).await? {
        let opens = clash
            .opens_at
            .in_tz(shop::TIMEZONE)
            .map(|z| z.format("%-I:%M%P %a %-d %b"))
            .unwrap_or_else(|_| clash.opens_at.format("%-I:%M%P %a %-d %b"));

        return Err(DomainError::CannotChangeDrop(format!(
            "This overlaps “{}”, which opens at {opens}. Only one drop can be open at a time.",
            clash.name
        ))
        .into());
    }

    Ok(())
}

pub async fn publish_blocker(drop: &Drop) -> laravel::Result<Option<String>> {
    let mut drop = drop.clone();
    drop.load_missing(Drop::items).await?;

    if drop.published_at.is_some() {
        return Ok(Some("This drop is already published.".to_owned()));
    }

    if drop
        .closes_at
        .is_some_and(|closes_at| closes_at <= laravel::now().timestamp())
    {
        return Ok(Some(
            "This drop’s closing time has already passed. Change it first.".to_owned(),
        ));
    }

    if drop.items.is_empty() {
        return Ok(Some("Add at least one product before publishing.".to_owned()));
    }

    match assert_no_clash(drop.opens_at, drop.closes_at, Some(drop.id)).await {
        Ok(()) => Ok(None),
        Err(err) => Ok(Some(err.to_string())),
    }
}

pub async fn publish(drop: &mut Drop) -> laravel::Result<Drop> {
    drop.load_missing(Drop::items).await?;

    if let Some(blocker) = publish_blocker(drop).await? {
        return Err(DomainError::CannotChangeDrop(blocker).into());
    }

    let now = laravel::now().timestamp();
    update!(drop {
        published_at: Some(now),
    })
    .await?;

    drop.refresh().await?;
    invalidate_caches().await?;
    RunDropPreflightWhenDue::time_for(drop).await?;

    Ok(drop.clone())
}

pub async fn unpublish(drop: &mut Drop) -> laravel::Result<Drop> {
    if drop.status().await? != DropStatus::Scheduled {
        return Err(DomainError::CannotChangeDrop(
            "Only a published drop that has not opened yet can go back to a draft. Use close-drop-now for one that is open.".to_owned(),
        )
        .into());
    }

    update!(drop {
        published_at: None::<Timestamp>,
    })
    .await?;

    drop.refresh().await?;
    invalidate_caches().await?;

    Ok(drop.clone())
}

pub async fn delete(drop: &mut Drop) -> laravel::Result<()> {
    drop.load_missing(Drop::items).await?;

    if let Some(reason) = drop.why_it_cant_be_deleted().await? {
        return Err(DomainError::CannotChangeDrop(reason.to_owned()).into());
    }

    Drop::query().filter(Drop::id.eq(drop.id)).delete().await?;
    invalidate_caches().await?;

    Ok(())
}

pub async fn duplicate(drop: &Drop) -> laravel::Result<Drop> {
    let copy = drop.duplicate_as_draft().await?;
    invalidate_caches().await?;
    Ok(copy)
}

pub async fn close_now(drop: &mut Drop) -> laravel::Result<()> {
    drop.close_now().await?;
    invalidate_caches().await?;
    Ok(())
}

pub async fn enable_early_access(drop: &mut Drop, new_link: bool) -> laravel::Result<Drop> {
    drop.load_missing(Drop::items).await?;

    if drop.has_ended().await? {
        return Err(
            DomainError::CannotChangeDrop("This drop has closed, so it can’t take early orders.".to_owned()).into(),
        );
    }

    if drop.items.is_empty() {
        return Err(DomainError::CannotChangeDrop(
            "Add products to this drop before turning on early access.".to_owned(),
        )
        .into());
    }

    if drop.early_access_token.is_none() || new_link {
        drop.start_early_access().await?;
    }

    drop.refresh().await?;
    invalidate_caches().await?;

    Ok(drop.clone())
}

pub async fn disable_early_access(drop: &mut Drop) -> laravel::Result<Drop> {
    if drop.early_access_token.is_some() {
        drop.stop_early_access().await?;
    }

    drop.refresh().await?;
    invalidate_caches().await?;

    Ok(drop.clone())
}

pub async fn set_item(drop: &Drop, product: &Product, input: SetDropItemInput) -> laravel::Result<DropItem> {
    let mut product = product.clone();
    product.load_missing(Product::bundle.with(Bundle::component)).await?;

    let existing = DropItem::query()
        .filter(DropItem::drop_id.eq(drop.id) & DropItem::product_id.eq(product.id))
        .first()
        .await?;

    if let Some(bundle) = product.bundle.as_ref() {
        let has_component = DropItem::query()
            .filter(
                DropItem::drop_id.eq(drop.id)
                    & DropItem::product_id.eq(bundle.component_product_id)
                    & DropItem::quantity.is_not_null(),
            )
            .exists()
            .await?;

        if !has_component {
            return Err(DomainError::CannotChangeDrop(format!(
                "{} is sold from {} stock. Add {} (with a quantity) to this drop first.",
                product.name, bundle.component.name, bundle.component.name
            ))
            .into());
        }
    }

    let stripe_price_id = input
        .stripe_price_id
        .or_else(|| existing.as_ref().map(|item| item.stripe_price_id.clone()))
        .ok_or_else(|| {
            DomainError::CannotChangeDrop(format!(
                "{} needs a Stripe price. Use list-stripe-prices to choose one.",
                product.name
            ))
        })?;

    let gateway = laravel::resolve::<dyn PaymentGateway>().await?;

    let price = match gateway.retrieve_price(&stripe_price_id).await {
        Ok(price) => price,
        Err(_) => {
            return Err(DomainError::CannotChangeDrop(
                "Could not reach Stripe to check this price. Try again in a minute.".to_owned(),
            )
            .into());
        }
    };

    let price_cents = input
        .price_cents
        .or_else(|| price.as_ref().and_then(|p| p.unit_amount))
        .or_else(|| existing.as_ref().map(|item| item.price))
        .ok_or_else(|| {
            DomainError::CannotChangeDrop(
                "Give a price in cents; Stripe has no fixed amount for this price.".to_owned(),
            )
        })?;

    let problems = PriceCheck::problems(price.as_ref(), price_cents);
    if !problems.is_empty() {
        return Err(DomainError::CannotChangeDrop(problems.join(" ")).into());
    }

    if let Some(max_per_order) = input.max_per_order
        && max_per_order < 1
    {
        return Err(DomainError::CannotChangeDrop("The limit per order must be at least 1.".to_owned()).into());
    }

    if let Some(quantity) = input.quantity
        && quantity < 0
    {
        return Err(DomainError::CannotChangeDrop("Stock cannot be negative.".to_owned()).into());
    }

    if product.has_own_stock() && input.quantity.is_none() && existing.as_ref().is_none_or(|item| !item.has_own_stock())
    {
        return Err(DomainError::CannotChangeDrop(format!("{} needs a stock quantity.", product.name)).into());
    }

    if !product.has_own_stock() && input.quantity.is_some() {
        let message = if let Some(bundle) = product.bundle.as_ref() {
            format!(
                "{} is sold from {} stock ({} each), so it has no quantity of its own. Set {}'s quantity instead.",
                product.name, bundle.component.name, bundle.units, bundle.component.name
            )
        } else {
            format!("{} is a fee with no stock, so it has no quantity to set.", product.name)
        };
        return Err(DomainError::CannotChangeDrop(message).into());
    }

    let drop_id = drop.id;
    let product_id = product.id;
    let product_name = product.name.clone();
    let max_per_order = input.max_per_order;
    let quantity = input.quantity;

    let mut saved = db::transaction(async |_| {
        if let Some(mut item) = existing.clone() {
            let next_max = max_per_order.unwrap_or(item.max_per_order);
            update!(item {
                price: price_cents,
                stripe_price_id: stripe_price_id.clone(),
                max_per_order: next_max,
            })
            .await?;

            if let Some(qty) = quantity
                && let Err(err) = item.adjust_quantity_to(qty).await
            {
                if let Some(DomainError::QuantityBelowCommitted { committed }) = err.downcast_ref::<DomainError>() {
                    return Err(DomainError::CannotChangeDrop(format!(
                        "{product_name}: {committed} units are already held or sold, so the quantity can't be lower than that."
                    ))
                    .into());
                }
                return Err(err);
            }

            item.refresh().await?;
            Ok(item)
        } else {
            let item = create!(DropItem {
                drop_id,
                product_id,
                price: price_cents,
                stripe_price_id: stripe_price_id.clone(),
                quantity,
                available: quantity,
                max_per_order: max_per_order.unwrap_or(10),
            })
            .await?;

            Ok(item)
        }
    })
    .await?;

    saved
        .load_missing(DropItem::product.with(Product::bundle.with(Bundle::component)))
        .await?;
    invalidate_caches().await?;

    Ok(saved)
}

pub async fn remove_item(item: &DropItem) -> laravel::Result<()> {
    let mut item = item.clone();
    item.load_missing(DropItem::product).await?;

    if let Some(reason) = item.why_it_cant_be_removed().await? {
        return Err(DomainError::CannotChangeDrop(format!("{} can’t be removed. {reason}", item.product.name)).into());
    }

    DropItem::query().filter(DropItem::id.eq(item.id)).delete().await?;
    invalidate_caches().await?;

    Ok(())
}

pub async fn announce(drop: &Drop, created_by: Option<i64>) -> laravel::Result<SmsBroadcast> {
    let body = DropAnnouncement::body_for(drop);

    SaveBroadcast::run(
        None,
        SaveBroadcastInput {
            body: Some(body),
            drop_id: Some(Some(drop.id)),
            ..Default::default()
        },
        created_by,
    )
    .await
}

fn validate_delivery_days(days: &[String]) -> laravel::Result<Vec<String>> {
    let mut unique = BTreeSet::new();

    for day in days {
        let parsed = day
            .parse::<Date>()
            .map_err(|_| DomainError::CannotChangeDrop(format!("\"{day}\" is not a date. Use YYYY-MM-DD.")))?;
        let canonical = parsed.format("%Y-%m-%d");
        if canonical != *day {
            return Err(DomainError::CannotChangeDrop(format!("\"{day}\" is not a date. Use YYYY-MM-DD.")).into());
        }
        unique.insert(canonical);
    }

    Ok(unique.into_iter().collect())
}

async fn invalidate_caches() -> laravel::Result<()> {
    DropSnapshot::forget().await?;
    clear_marketing_cache().await?;
    Ok(())
}
