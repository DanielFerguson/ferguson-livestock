use std::collections::{BTreeMap, HashMap};

use laravel::db;
use laravel::model::create;
use laravel::prelude::*;
use laravel::str;
use laravel::time::{Timestamp, civil::Date};

use crate::models::{
    DeliveryMethod, Drop, DropItem, MetaVisitorData, Order, OrderItem, OrderStatus, PaymentMethod, Product,
    ProductType, ShippingAddress,
};
use crate::stock::snapshot::DropSnapshot;
use crate::support::errors::DomainError;

#[derive(Clone, Debug)]
pub struct StockLine {
    pub item: DropItem,
    pub quantity: i32,
    pub stock: Option<DropItem>,
    pub units_each: i32,
}

#[derive(Clone, Debug, Default)]
pub struct ReserveContext {
    pub session_fingerprint: String,
    pub early_access: bool,
    pub meta_visitor: Option<MetaVisitorData>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SetAsideOrder {
    pub status: OrderStatus,
    pub payment_method: PaymentMethod,
    pub delivery_method: DeliveryMethod,
    pub delivery_day: Option<Date>,
    pub customer_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub shipping_address: Option<ShippingAddress>,
    pub paid_at: Option<Timestamp>,
    pub session_fingerprint: Option<String>,
    pub expires_at: Option<Timestamp>,
    pub via_early_access: bool,
    pub meta_visitor: Option<MetaVisitorData>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
}

impl Default for SetAsideOrder {
    fn default() -> Self {
        Self {
            status: OrderStatus::CashOwed,
            payment_method: PaymentMethod::Cash,
            delivery_method: DeliveryMethod::Pickup,
            delivery_day: None,
            customer_name: None,
            email: None,
            phone: None,
            shipping_address: None,
            paid_at: None,
            session_fingerprint: None,
            expires_at: None,
            via_early_access: false,
            meta_visitor: None,
            utm_source: None,
            utm_medium: None,
            utm_campaign: None,
        }
    }
}

pub struct StockLedger;

impl StockLedger {
    pub async fn reserve(
        drop: &Drop,
        quantities: &BTreeMap<i64, i32>,
        delivery_method: DeliveryMethod,
        delivery_day: Option<Date>,
        expires_at: Timestamp,
        context: ReserveContext,
    ) -> laravel::Result<Order> {
        let early_access = context.early_access;
        let attrs = SetAsideOrder {
            status: OrderStatus::Pending,
            payment_method: PaymentMethod::Stripe,
            delivery_method,
            delivery_day,
            customer_name: None,
            email: None,
            phone: None,
            shipping_address: None,
            paid_at: None,
            session_fingerprint: Some(context.session_fingerprint),
            expires_at: Some(expires_at),
            via_early_access: early_access,
            meta_visitor: context.meta_visitor,
            utm_source: context.utm_source,
            utm_medium: context.utm_medium,
            utm_campaign: context.utm_campaign,
        };

        Self::hold(drop.id, quantities, attrs, Some(early_access)).await
    }

    pub async fn set_aside(
        drop: &Drop,
        quantities: &BTreeMap<i64, i32>,
        attrs: SetAsideOrder,
    ) -> laravel::Result<Order> {
        Self::hold(drop.id, quantities, attrs, None).await
    }

    async fn hold(
        drop_id: i64,
        quantities: &BTreeMap<i64, i32>,
        attrs: SetAsideOrder,
        check_open_for_early_access: Option<bool>,
    ) -> laravel::Result<Order> {
        let order = waiting_for_locks(|| {
            let quantities = quantities.clone();
            let attrs = attrs.clone();

            async move {
                db::transaction_with_attempts(3, async move |_| {
                    db::query!("SET LOCAL lock_timeout = '5s'").statement().await?;

                    let drop = Drop::query()
                        .filter(Drop::id.eq(drop_id))
                        .with(Drop::items.with(DropItem::product.with(Product::bundle)))
                        .first_or_fail()
                        .await?;

                    if let Some(early_access) = check_open_for_early_access {
                        let status = drop.status().await?;
                        if !status.is_open() && (!early_access || !drop.accepts_early_orders().await?) {
                            return Err(DomainError::DropNotOpen.into());
                        }
                    }

                    let lines = build_lines(&drop, &quantities)?;
                    take_stock(&lines).await?;

                    let total: i32 = lines.iter().map(|line| line.item.price * line.quantity).sum();

                    let mut order = create!(Order {
                        public_id: str::ulid(),
                        drop: &drop,
                        status: attrs.status,
                        payment_method: attrs.payment_method,
                        delivery_method: attrs.delivery_method,
                        delivery_day: attrs.delivery_day,
                        customer_name: attrs.customer_name.clone(),
                        email: attrs.email.clone(),
                        phone: attrs.phone.clone(),
                        shipping_address: attrs.shipping_address.clone(),
                        total,
                        session_fingerprint: attrs.session_fingerprint.clone(),
                        via_early_access: attrs.via_early_access,
                        meta_visitor: attrs.meta_visitor.clone(),
                        utm_source: attrs.utm_source.clone(),
                        utm_medium: attrs.utm_medium.clone(),
                        utm_campaign: attrs.utm_campaign.clone(),
                        expires_at: attrs.expires_at,
                        paid_at: attrs.paid_at,
                    })
                    .await?;

                    add_lines(&order, &lines, false).await?;
                    order.load(Order::items).await?;

                    Ok(order)
                })
                .await
            }
        })
        .await?;

        DropSnapshot::forget().await?;

        Ok(order)
    }

