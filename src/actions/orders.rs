use std::collections::BTreeMap;

use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::rate_limit;
use laravel::time::{ToSpan, civil::Date};

use crate::actions::conversations::OrderConfirmationTexts;
use crate::checkout::order_payments::OrderPayments;
use crate::config::shop;
use crate::jobs::send_admin_push::SendAdminPushJob;
use crate::mail::delivery_night_changed::DeliveryNightChanged;
use crate::mail::in_house;
use crate::models::{
    DeliveryMethod, Drop, DropItem, Order, OrderItem, OrderStatus, PaymentMethod, ProductType, ShippingAddress, User,
};
use crate::stock::ledger::{SetAsideOrder, StockLedger};
use crate::support::australian_mobile;
use crate::support::errors::DomainError;

pub const EITHER_NIGHT: &str = "either";
const CHANGES_PER_HOUR: u32 = 5;
const SAME_ARRIVAL_SECONDS: i64 = 120;

#[derive(Clone, Debug, Default)]
pub struct CashAddressInput {
    pub line1: Option<String>,
    pub city: Option<String>,
    pub postal_code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RecordCashOrderInput {
    pub quantities: BTreeMap<i64, i32>,
    pub delivery_method: DeliveryMethod,
    pub delivery_day: Option<Date>,
    pub customer_name: String,
    pub phone: Option<String>,
    pub address: Option<CashAddressInput>,
    pub paid: bool,
}

pub async fn record_cash(drop: &Drop, input: RecordCashOrderInput) -> laravel::Result<Order> {
    let mut drop = drop.clone();
    drop.load_missing(Drop::items.with(DropItem::product)).await?;

    if drop.has_ended().await? {
        return Err(
            DomainError::CannotRecordOrder(format!("{} has closed, so it can’t take new orders.", drop.name)).into(),
        );
    }

    let mut quantities: BTreeMap<i64, i32> = input.quantities.into_iter().filter(|&(_, qty)| qty > 0).collect();

    if quantities.is_empty() {
        return Err(DomainError::CannotRecordOrder("Choose at least one item.".to_owned()).into());
    }

    for &drop_item_id in quantities.keys() {
        let Some(item) = drop.items.iter().find(|candidate| candidate.id == drop_item_id) else {
            return Err(DomainError::CannotRecordOrder(format!(
                "Something in this order isn’t sold in {}.",
                drop.name
            ))
            .into());
        };

        if item.product.product_type == ProductType::Delivery {
            return Err(DomainError::CannotRecordOrder(format!(
                "Something in this order isn’t sold in {}.",
                drop.name
            ))
            .into());
        }
    }

    let customer_name = input.customer_name.trim().to_owned();
    if customer_name.is_empty() {
        return Err(DomainError::CannotRecordOrder("Add the name of the person the order is for.".to_owned()).into());
    }

    let mobile = match input.phone.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        None => None,
        Some(raw) => Some(
            australian_mobile::to_e164(raw)
                .ok_or_else(|| DomainError::CannotRecordOrder(format!("{raw} isn’t an Australian mobile number.")))?,
        ),
    };

    let shipping_address = if input.delivery_method == DeliveryMethod::Delivery {
        let fee_id = cash_delivery_fee(&drop, input.delivery_day)?.id;
        quantities.insert(fee_id, 1);

        if mobile.is_none() {
            return Err(DomainError::CannotRecordOrder("Add a mobile number for the delivery.".to_owned()).into());
        }

        Some(validate_cash_address(input.address.as_ref())?)
    } else {
        None
    };

    let attrs = SetAsideOrder {
        status: if input.paid {
            OrderStatus::Paid
        } else {
            OrderStatus::CashOwed
        },
        payment_method: PaymentMethod::Cash,
        delivery_method: input.delivery_method,
        delivery_day: if input.delivery_method == DeliveryMethod::Delivery {
            input.delivery_day
        } else {
            None
        },
        customer_name: Some(customer_name),
        phone: mobile,
        shipping_address,
        paid_at: if input.paid {
            Some(laravel::now().timestamp())
        } else {
            None
        },
        ..Default::default()
    };

