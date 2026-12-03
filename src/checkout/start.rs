use std::collections::BTreeMap;

use laravel::cache;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::{ToSpan, civil::Date};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::checkout::order_payments::OrderPayments;
use crate::checkout::settle::SettleClosedCheckout;
use crate::config::shop::ShopConfig;
use crate::jobs::send_meta_event::SendMetaEvent;
use crate::models::{DeliveryMethod, Drop, DropItem, Order, OrderItem, OrderStatus, ProductType};
use crate::services::{CheckoutLineItem, NewCheckoutSession, PaymentGateway};
use crate::stock::ledger::{ReserveContext, StockLedger};
use crate::support::ad_campaign::AdCampaign;
use crate::support::errors::DomainError;
use crate::support::meta::{MetaConversions, MetaEvents, MetaVisitor};
use crate::support::turnstile::Turnstile;
use crate::workflows::checkout::CheckoutSettlementWorkflow;

const PAYMENT_PAGE_MINUTES: i64 = 31;
const SETTING_UP_SECONDS: i64 = 120;
const TRIES_PER_VISITOR: i64 = 5;
const VISITOR_WINDOW_SECONDS: i64 = 600;
const TRIES_PER_IP_ADDRESS: i64 = 60;
const IP_ADDRESS_WINDOW_SECONDS: i64 = 35 * 60;

#[derive(Clone, Debug)]
pub struct CheckoutRequest {
    pub drop_id: i64,
    pub quantities: BTreeMap<i64, i32>,
    pub delivery_method: DeliveryMethod,
    pub delivery_day: Option<Date>,
    pub session_id: String,
    pub ip: String,
    pub bot_check_token: String,
    pub early_access_token: Option<String>,
    pub visitor: Option<MetaVisitor>,
    pub campaign: Option<AdCampaign>,
    pub either_night: bool,
}

pub struct StartCheckout;

