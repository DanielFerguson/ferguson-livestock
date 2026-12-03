use std::collections::BTreeMap;

use laravel::db;
use laravel::model::update;
use laravel::time::Timestamp;

use crate::actions::conversations::OrderConfirmationTexts;
use crate::config::services::TwilioConfig;
use crate::config::shop::ShopConfig;
use crate::jobs::send_meta_event::SendMetaEvent;
use crate::mail::in_house;
use crate::mail::late_payment::LatePaymentNotification;
use crate::mail::new_order::NewOrderNotification;
use crate::mail::order_confirmation::OrderConfirmation;
use crate::models::{Order, OrderStatus};
use crate::services::{CheckoutSession, PaymentGateway};
use crate::stock::ledger::StockLedger;
use crate::support::errors::DomainError;
use crate::support::meta::{MetaConversions, MetaEvents};

pub struct OrderPayments;

impl OrderPayments {
    pub async fn apply(order: &mut Order, session: &CheckoutSession) -> laravel::Result<()> {
        if session.is_paid() {
            Self::mark_paid(order, session).await?;
        } else if session.is_awaiting_payment() {
            Self::mark_processing(order, session).await?;
        } else if session.is_expired() {
            Self::mark_expired(order).await?;
        }

        Ok(())
    }

    pub async fn mark_paid(order: &mut Order, session: &CheckoutSession) -> laravel::Result<bool> {
        if !transition(
            order,
            &[OrderStatus::Pending, OrderStatus::Processing],
            OrderStatus::Paid,
        )
        .await?
        {
            return Box::pin(Self::recover_late_payment(order, session)).await;
        }

        Box::pin(Self::confirm_paid(order, session)).await?;

        Ok(true)
    }

    async fn confirm_paid(order: &mut Order, session: &CheckoutSession) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        update_buyer_details(order, session, Some(now)).await?;

        let shop_email = laravel::config().section::<ShopConfig>().email().to_owned();

        if let Some(customer_email) = order.email.clone() {
            let confirmation = OrderConfirmation::for_order(order.clone()).await?;
            in_house::to(customer_email).queue(confirmation).await?;
        }

        let notification = NewOrderNotification::for_order(order.clone()).await?;
        in_house::to(shop_email).queue(notification).await?;

        let twilio_configured = laravel::config()
            .section::<TwilioConfig>()
            .account_sid
            .as_deref()
            .is_some_and(|sid| !sid.trim().is_empty());

        if order.phone.as_deref().is_some_and(|p| !p.trim().is_empty()) && twilio_configured {
            OrderConfirmationTexts::for_paid_order(order).await?;
        }

        if MetaConversions::is_enabled() {
            let event = MetaEvents::purchase(order).await?;
            SendMetaEvent { event }.dispatch().await?;
        }