    match Box::pin(StockLedger::set_aside(&drop, &quantities, attrs)).await {
        Ok(mut order) => {
            order.refresh().await?;
            Ok(order)
        }
        Err(err) => match err.downcast_ref::<DomainError>() {
            Some(DomainError::InsufficientStock { available }) => {
                Err(DomainError::CannotRecordOrder(DomainError::describe_insufficient_stock(available, &drop)).into())
            }
            Some(DomainError::CheckoutBusy) => Err(DomainError::CannotRecordOrder(
                "Lots of orders are coming in right now. Try again in a moment.".to_owned(),
            )
            .into()),
            _ => Err(err),
        },
    }
}

pub fn can_take_free_items(order: &Order) -> bool {
    matches!(
        order.status,
        OrderStatus::Paid | OrderStatus::Fulfilled | OrderStatus::CashOwed
    ) && order.released_at.is_none()
}

pub async fn give_free_items(order: &mut Order, quantities: BTreeMap<i64, i32>) -> laravel::Result<Order> {
    let drop = Drop::query()
        .filter(Drop::id.eq(order.drop_id))
        .with(Drop::items.with(DropItem::product))
        .first_or_fail()
        .await?;

    let quantities: BTreeMap<i64, i32> = quantities.into_iter().filter(|&(_, qty)| qty > 0).collect();

    if quantities.is_empty() {
        return Err(DomainError::CannotChangeOrder("Choose at least one item to give.".to_owned()).into());
    }

    for &drop_item_id in quantities.keys() {
        let Some(item) = drop.items.iter().find(|candidate| candidate.id == drop_item_id) else {
            return Err(
                DomainError::CannotChangeOrder(format!("Something you chose isn’t sold in {}.", drop.name)).into(),
            );
        };

        if item.product.product_type == ProductType::Delivery {
            return Err(
                DomainError::CannotChangeOrder(format!("Something you chose isn’t sold in {}.", drop.name)).into(),
            );
        }
    }

    let result = StockLedger::add_free(order, &quantities, |locked| {
        if !can_take_free_items(locked) {
            return Err(DomainError::CannotChangeOrder(format!(
                "Order {} is ‘{}’. Only paid, fulfilled and cash owed orders can take free items.",
                locked.reference(),
                locked.status.label()
            ))
            .into());
        }
        Ok(())
    })
    .await;

    if let Err(err) = result {
        match err.downcast_ref::<DomainError>() {
            Some(DomainError::InsufficientStock { available }) => {
                let message = format!(
                    "{} If you’ve got more on hand, raise its stock on the drop first.",
                    DomainError::describe_insufficient_stock(available, &drop)
                );
                return Err(DomainError::CannotChangeOrder(message).into());
            }
            Some(DomainError::CheckoutBusy) => {
                return Err(DomainError::CannotChangeOrder(
                    "Lots of orders are coming in right now. Try again in a moment.".to_owned(),
                )
                .into());
            }
            _ => return Err(err),
        }
    }

    order.refresh().await?;
    order.load((Order::items.with(OrderItem::product), Order::drop)).await?;

    Ok(order.clone())
}

pub async fn take_back_free_item(line: &OrderItem) -> laravel::Result<()> {
    let mut line = line.clone();
    line.load_missing(OrderItem::product).await?;

    if !line.free {
        return Err(DomainError::CannotChangeOrder(format!(
            "{} wasn’t given free, so it stays on the order.",
            line.product.name
        ))
        .into());
    }

    let taken_back = match StockLedger::take_back_free(&line).await {
        Ok(value) => value,
        Err(err) if matches!(err.downcast_ref::<DomainError>(), Some(DomainError::CheckoutBusy)) => {
            return Err(DomainError::CannotChangeOrder(
                "Lots of orders are coming in right now. Try again in a moment.".to_owned(),
            )
            .into());
        }
        Err(err) => return Err(err),
    };

    if !taken_back {
        return Err(DomainError::CannotChangeOrder(format!(
            "That {} has already come off the order, or the order was cancelled.",
            line.product.name
        ))
        .into());
    }

    Ok(())
}

