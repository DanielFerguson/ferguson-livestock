use serde_json::Value;

use crate::checkout::order_payments::OrderPayments;
use crate::models::{Order, StripeEvent};
use crate::services::CheckoutSession;

pub struct HandleStripeEvent;

impl HandleStripeEvent {
    pub async fn handle(event: &StripeEvent) -> laravel::Result<()> {
        let Some(object_value) = event.payload.get("data").and_then(|data| data.get("object")) else {
            return Ok(());
        };

        if event.event_type == "charge.refunded" {
            Self::refund(object_value).await?;
            return Ok(());
        }

        let session = CheckoutSession::from_stripe(object_value);
        let Some(mut order) = Self::order_for(&session).await? else {
            return Ok(());
        };

        match event.event_type.as_str() {
            "checkout.session.completed" | "checkout.session.expired" => {
                Box::pin(OrderPayments::apply(&mut order, &session)).await?;
            }
            "checkout.session.async_payment_succeeded" => {
                Box::pin(OrderPayments::mark_paid(&mut order, &session)).await?;
            }
            "checkout.session.async_payment_failed" => {
                Box::pin(OrderPayments::mark_failed(&mut order)).await?;
            }
            _ => {}
        }

        Ok(())
    }

    async fn order_for(session: &CheckoutSession) -> laravel::Result<Option<Order>> {
        if session.id.is_empty() {
            return Ok(None);
        }

        if let Some(order) = Order::first_where(Order::stripe_checkout_session_id.eq(&session.id)).await? {
            return Ok(Some(order));
        }

        let Some(order_public_id) = session.order_public_id.as_deref() else {
            return Ok(None);
        };
        let Ok(ulid) = order_public_id.parse::<laravel::str::Ulid>() else {
            return Ok(None);
        };

        Order::query()
            .filter(Order::public_id.eq(ulid) & Order::stripe_checkout_session_id.is_null())
            .first()
            .await
    }

    async fn refund(charge: &Value) -> laravel::Result<()> {
        let Some(payment_intent) = charge.get("payment_intent").and_then(Value::as_str) else {
            return Ok(());
        };
        let Some(amount_refunded) = charge.get("amount_refunded").and_then(Value::as_i64) else {
            return Ok(());
        };

        let Some(mut order) = Order::first_where(Order::stripe_payment_intent_id.eq(payment_intent)).await? else {
            return Ok(());
        };

        let amount = i32::try_from(amount_refunded).unwrap_or(i32::MAX);
        OrderPayments::record_refund(&mut order, amount).await
    }
}
