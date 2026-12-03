use laravel::db::{self, Condition, Json};
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model, update};
use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan, civil::Date};
use rand::Rng;
use rand::distr::Alphanumeric;
use serde::{Deserialize, Serialize};

use crate::config::shop;
use crate::models::{DropItem, Order};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DropStatus {
    Draft,
    Announced,
    Scheduled,
    Live,
    SoldOut,
    Closed,
}

impl DropStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Announced => "Announced",
            Self::Scheduled => "Scheduled",
            Self::Live => "Live",
            Self::SoldOut => "Sold out",
            Self::Closed => "Closed",
        }
    }

    pub fn color(self) -> &'static str {
        match self {
            Self::Draft => "gray",
            Self::Announced => "primary",
            Self::Scheduled => "info",
            Self::Live => "success",
            Self::SoldOut => "warning",
            Self::Closed => "danger",
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, Self::Live | Self::SoldOut)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, db::Json)]
pub struct PreflightReport {
    pub passed: bool,
    pub problems: Vec<String>,
    pub checked_at: String,
}

#[model]
pub struct Drop {
    pub id: i64,
    pub name: String,
    pub opens_at: Timestamp,
    pub closes_at: Option<Timestamp>,
    pub closed_at: Option<Timestamp>,
    pub published_at: Option<Timestamp>,
    pub announced_at: Option<Timestamp>,
    pub early_access_token: Option<String>,
    #[default]
    pub delivery_days: Json<Vec<String>>,
    pub preflight_ran_at: Option<Timestamp>,
    pub preflight_report: Option<PreflightReport>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub items: HasMany<DropItem>,
    #[has_many]
    pub orders: HasMany<Order>,
}

impl Drop {
    pub fn is_published() -> Condition {
        Self::published_at.is_not_null()
    }

    pub async fn current() -> laravel::Result<Option<Self>> {
        let now = laravel::now().timestamp();

        Self::query()
            .filter(Self::is_published())
            .filter(Self::opens_at.le(now))
            .filter(Self::closed_at.is_null())
            .filter(Self::closes_at.is_null() | Self::closes_at.gt(now))
            .order_by(Self::opens_at.desc())
            .first()
            .await
    }

    pub async fn featured() -> laravel::Result<Option<Self>> {
        if let Some(current) = Self::current().await? {
            return Ok(Some(current));
        }

        let now = laravel::now().timestamp();

        if let Some(next) = Self::query()
            .filter(Self::is_published() & Self::opens_at.gt(now))
            .order_by(Self::opens_at)
            .first()
            .await?
        {
            return Ok(Some(next));
        }

        Self::query()
            .filter(Self::is_published() & Self::opens_at.le(now))
            .order_by(Self::opens_at.desc())
            .first()
            .await
    }

    pub async fn announced() -> laravel::Result<Option<Self>> {
        let now = laravel::now().timestamp();

        Self::query()
            .filter(Self::published_at.is_null() & Self::announced_at.is_not_null() & Self::opens_at.gt(now))
            .order_by(Self::opens_at)
            .first()
            .await
    }

    pub async fn conflicting_with(
        opens_at: Timestamp,
        closes_at: Option<Timestamp>,
        ignoring: Option<i64>,
    ) -> laravel::Result<Option<Self>> {
        let overlap = Self::opens_at.eq(opens_at)
            | (Self::closes_at.is_not_null() & Self::opens_at.lt(opens_at) & Self::closes_at.gt(opens_at));

        let condition = match closes_at {
            Some(close) => overlap | (Self::opens_at.gt(opens_at) & Self::opens_at.lt(close)),
            None => overlap,
        };

        let mut query = Self::query().filter(Self::is_published()).filter(condition);

        if let Some(id) = ignoring {
            query = query.filter(Self::id.ne(id));
        }

        query.first().await
    }

    pub fn delivery_weekdays(&self) -> Option<String> {
        let mut weekdays = Vec::new();

        for day in &self.delivery_days.0 {
            if let Ok(date) = day.parse::<Date>() {
                let name = date.format("%A");
                if !weekdays.contains(&name) {
                    weekdays.push(name);
                }
            }
        }

        match weekdays.len() {
            0 => None,
            1 => Some(weekdays.remove(0)),
            _ => {
                let last = weekdays.pop().unwrap();
                Some(format!("{} or {last}", weekdays.join(", ")))
            }
        }
    }

    pub fn pickup_times(&self) -> String {
        match self.delivery_weekdays() {
            Some(weekdays) => format!("{weekdays}, {}", shop::PICKUP_HOURS),
            None => shop::PICKUP_HOURS.to_owned(),
        }
    }

    pub fn delivery_day_choices(&self) -> Vec<(String, String)> {
        self.delivery_days
            .0
            .iter()
            .filter_map(|day| {
                let date = day.parse::<Date>().ok()?;
                Some((day.clone(), date.format("%A %-d %B")))
            })
            .collect()
    }

    pub fn announced_label(&self) -> String {
        self.opens_at
            .in_tz(shop::TIMEZONE)
            .map(|z| z.format("%A %-d %B"))
            .unwrap_or_else(|_| self.opens_at.format("%A %-d %B"))
    }

    pub async fn effective_closes_at(&self) -> laravel::Result<Option<Timestamp>> {
        let next_opens_at: Option<Timestamp> = Self::query()
            .filter(Self::is_published() & Self::id.ne(self.id) & Self::opens_at.gt(self.opens_at))
            .min(Self::opens_at)
            .await?;

        let min = [self.closed_at, self.closes_at, next_opens_at]
            .into_iter()
            .flatten()
            .min();

        Ok(min)
    }