pub async fn hand_over(orders: Vec<Order>) -> laravel::Result<Vec<Order>> {
    let mut not_handed_over = Vec::new();

    for mut order in orders {
        if order.status == OrderStatus::CashOwed {
            OrderPayments::mark_cash_received(&mut order).await?;
        }

        if !OrderPayments::mark_fulfilled(&mut order).await? {
            not_handed_over.push(order);
        }
    }

    Ok(not_handed_over)
}

pub fn delivery_night_choices_for(order: &Order) -> Vec<String> {
    let nights = &order.drop.delivery_days.0;

    if order.delivery_method != DeliveryMethod::Delivery
        || !matches!(
            order.status,
            OrderStatus::Paid | OrderStatus::Processing | OrderStatus::CashOwed
        )
        || order.is_refunded_in_full()
        || nights.len() < 2
    {
        return Vec::new();
    }

    let current = night_of(order);
    let now = laravel::now().timestamp();

    let mut choices = Vec::new();
    for night in nights.iter().map(String::as_str).chain(std::iter::once(EITHER_NIGHT)) {
        if night != current
            && let Some(cutoff) = night_change_closes_at(nights, &current, night)
            && now < cutoff
        {
            choices.push(night.to_owned());
        }
    }

    choices
}

pub async fn change_delivery_night(mut order: Order, night: &str) -> laravel::Result<Order> {
    order.load_missing(Order::drop).await?;

    if order.delivery_method != DeliveryMethod::Delivery {
        return Err(DomainError::CannotChangeOrder(
            "This order is a farm pickup, so there’s no delivery night to change.".to_owned(),
        )
        .into());
    }

    if order.is_refunded_in_full() {
        return Err(DomainError::CannotChangeOrder(
            "This order has been refunded, so there’s no delivery night to change.".to_owned(),
        )
        .into());
    }

    if night == night_of(&order) {
        return Ok(order);
    }

    let valid_night = night == EITHER_NIGHT || order.drop.delivery_days.0.iter().any(|d| d == night);
    if !valid_night {
        return Err(DomainError::CannotChangeOrder(
            "That isn’t one of this drop’s delivery nights. Choose another.".to_owned(),
        )
        .into());
    }

    if !delivery_night_choices_for(&order).iter().any(|c| c == night) {
        return Err(DomainError::CannotChangeOrder(format!(
            "It’s too late to change your night here. Text us on {} and we’ll see what we can do.",
            shop::PHONE_DISPLAY
        ))
        .into());
    }

    let limit = rate_limit::Limit::per_hour(CHANGES_PER_HOUR);
    let key = format!("order-night:{}", order.id);
    if rate_limit::attempt(&key, limit).await?.is_err() {
        return Err(DomainError::CannotChangeOrder(format!(
            "You’ve changed your night a few times now. Text us on {} if it needs to change again.",
            shop::PHONE_DISPLAY
        ))
        .into());
    }

    let previous_night = order.delivery_night(Some(&order.drop)).unwrap_or_default();
    let next_day: Option<Date> = if night == EITHER_NIGHT {
        None
    } else {
        Some(night.parse::<Date>().map_err(|_| {
            DomainError::CannotChangeOrder("That isn’t one of this drop’s delivery nights. Choose another.".to_owned())
        })?)
    };

    let order_id = order.id;
    db::transaction(async move |_| {
        let mut locked = Order::query()
            .filter(Order::id.eq(order_id))
            .with(Order::drop)
            .first_or_fail()
            .await?;

        update!(locked { delivery_day: next_day }).await?;

        Box::pin(OrderConfirmationTexts::rewrite_waiting(&locked)).await?;

        let new_night = locked.delivery_night(Some(&locked.drop)).unwrap_or_default();
        let shop_email = laravel::config()
            .section::<crate::config::shop::ShopConfig>()
            .email()
            .to_owned();
        let mail = DeliveryNightChanged::new(locked.clone(), previous_night.clone(), new_night);
        in_house::to(shop_email).queue(mail).await?;

        Ok(())
    })
    .await?;

    order.refresh().await?;
    order.load_missing(Order::drop).await?;

    Ok(order)
}