    pub async fn add_free<F>(order: &Order, quantities: &BTreeMap<i64, i32>, may_add: F) -> laravel::Result<()>
    where
        F: Fn(&Order) -> laravel::Result<()> + Clone + Send + Sync,
    {
        let order_id = order.id;

        waiting_for_locks(|| {
            let quantities = quantities.clone();
            let may_add = may_add.clone();

            async move {
                db::transaction_with_attempts(3, async move |_| {
                    db::query!("SET LOCAL lock_timeout = '5s'").statement().await?;

                    let order = Order::query()
                        .filter(Order::id.eq(order_id))
                        .lock_for_update()
                        .first_or_fail()
                        .await?;

                    may_add(&order)?;

                    if order.released_at.is_some() {
                        return Err(DomainError::CannotChangeOrder(format!(
                            "Order {}’s stock has been released.",
                            order.id
                        ))
                        .into());
                    }

                    let drop = Drop::query()
                        .filter(Drop::id.eq(order.drop_id))
                        .with(Drop::items.with(DropItem::product.with(Product::bundle)))
                        .first_or_fail()
                        .await?;

                    let lines = build_lines(&drop, &quantities)?;
                    take_stock(&lines).await?;
                    add_lines(&order, &lines, true).await?;

                    Ok(())
                })
                .await
            }
        })
        .await?;

        DropSnapshot::forget().await?;

        Ok(())
    }

    pub async fn take_back_free(line: &OrderItem) -> laravel::Result<bool> {
        let line_id = line.id;
        let order_id = line.order_id;

        let taken_back = waiting_for_locks(|| async move {
            db::transaction_with_attempts(3, async move |_| {
                db::query!("SET LOCAL lock_timeout = '5s'").statement().await?;

                let Some(order) = Order::query()
                    .filter(Order::id.eq(order_id))
                    .lock_for_update()
                    .first()
                    .await?
                else {
                    return Ok(false);
                };

                let Some(free) = OrderItem::query()
                    .filter(OrderItem::id.eq(line_id) & OrderItem::free.eq(true))
                    .first()
                    .await?
                else {
                    return Ok(false);
                };

                if order.released_at.is_some() {
                    return Ok(false);
                }

                if let Some(stock_drop_item_id) = free.stock_drop_item_id {
                    let units = free.quantity * free.stock_units;
                    let now = laravel::now().timestamp();
                    db::query!(
                        "UPDATE drop_items SET available = available + {units}, updated_at = {now} WHERE id = {stock_drop_item_id}"
                    )
                    .update()
                    .await?;
                }

                OrderItem::query().filter(OrderItem::id.eq(free.id)).delete().await?;

                Ok(true)
            })
            .await
        })
        .await?;

        if taken_back {
            DropSnapshot::forget().await?;
        }

        Ok(taken_back)
    }