    pub async fn status(&self) -> laravel::Result<DropStatus> {
        let now = laravel::now().timestamp();

        if self.published_at.is_none() {
            return Ok(if self.announced_at.is_some() && now < self.opens_at {
                DropStatus::Announced
            } else {
                DropStatus::Draft
            });
        }

        if now < self.opens_at {
            return Ok(DropStatus::Scheduled);
        }

        if let Some(closes_at) = self.effective_closes_at().await?
            && now >= closes_at
        {
            return Ok(DropStatus::Closed);
        }

        let in_stock = self
            .items
            .iter()
            .any(|item| item.has_own_stock() && item.available.unwrap_or(0) > 0);

        Ok(if in_stock {
            DropStatus::Live
        } else {
            DropStatus::SoldOut
        })
    }

    pub async fn has_ended(&self) -> laravel::Result<bool> {
        let now = laravel::now().timestamp();

        for ends_at in [self.closed_at, self.closes_at].into_iter().flatten() {
            if now >= ends_at {
                return Ok(true);
            }
        }

        Ok(self.status().await? == DropStatus::Closed)
    }

    pub async fn accepts_early_orders(&self) -> laravel::Result<bool> {
        Ok(self.early_access_token.is_some() && !self.has_ended().await?)
    }

    pub async fn start_early_access(&mut self) -> laravel::Result<String> {
        let token: String = rand::rng()
            .sample_iter(&Alphanumeric)
            .take(40)
            .map(char::from)
            .collect();

        update!(self {
            early_access_token: Some(token.clone())
        })
        .await?;

        Ok(token)
    }

    pub async fn stop_early_access(&mut self) -> laravel::Result<()> {
        update!(self {
            early_access_token: None::<String>
        })
        .await?;

        Ok(())
    }

    pub async fn close_now(&mut self) -> laravel::Result<()> {
        update!(self {
            closed_at: laravel::now()
        })
        .await?;

        Ok(())
    }

    pub async fn why_it_cant_be_deleted(&self) -> laravel::Result<Option<&'static str>> {
        let status = self.status().await?;

        if !matches!(
            status,
            DropStatus::Draft | DropStatus::Announced | DropStatus::Scheduled
        ) {
            return Ok(Some(
                "Only a drop that has not opened yet can be deleted. Close it instead.",
            ));
        }

        let has_committed = self.items.iter().any(|item| item.committed() > 0);

        if has_committed || self.orders().exists().await? {
            return Ok(Some("Customers have orders on this drop, so it has to stay."));
        }

        Ok(None)
    }

    pub async fn duplicate_as_draft(&self) -> laravel::Result<Self> {
        let shifted_days: Vec<String> = self
            .delivery_days
            .0
            .iter()
            .filter_map(|day| day.parse::<Date>().ok().map(|d| d.plus(7.days()).format("%Y-%m-%d")))
            .collect();

        let opens_at = self.opens_at.plus(7.days());
        let closes_at = self.closes_at.map(|t| t.plus(7.days()));
        let copy_name = format!("{} (copy)", self.name);
        let original_id = self.id;

        db::transaction(async |_| {
            let mut copy = create!(Drop {
                name: &copy_name,
                opens_at,
                closes_at,
                delivery_days: Json(shifted_days.clone()),
            })
            .await?;

            let original_items = DropItem::query()
                .filter(DropItem::drop_id.eq(original_id))
                .order_by(DropItem::id)
                .get()
                .await?;

            for item in original_items {
                create!(DropItem {
                    drop: &copy,
                    product_id: item.product_id,
                    price: item.price,
                    stripe_price_id: &item.stripe_price_id,
                    quantity: item.quantity,
                    available: item.quantity,
                    max_per_order: item.max_per_order,
                })
                .await?;
            }

            copy.load(Drop::items).await?;

            Ok(copy)
        })
        .await
    }
}

#[factory(Drop)]
pub struct DropFactory;

impl DropFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Drop> {
        create!(Drop {
            name: format!("Drop {}", fake.words(2)),
            opens_at: laravel::now().plus(7.days()),
            delivery_days: Json(vec!["2026-12-12".to_owned()]),
        })
    }

    pub fn published(self) -> Self {
        self.state(|drop, _| drop.published_at(laravel::now()))
    }

    pub fn live(self) -> Self {
        self.state(|drop, _| {
            drop.opens_at(laravel::now().minus(1.hour()))
                .published_at(laravel::now().minus(2.hours()))
        })
    }

    pub fn scheduled(self) -> Self {
        self.state(|drop, _| {
            drop.opens_at(laravel::now().plus(2.days()))
                .published_at(laravel::now())
        })
    }

    pub fn closed(self) -> Self {
        self.state(|drop, _| {
            drop.opens_at(laravel::now().minus(2.days()))
                .published_at(laravel::now().minus(3.days()))
                .closed_at(laravel::now().minus(1.hour()))
        })
    }

    pub fn announced(self) -> Self {
        self.state(|drop, _| {
            drop.opens_at(laravel::now().plus(5.days()))
                .announced_at(laravel::now())
        })
    }

    pub fn with_early_access(self) -> Self {
        let token: String = rand::rng()
            .sample_iter(&Alphanumeric)
            .take(40)
            .map(char::from)
            .collect();

        self.state(move |drop, _| drop.early_access_token(Some(token.clone())))
    }
}