impl StartCheckout {
    pub async fn run(request: CheckoutRequest) -> laravel::Result<String> {
        let fingerprint = sha256_hex(&request.session_id);

        limit_tries(&fingerprint, &request.ip).await?;

        if !Turnstile::passes(Some(&request.bot_check_token), Some(&request.ip)).await {
            return Err(DomainError::FailedBotCheck.into());
        }

        let drop = Drop::query()
            .filter(Drop::id.eq(request.drop_id))
            .with(Drop::items.with(DropItem::product))
            .first_or_fail()
            .await?;

        let early_access = has_early_access(&drop, request.early_access_token.as_deref());
        let quantities = validated(&drop, &request)?;

        Box::pin(let_go_of_earlier_checkouts(&fingerprint)).await?;

        let delivery_day = if request.delivery_method == DeliveryMethod::Delivery {
            request.delivery_day
        } else {
            None
        };

        let hold_minutes = laravel::config().section::<ShopConfig>().hold_minutes;
        let expires_at = laravel::now().timestamp().plus(hold_minutes.minutes());

        let context = ReserveContext {
            session_fingerprint: fingerprint.clone(),
            early_access,
            meta_visitor: request.visitor.as_ref().map(MetaVisitor::to_data),
            utm_source: request.campaign.as_ref().map(|c| c.source.clone()),
            utm_medium: request.campaign.as_ref().and_then(|c| c.medium.clone()),
            utm_campaign: request.campaign.as_ref().and_then(|c| c.campaign.clone()),
        };

        let mut order = match Box::pin(StockLedger::reserve(
            &drop,
            &quantities,
            request.delivery_method,
            delivery_day,
            expires_at,
            context,
        ))
        .await
        {
            Ok(order) => order,
            Err(error)
                if matches!(
                    error.downcast_ref::<DomainError>(),
                    Some(DomainError::InsufficientStock { .. } | DomainError::CheckoutBusy)
                ) =>
            {
                give_back_try(&fingerprint, &request.ip).await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };

        // Scheduled before calling Stripe so abandoned checkouts release stock even if the request fails.
        CheckoutSettlementWorkflow {
            order_id: order.id,
            due_at: SettleClosedCheckout::due_at(&order),
        }
        .start()
        .await?;

        let gateway = laravel::resolve::<dyn PaymentGateway>().await?;
        let payment_page = build_payment_page(&mut order).await?;

        let session = match gateway.create_checkout_session(&payment_page).await {
            Ok(session) => session,
            Err(error)
                if matches!(
                    error.downcast_ref::<DomainError>(),
                    Some(DomainError::PaymentProviderUnavailable(_))
                ) =>
            {
                OrderPayments::mark_expired(&mut order).await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };

        update!(order {
            stripe_checkout_session_id: Some(session.id.clone()),
        })
        .await?;

        if MetaConversions::is_enabled() {
            let visitor = request.visitor.clone().unwrap_or_else(|| MetaVisitor {
                ip: Some(request.ip.clone()),
                ..MetaVisitor::default()
            });
            let event = MetaEvents::initiate_checkout(&order, &visitor).await?;
            SendMetaEvent { event }.dispatch().await?;
        }

        Ok(session.url.unwrap_or_default())
    }
}

fn sha256_hex(input: &str) -> String {
    hex::encode(Sha256::digest(input.as_bytes()))
}

fn has_early_access(drop: &Drop, provided: Option<&str>) -> bool {
    match (drop.early_access_token.as_deref(), provided) {
        (Some(expected), Some(actual)) => {
            expected.len() == actual.len() && bool::from(expected.as_bytes().ct_eq(actual.as_bytes()))
        }
        _ => false,
    }
}

fn limits(fingerprint: &str, ip: &str) -> [(String, i64, i64); 2] {
    [
        (
            format!("checkout:visitor:{fingerprint}:{ip}"),
            TRIES_PER_VISITOR,
            VISITOR_WINDOW_SECONDS,
        ),
        (
            format!("checkout:ip:{ip}"),
            TRIES_PER_IP_ADDRESS,
            IP_ADDRESS_WINDOW_SECONDS,
        ),
    ]
}

async fn limit_tries(fingerprint: &str, ip: &str) -> laravel::Result<()> {
    let now_secs = laravel::now().timestamp().as_second();
    let entries = limits(fingerprint, ip);

    for (key, max_tries, window_secs) in &entries {
        let until_key = format!("{key}:until");
        let until: Option<i64> = cache::get(&until_key).await?;

        if until.is_some_and(|ts| ts <= now_secs) {
            cache::forget(key).await?;
            cache::forget(&until_key).await?;
            continue;
        }

        let count: Option<i64> = cache::get(key).await?;
        if count.unwrap_or(0) >= *max_tries {
            let retry_after_seconds = (until.unwrap_or(now_secs + *window_secs) - now_secs).max(1) as u64;
            return Err(DomainError::TooManyCheckoutAttempts { retry_after_seconds }.into());
        }
    }

    for (key, _max_tries, window_secs) in entries {
        let until_key = format!("{key}:until");
        cache::add(&until_key, now_secs + window_secs, window_secs.seconds()).await?;
        cache::increment_or_add(&key, 1_i64, window_secs.seconds()).await?;
    }

    Ok(())
}

async fn give_back_try(fingerprint: &str, ip: &str) -> laravel::Result<()> {
    for (key, _, _) in limits(fingerprint, ip) {
        cache::decrement(&key, 1_i64).await?;
    }

    Ok(())
}

fn validated(drop: &Drop, request: &CheckoutRequest) -> laravel::Result<BTreeMap<i64, i32>> {
    let mut quantities: BTreeMap<i64, i32> = request
        .quantities
        .iter()
        .filter(|&(_, &qty)| qty > 0)
        .map(|(&id, &qty)| (id, qty))
        .collect();

    if quantities.is_empty() {
        return Err(DomainError::InvalidCheckout("Choose a box or at least one extra.".to_owned()).into());
    }

    let mut boxes = 0_i32;

    for (&drop_item_id, &quantity) in &quantities {
        let Some(item) = drop.items.iter().find(|candidate| candidate.id == drop_item_id) else {
            return Err(
                DomainError::InvalidCheckout("Something in your order isn’t part of this drop.".to_owned()).into(),
            );
        };

        if item.product.product_type == ProductType::Delivery {
            return Err(
                DomainError::InvalidCheckout("Something in your order isn’t part of this drop.".to_owned()).into(),
            );
        }

        let max_per_order = i32::from(item.max_per_order);
        if quantity > max_per_order {
            return Err(DomainError::InvalidCheckout(format!(
                "You can order up to {max_per_order} of {}.",
                item.product.name
            ))
            .into());
        }

        if item.product.product_type == ProductType::Box {
            boxes += quantity;
        }
    }

    if boxes > 1 {
        return Err(DomainError::InvalidCheckout("Choose one box per order.".to_owned()).into());
    }

    if request.delivery_method == DeliveryMethod::Delivery {
        let fee = delivery_fee(drop, request)?;
        quantities.insert(fee.id, 1);
    }

    Ok(quantities)
}

fn delivery_fee<'a>(drop: &'a Drop, request: &CheckoutRequest) -> laravel::Result<&'a DropItem> {
    let either_night = request.either_night && request.delivery_day.is_none() && drop.delivery_days.0.len() > 1;