        Ok(())
    }

    async fn recover_late_payment(order: &mut Order, session: &CheckoutSession) -> laravel::Result<bool> {
        if !session.is_paid() || !matches!(order.status, OrderStatus::Expired | OrderStatus::Failed) {
            return Ok(false);
        }

        let order_id = order.id;
        let outcome = db::transaction(async move |_| {
            let mut locked = Order::find_or_fail(order_id).await?;
            if !transition(
                &mut locked,
                &[OrderStatus::Expired, OrderStatus::Failed],
                OrderStatus::Paid,
            )
            .await?
            {
                return Ok(false);
            }

            if !StockLedger::reclaim(&locked).await? {
                return Err(DomainError::InsufficientStock {
                    available: BTreeMap::new(),
                }
                .into());
            }

            Ok(true)
        })
        .await;

        match outcome {
            Ok(true) => {
                order.refresh().await?;
                Box::pin(Self::confirm_paid(order, session)).await?;
                Ok(true)
            }
            Ok(false) => {
                order.refresh().await?;
                Ok(false)
            }
            Err(error)
                if matches!(
                    error.downcast_ref::<DomainError>(),
                    Some(DomainError::InsufficientStock { .. })
                ) =>
            {
                order.refresh().await?;
                Box::pin(Self::refund_late_payment(order, session)).await?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    async fn refund_late_payment(order: &mut Order, session: &CheckoutSession) -> laravel::Result<()> {
        update_buyer_details(order, session, None).await?;

        if order.refunded_at.is_some() {
            return Ok(());
        }

        let payment_intent_id = order.stripe_payment_intent_id.clone();
        let refunded = payment_intent_id.is_some();

        if let Some(pi_id) = payment_intent_id {
            let gateway = laravel::resolve::<dyn PaymentGateway>().await?;
            gateway
                .refund(&pi_id, &format!("late-payment-{}", order.public_id))
                .await?;
            Self::record_refund(order, order.total).await?;
        }

        let shop_email = laravel::config().section::<ShopConfig>().email().to_owned();
        let mail = LatePaymentNotification::for_order(order.clone(), refunded).await?;
        in_house::to(shop_email).queue(mail).await?;

        Ok(())
    }

    pub async fn mark_processing(order: &mut Order, session: &CheckoutSession) -> laravel::Result<bool> {
        if !transition(order, &[OrderStatus::Pending], OrderStatus::Processing).await? {
            return Ok(false);
        }

        update_buyer_details(order, session, None).await?;

        Ok(true)
    }

    pub async fn mark_expired(order: &mut Order) -> laravel::Result<bool> {
        let order_id = order.id;
        let expired = db::transaction(async move |_| {
            let mut current = Order::find_or_fail(order_id).await?;
            if !transition(&mut current, &[OrderStatus::Pending], OrderStatus::Expired).await? {
                return Ok(false);
            }

            StockLedger::release(&mut current).await?;
            Ok(true)
        })
        .await?;

        order.refresh().await?;
        Ok(expired)
    }

    pub async fn mark_failed(order: &mut Order) -> laravel::Result<bool> {
        let order_id = order.id;
        let failed = db::transaction(async move |_| {
            let mut current = Order::find_or_fail(order_id).await?;
            if !transition(
                &mut current,
                &[OrderStatus::Pending, OrderStatus::Processing],
                OrderStatus::Failed,
            )
            .await?
            {
                return Ok(false);
            }

            StockLedger::release(&mut current).await?;
            Ok(true)
        })
        .await?;

        order.refresh().await?;
        Ok(failed)
    }

    pub async fn mark_cash_received(order: &mut Order) -> laravel::Result<bool> {
        if !transition(order, &[OrderStatus::CashOwed], OrderStatus::Paid).await? {
            return Ok(false);
        }

        let now = laravel::now().timestamp();
        update!(order { paid_at: Some(now) }).await?;

        Ok(true)
    }

    pub async fn cancel_cash_order(order: &mut Order) -> laravel::Result<bool> {
        let order_id = order.id;
        let cancelled = db::transaction(async move |_| {
            let mut current = Order::find_or_fail(order_id).await?;
            if !transition(&mut current, &[OrderStatus::CashOwed], OrderStatus::Expired).await? {
                return Ok(false);
            }

            StockLedger::release(&mut current).await?;
            Ok(true)
        })
        .await?;

        order.refresh().await?;
        Ok(cancelled)
    }

    pub async fn mark_fulfilled(order: &mut Order) -> laravel::Result<bool> {
        if !transition(order, &[OrderStatus::Paid], OrderStatus::Fulfilled).await? {
            return Ok(false);
        }

        let now = laravel::now().timestamp();
        update!(order {
            fulfilled_at: Some(now),
        })
        .await?;

        Ok(true)
    }

    pub async fn record_refund(order: &mut Order, amount_refunded: i32) -> laravel::Result<()> {
        order.refresh().await?;

        if amount_refunded <= order.amount_refunded {
            return Ok(());
        }

        let capped = amount_refunded.min(order.total);
        let refunded_at = order.refunded_at.unwrap_or_else(|| laravel::now().timestamp());

        update!(order {
            amount_refunded: capped,
            refunded_at: Some(refunded_at),
        })
        .await?;

        Ok(())
    }
}

async fn transition(order: &mut Order, from: &[OrderStatus], to: OrderStatus) -> laravel::Result<bool> {
    let now = laravel::now().timestamp();
    let changed = Order::query()
        .filter(Order::id.eq(order.id) & Order::status.is_in(from.iter().copied()))
        .update()
        .status(to)
        .updated_at(now)
        .await?
        == 1;

    order.refresh().await?;

    Ok(changed)
}

async fn update_buyer_details(
    order: &mut Order,
    session: &CheckoutSession,
    paid_at: Option<Timestamp>,
) -> laravel::Result<()> {
    let customer_name = session.customer_name.clone().or_else(|| order.customer_name.clone());
    let email = session.email.clone().or_else(|| order.email.clone());
    let phone = session.phone.clone().or_else(|| order.phone.clone());
    let shipping_address = session
        .shipping_address
        .clone()
        .or_else(|| order.shipping_address.clone());
    let stripe_payment_intent_id = session
        .payment_intent_id
        .clone()
        .or_else(|| order.stripe_payment_intent_id.clone());
    let next_paid_at = paid_at.or(order.paid_at);

    update!(order {
        customer_name,
        email,
        phone,
        shipping_address,
        stripe_payment_intent_id,
        paid_at: next_paid_at,
    })
    .await?;

    Ok(())
}
