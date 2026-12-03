use std::collections::BTreeMap;

use laravel::cache::{self, LockTimeout};
use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::models::{Drop, DropItem, DropStatus, Order, OrderStatus, Product, ProductType};

const CACHE_KEY: &str = "drop-snapshot";
const MARKETING_CACHE_VERSION_KEY: &str = "marketing_response_cache:version";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotDrop {
    pub id: i64,
    pub name: String,
    pub state: DropStatus,
    pub opens_at: String,
    pub closes_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotAnnounced {
    pub opens_at: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotItem {
    pub available: i32,
    pub max: i16,
    pub pool: String,
    pub units: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropStock {
    pub items: BTreeMap<String, SnapshotItem>,
    pub held: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropSnapshotPayload {
    pub drop: Option<SnapshotDrop>,
    pub announced: Option<SnapshotAnnounced>,
    pub server_time: String,
    pub items: BTreeMap<String, SnapshotItem>,
    pub held: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CachedSnapshot {
    drop: Option<SnapshotDrop>,
    announced: Option<SnapshotAnnounced>,
    items: BTreeMap<String, SnapshotItem>,
    held: u64,
}

pub struct DropSnapshot;

impl DropSnapshot {
    pub async fn current() -> laravel::Result<DropSnapshotPayload> {
        let snapshot = Self::cached().await?;
        let now = laravel::now().timestamp();

        Ok(DropSnapshotPayload {
            drop: snapshot.drop,
            announced: snapshot.announced,
            server_time: format_iso8601_zulu_ms(now),
            items: snapshot.items,
            held: snapshot.held,
        })
    }

    pub async fn forget() -> laravel::Result<()> {
        cache::forget(CACHE_KEY).await?;
        Ok(())
    }

    pub async fn stock_of(drop: &Drop) -> laravel::Result<DropStock> {
        let mut drop = drop.clone();
        drop.load_missing(Drop::items.with(DropItem::product.with(Product::bundle)))
            .await?;

        let mut items = BTreeMap::new();

        for item in &drop.items {
            if let Some(available) = Self::available(&drop, item) {
                let (pool, units) = Self::pool(&drop, item);
                items.insert(
                    item.product.slug.clone(),
                    SnapshotItem {
                        available,
                        max: item.max_per_order,
                        pool,
                        units,
                    },
                );
            }
        }

        let held = drop
            .orders()
            .filter(Order::status.eq(OrderStatus::Pending))
            .count()
            .await?;

        Ok(DropStock { items, held })
    }

    async fn cached() -> laravel::Result<CachedSnapshot> {
        if let Some(snapshot) = Self::stored().await? {
            return Ok(snapshot);
        }

        let built = cache::lock(&format!("{CACHE_KEY}:building"), 5.seconds())?
            .block(2.seconds())
            .get(async || {
                if let Some(existing) = Self::stored().await? {
                    return Ok(existing);
                }

                let fresh = Self::build().await?;
                cache::put(CACHE_KEY, &fresh, 1.second()).await?;
                Ok(fresh)
            })
            .await;

        match built {
            Ok(snapshot) => Ok(snapshot),
            Err(error) if error.is::<LockTimeout>() => Self::build().await,
            Err(error) => Err(error),
        }
    }

    async fn stored() -> laravel::Result<Option<CachedSnapshot>> {
        cache::get(CACHE_KEY).await
    }

    async fn build() -> laravel::Result<CachedSnapshot> {
        let Some(mut drop) = Drop::featured().await? else {
            return Ok(CachedSnapshot {
                drop: None,
                announced: Self::announced().await?,
                items: BTreeMap::new(),
                held: 0,
            });
        };

        drop.load_missing(Drop::items.with(DropItem::product.with(Product::bundle)))
            .await?;

        let stock = Self::stock_of(&drop).await?;
        let state = drop.status().await?;
        let closes_at = drop.effective_closes_at().await?.map(format_iso8601_zulu);

        Ok(CachedSnapshot {
            drop: Some(SnapshotDrop {
                id: drop.id,
                name: drop.name.clone(),
                state,
                opens_at: format_iso8601_zulu(drop.opens_at),
                closes_at,
            }),
            announced: Self::announced().await?,
            items: stock.items,
            held: stock.held,
        })
    }

    async fn announced() -> laravel::Result<Option<SnapshotAnnounced>> {
        let Some(drop) = Drop::announced().await? else {
            return Ok(None);
        };

        Ok(Some(SnapshotAnnounced {
            opens_at: format_iso8601_zulu(drop.opens_at),
            label: drop.announced_label(),
        }))
    }

    fn pool(drop: &Drop, item: &DropItem) -> (String, i32) {
        let bundle = item.product.bundle.as_ref();

        if item.has_own_stock() || bundle.is_none() {
            return (item.product.slug.clone(), 1);
        }

        let bundle = bundle.expect("checked is_some above");
        let component = drop
            .items
            .iter()
            .find(|candidate| candidate.product_id == bundle.component_product_id);
        let pool = component
            .map(|candidate| candidate.product.slug.clone())
            .unwrap_or_else(|| item.product.slug.clone());

        (pool, i32::from(bundle.units).max(1))
    }

    fn available(drop: &Drop, item: &DropItem) -> Option<i32> {
        if item.has_own_stock() {
            return item.available;
        }

        if item.product.product_type == ProductType::Delivery {
            return None;
        }

        let bundle = item.product.bundle.as_ref()?;
        let stock = drop
            .items
            .iter()
            .find(|candidate| candidate.product_id == bundle.component_product_id);

        Some(match stock {
            Some(component) => component.available.unwrap_or(0) / i32::from(bundle.units).max(1),
            None => 0,
        })
    }
}

pub async fn clear_marketing_cache() -> laravel::Result<()> {
    cache::increment_or_add(MARKETING_CACHE_VERSION_KEY, 1_i64, 30.days()).await?;
    Ok(())
}

pub fn format_iso8601_zulu(ts: Timestamp) -> String {
    ts.format("%Y-%m-%dT%H:%M:%SZ")
}

pub fn format_iso8601_zulu_ms(ts: Timestamp) -> String {
    let ms = ts.subsec_nanosecond().rem_euclid(1_000_000_000) / 1_000_000;
    format!("{}.{:03}Z", ts.format("%Y-%m-%dT%H:%M:%S"), ms)
}
