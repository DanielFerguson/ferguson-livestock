use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::config::services::MetaConfig;
use crate::models::{Drop, DropItem, Subscriber};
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

pub async fn show() -> laravel::Result<Page> {
    let featured = Drop::featured().await?;

    let drop_stats = if let Some(mut drop) = featured.clone() {
        drop.load_missing(Drop::items.with(DropItem::product)).await?;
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

        CurrentDropStatsProp {
            drop_id: Some(drop.id),
            drop_name: Some(drop.name),
            items: rows,
        }
    } else {
        CurrentDropStatsProp {
            drop_id: None,
            drop_name: None,
            items: Vec::new(),
        }
    };

    let subscribed = Subscriber::query().filter(Subscriber::subscribed()).count().await?;
    let attention_count = ConversationList::attention_count().await?;
    let texts_overview = TextsOverviewProp {
        subscribed,
        attention_count,
    };

    let sign_ups = MetaAdResults::sign_ups().await?;
    let meta_visible = laravel::config().section::<MetaConfig>().pixel_enabled() || sign_ups.sign_ups > 0;
    let meta_ads = if meta_visible {
        if let Some(ref drop) = featured {
            let drop_summary = MetaAdResults::for_drop(drop).await?;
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
