use laravel::config::Section;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::task;
use serde::Serialize;

use crate::config::services::MetaConfig;
use crate::models::{Drop, DropItem, OrderItem, Subscriber};
use crate::sms::conversation_list::ConversationList;
use crate::stock::sales::DropSales;
use crate::support::meta::MetaAdResults;
use crate::support::money;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropItemStatRow {
    pub id: i64,
    pub product_name: String,
    pub sold: i32,
    pub given_away: i32,
    pub at_checkout: i32,
    pub left: Option<i32>,
    pub revenue_cents: i32,
    pub revenue_formatted: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentDropStatsProp {
    pub drop_id: Option<i64>,
    pub drop_name: Option<String>,
    pub items: Vec<DropItemStatRow>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextsOverviewProp {
    pub subscribed: u64,
    pub attention_count: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaAdsOverviewProp {
    pub visible: bool,
    pub sign_ups: u64,
    pub sign_ups_last_30_days: u64,
    pub drop_name: Option<String>,
    pub sign_ups_before_drop: u64,
    pub of_whom_bought: u64,
    pub orders: usize,
    pub revenue_cents: i64,
    pub revenue_formatted: String,
}

#[laravel::auth::page(home)]
pub async fn show(meta: Section<MetaConfig>) -> laravel::Result<Page> {
    let (featured, subscribed, attention_count, sign_ups) = task::try_join!(
        Drop::featured(),
        Subscriber::query().filter(Subscriber::subscribed()).count(),
        ConversationList::attention_count(),
        MetaAdResults::sign_ups(),
    )?;

    let texts_overview = TextsOverviewProp {
        subscribed,
        attention_count,
    };

    let meta_visible = meta.pixel_enabled() || sign_ups.sign_ups > 0;

    let (drop_stats, drop_meta) = match featured.as_ref() {
        Some(drop) => task::try_join!(load_drop_stats(drop.clone()), async {
            if meta_visible {
                MetaAdResults::for_drop(drop).await.map(Some)
            } else {
                Ok(None)
            }
        })?,
        None => (
            CurrentDropStatsProp {
                drop_id: None,
                drop_name: None,
                items: Vec::new(),
            },
            None,
        ),
    };

    let meta_ads = if meta_visible {
        if let (Some(drop), Some(drop_summary)) = (featured.as_ref(), drop_meta) {
            MetaAdsOverviewProp {
                visible: true,
                sign_ups: sign_ups.sign_ups,
                sign_ups_last_30_days: sign_ups.sign_ups_last_30_days,
                drop_name: Some(drop.name.clone()),
                sign_ups_before_drop: drop_summary.sign_ups_before_drop,
                of_whom_bought: drop_summary.of_whom_bought,
                orders: drop_summary.orders,
                revenue_cents: drop_summary.revenue,
                revenue_formatted: money::format(
                    drop_summary.revenue.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
                ),
            }
        } else {
            MetaAdsOverviewProp {
                visible: true,
                sign_ups: sign_ups.sign_ups,
                sign_ups_last_30_days: sign_ups.sign_ups_last_30_days,
                drop_name: None,
                sign_ups_before_drop: 0,
                of_whom_bought: 0,
                orders: 0,
                revenue_cents: 0,
                revenue_formatted: money::format(0),
            }
        }
    } else {
        MetaAdsOverviewProp {
            visible: false,
            sign_ups: 0,
            sign_ups_last_30_days: 0,
            drop_name: None,
            sign_ups_before_drop: 0,
            of_whom_bought: 0,
            orders: 0,
            revenue_cents: 0,
            revenue_formatted: money::format(0),
        }
    };

    Ok(inertia::render(
        "admin/Dashboard",
        props! {
            currentDropStats => drop_stats,
            textsOverview => texts_overview,
            metaAdsOverview => meta_ads,
        },
    ))
}

async fn load_drop_stats(mut drop: Drop) -> laravel::Result<CurrentDropStatsProp> {
    drop.load_missing(Drop::items.with((DropItem::product, DropItem::order_items.with(OrderItem::order))))
        .await?;

    let mut items = drop.items.to_vec();
    items.sort_by_key(|item| item.id);

    let mut rows = Vec::with_capacity(items.len());
    for item in &items {
        let sales = DropSales::for_item(item).await?;
        rows.push(DropItemStatRow {
            id: item.id,
            product_name: item.product.name.clone(),
            sold: sales.sold,
            given_away: sales.given_away,
            at_checkout: sales.at_checkout,
            left: sales.left,
            revenue_cents: sales.revenue,
            revenue_formatted: money::format(sales.revenue),
        });
    }

    Ok(CurrentDropStatsProp {
        drop_id: Some(drop.id),
        drop_name: Some(drop.name),
        items: rows,
    })
}
