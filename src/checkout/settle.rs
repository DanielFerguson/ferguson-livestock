use laravel::db::Builder;
use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::checkout::order_payments;
use crate::models::{Order, OrderStatus};
use crate::services::PaymentGateway;

const GRACE_MINUTES: i64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettlementCheck {
    AlreadySettled,
    WaitSeconds(i64),
    DueNow,
}

pub fn due_at(order: &Order) -> Timestamp {
    if order.stripe_checkout_session_id.is_some()
        && let Some(expires_at) = order.expires_at
    {
        return expires_at;
    }

    order.created_at.plus(GRACE_MINUTES.minutes())
}

pub fn due() -> Builder<Order> {
    let cut_off = laravel::now().timestamp().minus(GRACE_MINUTES.minutes());

    Order::query().filter(Order::status.eq(OrderStatus::Pending)).filter(
        (Order::stripe_checkout_session_id.is_not_null() & Order::expires_at.le(cut_off))
            | (Order::stripe_checkout_session_id.is_null() & Order::created_at.le(cut_off)),
    )
}

pub async fn settle(order: &mut Order) -> laravel::Result<()> {
    let Some(session_id) = order.stripe_checkout_session_id.clone() else {
        Box::pin(order_payments::mark_expired(order)).await?;
        return Ok(());
    };

    let gateway = laravel::resolve::<dyn PaymentGateway>().await?;
    let session = gateway.expire_checkout_session(&session_id).await?;
    Box::pin(order_payments::apply(order, &session)).await
}

pub async fn check_due(order_id: i64) -> laravel::Result<SettlementCheck> {
    let Some(order) = Order::query()
        .filter(Order::id.eq(order_id) & Order::status.eq(OrderStatus::Pending))
        .first()
        .await?
    else {
        return Ok(SettlementCheck::AlreadySettled);
    };

    let remaining = due_at(&order).duration_since(laravel::now().timestamp());
    let remaining_secs = remaining.as_secs() + i64::from(remaining.subsec_nanos() > 0);
    if remaining_secs > 0 {
        Ok(SettlementCheck::WaitSeconds(remaining_secs))
    } else {
        Ok(SettlementCheck::DueNow)
    }
}

pub async fn settle_order(order_id: i64) -> laravel::Result<()> {
    let Some(mut order) = Order::find(order_id).await? else {
        return Ok(());
    };

    if order.status != OrderStatus::Pending {
        return Ok(());
    }

    settle(&mut order).await
}