    pub async fn reclaim(order: &Order) -> laravel::Result<bool> {
        let order_id = order.id;

        let reclaimed = db::transaction(async move |_| {
            let Some(locked_order) = Order::query()
                .filter(Order::id.eq(order_id))
                .lock_for_update()
                .first()
                .await?
            else {
                return Ok(false);
            };

            if locked_order.released_at.is_none() {
                return Ok(true);
            }

            let order_items = OrderItem::query()
                .filter(OrderItem::order_id.eq(order_id) & OrderItem::stock_drop_item_id.is_not_null())
                .get()
                .await?;

            let mut needed: BTreeMap<i64, i32> = BTreeMap::new();
            for item in order_items {
                if let Some(stock_id) = item.stock_drop_item_id {
                    *needed.entry(stock_id).or_insert(0) += item.quantity * item.stock_units;
                }
            }

            if !needed.is_empty() {
                let ids: Vec<i64> = needed.keys().copied().collect();
                let locked_items = DropItem::query()
                    .filter(DropItem::id.is_in(ids))
                    .order_by(DropItem::id)
                    .lock_for_update()
                    .get()
                    .await?;

                let available: HashMap<i64, i32> = locked_items
                    .into_iter()
                    .map(|item| (item.id, item.available.unwrap_or(0)))
                    .collect();

                for (&drop_item_id, &units) in &needed {
                    if units > *available.get(&drop_item_id).unwrap_or(&0) {
                        return Ok(false);
                    }
                }

                for (drop_item_id, units) in needed {
                    let now = laravel::now().timestamp();
                    db::query!(
                        "UPDATE drop_items SET available = available - {units}, updated_at = {now} WHERE id = {drop_item_id}"
                    )
                    .update()
                    .await?;
                }
            }

            let now = laravel::now().timestamp();
            Order::query()
                .filter(Order::id.eq(order_id) & Order::released_at.is_not_null())
                .update()
                .released_at(None::<Timestamp>)
                .updated_at(now)
                .await?;

            Ok(true)
        })
        .await?;

        if reclaimed {
            db::after_commit(async move || DropSnapshot::forget().await).await?;
        }

        Ok(reclaimed)
    }

    pub async fn release(order: &mut Order) -> laravel::Result<bool> {
        let order_id = order.id;

        let released = db::transaction(async move |_| {
            let now = laravel::now().timestamp();
            let claimed = Order::query()
                .filter(Order::id.eq(order_id) & Order::released_at.is_null())
                .update()
                .released_at(Some(now))
                .updated_at(now)
                .await?;

            if claimed == 0 {
                return Ok(false);
            }

            let order_items = OrderItem::query()
                .filter(OrderItem::order_id.eq(order_id) & OrderItem::stock_drop_item_id.is_not_null())
                .get()
                .await?;

            let mut units_by_item: BTreeMap<i64, i32> = BTreeMap::new();
            for item in order_items {
                if let Some(stock_id) = item.stock_drop_item_id {
                    *units_by_item.entry(stock_id).or_insert(0) += item.quantity * item.stock_units;
                }
            }

            if !units_by_item.is_empty() {
                let ids: Vec<i64> = units_by_item.keys().copied().collect();
                let _locked = DropItem::query()
                    .filter(DropItem::id.is_in(ids))
                    .order_by(DropItem::id)
                    .lock_for_update()
                    .get()
                    .await?;

                for (drop_item_id, count) in units_by_item {
                    let now = laravel::now().timestamp();
                    db::query!(
                        "UPDATE drop_items SET available = available + {count}, updated_at = {now} WHERE id = {drop_item_id}"
                    )
                    .update()
                    .await?;
                }
            }

            Ok(true)
        })
        .await?;

        if released {
            db::after_commit(async move || DropSnapshot::forget().await).await?;
            order.refresh().await?;
        }

        Ok(released)
    }

    pub async fn fit(drop: &Drop, quantities: &BTreeMap<i64, i32>) -> laravel::Result<BTreeMap<i64, i32>> {
        let drop = Drop::query()
            .filter(Drop::id.eq(drop.id))
            .with(Drop::items.with(DropItem::product.with(Product::bundle)))
            .first_or_fail()
            .await?;

        let mut wanted: Vec<(&DropItem, i32, i32)> = Vec::new();

        for (&drop_item_id, &quantity) in quantities {
            if let Some(item) = drop.items.iter().find(|candidate| candidate.id == drop_item_id)
                && item.product.product_type != ProductType::Delivery
            {
                let units = item
                    .product
                    .bundle
                    .as_ref()
                    .map(|bundle| i32::from(bundle.units).max(1))
                    .unwrap_or(1);
                wanted.push((item, quantity, units));
            }
        }

        // Biggest bundles first, then ascending ID — matching apply() in order-form.js.
        wanted.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.id.cmp(&b.0.id)));

        let mut left: HashMap<i64, i32> = HashMap::new();
        let mut cut: BTreeMap<i64, i32> = BTreeMap::new();

        for (item, quantity, units) in wanted {
            let Some(stock) = stock_of(&drop, item) else {
                cut.insert(item.id, 0);
                continue;
            };

            let remaining = left.entry(stock.id).or_insert_with(|| stock.available.unwrap_or(0));
            let fits = quantity.min(*remaining / units);
            *remaining -= fits * units;

            if fits < quantity {
                cut.insert(item.id, fits);
            }
        }