pub async fn can_announce_arrival(order: &Order) -> laravel::Result<bool> {
    let mut order = order.clone();
    order.load_missing(Order::drop).await?;

    if order.delivery_method != DeliveryMethod::Pickup
        || !matches!(
            order.status,
            OrderStatus::Paid | OrderStatus::Processing | OrderStatus::CashOwed
        )
        || order.is_refunded_in_full()
    {
        return Ok(false);
    }

    let today_melbourne = laravel::now()
        .in_tz(shop::TIMEZONE)
        .map(|z| z.date().format("%Y-%m-%d"))
        .unwrap_or_else(|_| laravel::now().date().format("%Y-%m-%d"));

    if !order.drop.delivery_days.0.iter().any(|day| day == &today_melbourne) {
        return Ok(false);
    }

    let Some(admin) = User::admin().await? else {
        return Ok(false);
    };

    Ok(!admin.push_subscriptions().await?.is_empty())
}

pub async fn announce_arrival(order: &Order) -> laravel::Result<bool> {
    let key = format!("order-arrived:{}", order.id);
    let limit = rate_limit::Limit::per(1, SAME_ARRIVAL_SECONDS.seconds());

    if rate_limit::attempt(&key, limit).await?.is_err() {
        return Ok(false);
    }

    if User::admin().await?.is_some() {
        SendAdminPushJob::for_arrival(order).dispatch().await?;
    }

    Ok(true)
}

fn night_of(order: &Order) -> String {
    order
        .delivery_day
        .map(|day| day.format("%Y-%m-%d"))
        .unwrap_or_else(|| EITHER_NIGHT.to_owned())
}

fn night_change_closes_at(nights: &[String], from: &str, to: &str) -> Option<laravel::time::Timestamp> {
    let first = nights.iter().min()?.as_str();
    let from_day = if from == EITHER_NIGHT { first } else { from };
    let to_day = if to == EITHER_NIGHT { first } else { to };
    let earlier = from_day.min(to_day).parse::<Date>().ok()?;
    let day_before = earlier.minus(1.day());
    let dt = day_before.at(12, 0, 0, 0);
    dt.in_tz(shop::TIMEZONE).ok().map(|z| z.timestamp())
}

fn cash_delivery_fee(drop: &Drop, delivery_day: Option<Date>) -> laravel::Result<&DropItem> {
    let valid_day = delivery_day.is_some_and(|day| {
        let day_str = day.format("%Y-%m-%d");
        drop.delivery_days.0.iter().any(|allowed| allowed == &day_str)
    });

    if !valid_day {
        return Err(DomainError::CannotRecordOrder(format!("Choose one of {}’s delivery days.", drop.name)).into());
    }

    drop.items
        .iter()
        .find(|item| item.product.product_type == ProductType::Delivery)
        .ok_or_else(|| {
            DomainError::CannotRecordOrder(format!(
                "{} has no delivery fee, so its orders can only be picked up.",
                drop.name
            ))
            .into()
        })
}

fn validate_cash_address(address: Option<&CashAddressInput>) -> laravel::Result<ShippingAddress> {
    let street = address.and_then(|a| a.line1.as_deref()).map(str::trim).unwrap_or("");
    let suburb = address.and_then(|a| a.city.as_deref()).map(str::trim).unwrap_or("");
    let postcode = address
        .and_then(|a| a.postal_code.as_deref())
        .map(str::trim)
        .unwrap_or("");

    if street.is_empty() || suburb.is_empty() || postcode.is_empty() {
        return Err(
            DomainError::CannotRecordOrder("Add the street, suburb and postcode to deliver to.".to_owned()).into(),
        );
    }

    if postcode.len() != 4 || !postcode.bytes().all(|b| b.is_ascii_digit()) {
        return Err(
            DomainError::CannotRecordOrder(format!("{postcode} isn’t a postcode. Use its four digits.")).into(),
        );
    }

    Ok(ShippingAddress {
        line1: Some(street.to_owned()),
        line2: None,
        city: Some(suburb.to_owned()),
        state: Some("VIC".to_owned()),
        postal_code: Some(postcode.to_owned()),
        country: Some("AU".to_owned()),
    })
}