    if request.delivery_day.is_none() && !either_night {
        return Err(DomainError::InvalidCheckout("Choose which night suits you for delivery.".to_owned()).into());
    }

    if let Some(day) = request.delivery_day {
        let day_str = day.format("%Y-%m-%d");
        if !drop.delivery_days.0.iter().any(|allowed| allowed == &day_str) {
            return Err(DomainError::InvalidCheckout(
                "That delivery night isn’t available. Choose another.".to_owned(),
            )
            .into());
        }
    }

    drop.items
        .iter()
        .find(|item| item.product.product_type == ProductType::Delivery)
        .ok_or_else(|| {
            DomainError::InvalidCheckout(
                "Delivery isn’t available for this drop. Choose farm pickup instead.".to_owned(),
            )
            .into()
        })
}

async fn let_go_of_earlier_checkouts(fingerprint: &str) -> laravel::Result<()> {
    let earlier = Order::query()
        .filter(Order::session_fingerprint.eq(fingerprint) & Order::status.eq(OrderStatus::Pending))
        .get()
        .await?;

    let setting_up_cutoff = laravel::now().timestamp().minus(SETTING_UP_SECONDS.seconds());
    let mut gateway = None;

    for mut order in earlier {
        let Some(session_id) = order.stripe_checkout_session_id.clone() else {
            if order.created_at > setting_up_cutoff {
                continue;
            }
            OrderPayments::mark_expired(&mut order).await?;
            continue;
        };

        let gw = match gateway.as_ref() {
            Some(existing) => existing,
            None => {
                let resolved = laravel::resolve::<dyn PaymentGateway>().await?;
                gateway.insert(resolved)
            }
        };

        let session = gw.expire_checkout_session(&session_id).await?;
        OrderPayments::apply(&mut order, &session).await?;
    }

    Ok(())
}

async fn build_payment_page(order: &mut Order) -> laravel::Result<NewCheckoutSession> {
    order.load_missing(Order::items.with(OrderItem::drop_item)).await?;

    let line_items = order
        .items
        .iter()
        .map(|item| CheckoutLineItem {
            price: item.drop_item.stripe_price_id.clone(),
            quantity: item.quantity,
        })
        .collect();

    let base = laravel::config().section::<ShopConfig>().canonical_url().to_owned();

    Ok(NewCheckoutSession {
        order_public_id: order.public_id.to_string(),
        line_items,
        collect_shipping_address: order.delivery_method == DeliveryMethod::Delivery,
        expires_at: laravel::now().timestamp().plus(PAYMENT_PAGE_MINUTES.minutes()),
        success_url: format!("{base}/order-confirmed?session_id={{CHECKOUT_SESSION_ID}}"),
        cancel_url: format!("{base}/checkout/cancel?session_id={{CHECKOUT_SESSION_ID}}"),
    })
}