        Ok(cut)
    }
}

fn stock_of<'a>(drop: &'a Drop, item: &'a DropItem) -> Option<&'a DropItem> {
    if item.has_own_stock() {
        return Some(item);
    }

    let bundle = item.product.bundle.as_ref()?;
    drop.items
        .iter()
        .find(|candidate| candidate.product_id == bundle.component_product_id)
}

fn build_lines(drop: &Drop, quantities: &BTreeMap<i64, i32>) -> laravel::Result<Vec<StockLine>> {
    let mut lines = Vec::new();

    for (&drop_item_id, &quantity) in quantities {
        let Some(item) = drop.items.iter().find(|candidate| candidate.id == drop_item_id) else {
            return Err(DomainError::InvalidCheckout(format!("Drop item {drop_item_id} isn’t in this drop.")).into());
        };

        let stock = stock_of(drop, item);

        if stock.is_none() && item.product.product_type != ProductType::Delivery {
            let mut available = BTreeMap::new();
            available.insert(item.id, 0);
            return Err(DomainError::InsufficientStock { available }.into());
        }

        let units_each = if stock.is_some() {
            if item.has_own_stock() {
                1
            } else {
                item.product
                    .bundle
                    .as_ref()
                    .map(|bundle| i32::from(bundle.units).max(1))
                    .unwrap_or(1)
            }
        } else {
            0
        };

        lines.push(StockLine {
            item: item.clone(),
            quantity,
            stock: stock.cloned(),
            units_each,
        });
    }

    Ok(lines)
}

async fn take_stock(lines: &[StockLine]) -> laravel::Result<()> {
    let mut needed: BTreeMap<i64, i32> = BTreeMap::new();

    for line in lines {
        if let Some(stock) = &line.stock {
            *needed.entry(stock.id).or_insert(0) += line.quantity * line.units_each;
        }
    }

    let available: HashMap<i64, i32> = if needed.is_empty() {
        HashMap::new()
    } else {
        let ids: Vec<i64> = needed.keys().copied().collect();
        DropItem::query()
            .filter(DropItem::id.is_in(ids))
            .order_by(DropItem::id)
            .lock_for_update()
            .get()
            .await?
            .into_iter()
            .map(|item| (item.id, item.available.unwrap_or(0)))
            .collect()
    };

    let mut short: BTreeMap<i64, i32> = BTreeMap::new();

    for line in lines {
        if let Some(stock) = &line.stock {
            let avail = *available.get(&stock.id).unwrap_or(&0);
            if needed[&stock.id] > avail {
                short.insert(line.item.id, avail / line.units_each.max(1));
            }
        }
    }

    if !short.is_empty() {
        return Err(DomainError::InsufficientStock { available: short }.into());
    }

    for (drop_item_id, units) in needed {
        let now = laravel::now().timestamp();
        let taken = db::query!(
            "UPDATE drop_items SET available = available - {units}, updated_at = {now} WHERE id = {drop_item_id} AND available >= {units}"
        )
        .update()
        .await?;

        if taken == 0 {
            return Err(DomainError::InsufficientStock {
                available: BTreeMap::new(),
            }
            .into());
        }
    }

    Ok(())
}

async fn add_lines(order: &Order, lines: &[StockLine], free: bool) -> laravel::Result<()> {
    for line in lines {
        let unit_price = if free { 0 } else { line.item.price };
        let stock_drop_item_id = line.stock.as_ref().map(|stock| stock.id);

        create!(OrderItem {
            order,
            drop_item: &line.item,
            product_id: line.item.product_id,
            quantity: line.quantity,
            unit_price,
            free,
            stock_drop_item_id,
            stock_units: line.units_each,
        })
        .await?;
    }

    Ok(())
}

async fn waiting_for_locks<F, Fut, T>(work: F) -> laravel::Result<T>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = laravel::Result<T>>,
{
    match work().await {
        Ok(value) => Ok(value),
        Err(error) => {
            if is_lock_or_serialization_failure(&error) {
                Err(DomainError::CheckoutBusy.into())
            } else {
                Err(error)
            }
        }
    }
}

fn is_lock_or_serialization_failure(error: &laravel::Error) -> bool {
    if let Some(sqlx_error) = error.downcast_ref::<laravel::db::sqlx::Error>()
        && let Some(database_error) = sqlx_error.as_database_error()
        && let Some(code) = database_error.code()
        && matches!(code.as_ref(), "55P03" | "40P01" | "40001")
    {
        return true;
    }

    false
}
