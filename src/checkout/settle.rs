use laravel::db::Builder;
use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan};

use crate::checkout::order_payments::OrderPayments;
use crate::models::{Order, OrderStatus};
use crate::services::PaymentGateway;

const GRACE_MINUTES: i64 = 2;

pub struct SettleClosedCheckout;

impl SettleClosedCheckout {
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
            Box::pin(OrderPayments::mark_expired(order)).await?;
            return Ok(());
        };

        let gateway = laravel::resolve::<dyn PaymentGateway>().await?;
        let session = gateway.expire_checkout_session(&session_id).await?;
        Box::pin(OrderPayments::apply(order, &session)).await
    }

    pub async fn remaining_due_at(order_id: i64) -> laravel::Result<Option<Timestamp>> {
        let Some(order) = Order::query()
            .filter(Order::id.eq(order_id) & Order::status.eq(OrderStatus::Pending))
            .first()
            .await?
        else {
            return Ok(None);
        };

        let due_at = Self::due_at(&order);
        if due_at > laravel::now().timestamp() {
            Ok(Some(due_at))
        } else {
            Ok(None)
        }
    }

    pub async fn settle_order(order_id: i64) -> laravel::Result<()> {
        let Some(mut order) = Order::find(order_id).await? else {
            return Ok(());
        };

        if order.status != OrderStatus::Pending {
            return Ok(());
        }

        Self::settle(&mut order).await
    }
}
