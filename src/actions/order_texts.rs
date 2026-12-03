use std::collections::{BTreeMap, HashSet};

use laravel::db;
use laravel::model::create;
use serde::Serialize;

use crate::config::services::TwilioConfig;
use crate::models::{DeliveryMethod, Drop, Order, OrderStatus, SmsDirection, SmsMessage, SmsStatus, Subscriber};
use crate::sms::order_confirmation_text::OrderConfirmationText;
use crate::sms::text::SmsText;
use crate::support::australian_mobile;
use crate::workflows::OrderConfirmationTextWorkflow;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OrderTextPreviewItem {
    pub phone: String,
    pub name: Option<String>,
    pub orders: Vec<String>,
    pub order_ids: Vec<i64>,
    pub text: String,
    pub segments: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WaitingOrderTextItem {
    pub message_id: i64,
    pub phone: String,
    pub name: Option<String>,
    pub orders: Vec<String>,
    pub text: String,
    pub segments: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SkippedOrderTextItem {
    pub order: String,
    pub name: Option<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct OrderTextsPreview {
    pub texts: Vec<OrderTextPreviewItem>,
    pub waiting: Vec<WaitingOrderTextItem>,
    pub skipped: Vec<SkippedOrderTextItem>,
}

pub async fn for_paid_order(order: &Order) -> laravel::Result<Option<SmsMessage>> {
    let mut loaded = order.clone();
    loaded.load(Order::drop).await?;

    let Some(message) = queue_orders(&[loaded]).await? else {
        return Ok(None);
    };

    OrderConfirmationTextWorkflow::start_for(message.id, false).await?;

    Ok(Some(message))
}

pub async fn preview(drop: &Drop) -> laravel::Result<OrderTextsPreview> {
    let orders = Order::query()
        .with((Order::drop, Order::confirmation_text))
        .filter(
            Order::drop_id.eq(drop.id)
                & Order::status.is_in([OrderStatus::Paid, OrderStatus::CashOwed, OrderStatus::Fulfilled]),
        )
        .order_by(Order::id)
        .get()
        .await?;

    let opted_out: HashSet<String> = Subscriber::query()
        .filter(Subscriber::unsubscribed_at.is_not_null())
        .pluck(Subscriber::phone)
        .await?
        .into_iter()
        .collect();

    let mut groups: BTreeMap<(String, String), Vec<Order>> = BTreeMap::new();
    let mut group_order: Vec<(String, String)> = Vec::new();
    let mut skipped = Vec::new();

    for order in orders {
        let phone = order.phone.as_deref().and_then(australian_mobile::to_e164);
        let existing_text = order.confirmation_text.as_ref();

        let reason = match existing_text {
            Some(msg) if msg.status == SmsStatus::Queued => None,
            Some(_) => Some("Already texted"),
            None if order.status == OrderStatus::Fulfilled => Some("Already collected or delivered"),
            None if phone.is_none() => Some("No Australian mobile number"),
            None if phone.as_ref().is_some_and(|p| opted_out.contains(p)) => Some("Has opted out of texts"),
            None => None,
        };

        if let Some(reason) = reason {
            skipped.push(SkippedOrderTextItem {
                order: order.reference(),
                name: order.customer_name.clone(),
                reason: reason.to_owned(),
            });
        } else if existing_text.is_none()
            && let Some(e164) = phone
        {
            let method = match order.delivery_method {
                DeliveryMethod::Delivery => "delivery",
                DeliveryMethod::Pickup => "pickup",
            };
            let key = (e164, method.to_owned());
            if !groups.contains_key(&key) {
                group_order.push(key.clone());
            }
            groups.entry(key).or_default().push(order);
        }
    }

    let mut texts = Vec::with_capacity(group_order.len());
    for key in group_order {
        if let Some(group) = groups.remove(&key) {
            let text = OrderConfirmationText::for_orders(&group);
            let segments = text.segments();
            texts.push(OrderTextPreviewItem {
                phone: key.0,
                name: group[0].customer_name.clone(),
                orders: group.iter().map(Order::reference).collect(),
                order_ids: group.iter().map(|o| o.id).collect(),
                text: text.text,
                segments,
            });
        }
    }

    let waiting = waiting(drop).await?;

    Ok(OrderTextsPreview {
        texts,
        waiting,
        skipped,
    })
}

pub async fn send_now(drop: &Drop) -> laravel::Result<usize> {
    let preview = preview(drop).await?;
    let mut message_ids: Vec<i64> = preview.waiting.iter().map(|w| w.message_id).collect();

    for item in &preview.texts {
        if item.order_ids.is_empty() {
            continue;
        }
        let orders = Order::query()
            .with(Order::drop)
            .filter(Order::id.is_in(&item.order_ids))
            .order_by(Order::id)
            .get()
            .await?;
        if !orders.is_empty()
            && let Some(message) = queue_orders(&orders).await?
        {
            message_ids.push(message.id);
        }
    }

    for &message_id in &message_ids {
        OrderConfirmationTextWorkflow::resume_or_send_now(message_id).await?;
    }

    Ok(message_ids.len())
}

pub async fn send_waiting_now(message: &SmsMessage) -> laravel::Result<bool> {
    if !message.is_order_confirmation || message.status != SmsStatus::Queued {
        return Ok(false);
    }

    OrderConfirmationTextWorkflow::resume_or_send_now(message.id).await?;

    Ok(true)
}

pub async fn rewrite_waiting(order: &Order) -> laravel::Result<()> {
    let Some(message_id) = order.confirmation_sms_message_id else {
        return Ok(());
    };

    let Some(message) = SmsMessage::find(message_id).await? else {
        return Ok(());
    };

    if message.status != SmsStatus::Queued {
        return Ok(());
    }

    let orders = Order::query()
        .with(Order::drop)
        .filter(Order::confirmation_sms_message_id.eq(message.id))
        .order_by(Order::id)
        .get()
        .await?;

    if orders.is_empty() {
        return Ok(());
    }

    let body = OrderConfirmationText::for_orders(&orders).text;

    SmsMessage::query()
        .filter(SmsMessage::id.eq(message.id) & SmsMessage::status.eq(SmsStatus::Queued))
        .update()
        .body(body)
        .await?;

    Ok(())
}

async fn queue_orders(orders: &[Order]) -> laravel::Result<Option<SmsMessage>> {
    let Some(phone) = orders
        .first()
        .and_then(|o| o.phone.as_deref())
        .and_then(australian_mobile::to_e164)
    else {
        return Ok(None);
    };

    let subscriber = Subscriber::first_where(Subscriber::phone.eq(&phone)).await?;
    if subscriber.as_ref().is_some_and(|s| !s.is_subscribed()) {
        return Ok(None);
    }

    let from = laravel::config()
        .section::<TwilioConfig>()
        .from()
        .unwrap_or_default()
        .to_owned();
    let subscriber_id = subscriber.as_ref().map(|s| s.id);
    let order_ids: Vec<i64> = orders.iter().map(|o| o.id).collect();

    db::transaction(async |_| {
        let free_ids: Vec<i64> = Order::query()
            .filter(
                Order::id.is_in(&order_ids)
                    & Order::confirmation_sms_message_id.is_null()
                    & Order::status.is_in([OrderStatus::Paid, OrderStatus::CashOwed]),
            )
            .lock_for_update()
            .pluck(Order::id)
            .await?;

        let to_text: Vec<Order> = orders.iter().filter(|o| free_ids.contains(&o.id)).cloned().collect();

        if to_text.is_empty() {
            return Ok(None);
        }

        let body = OrderConfirmationText::for_orders(&to_text).text;
        let message = create!(SmsMessage {
            subscriber_id,
            contact_phone: &phone,
            direction: SmsDirection::Outbound,
            to: &phone,
            from: &from,
            body,
            status: SmsStatus::Queued,
            is_order_confirmation: true,
        })
        .await?;

        Order::query()
            .filter(Order::id.is_in(&free_ids))
            .update()
            .confirmation_sms_message_id(Some(message.id))
            .await?;

        Ok(Some(message))
    })
    .await
}

async fn waiting(drop: &Drop) -> laravel::Result<Vec<WaitingOrderTextItem>> {
    let messages = SmsMessage::query()
        .with(SmsMessage::orders)
        .filter(SmsMessage::is_order_confirmation.eq(true) & SmsMessage::status.eq(SmsStatus::Queued))
        .has_where(SmsMessage::orders, Order::drop_id.eq(drop.id))
        .order_by(SmsMessage::id)
        .get()
        .await?;

    Ok(messages
        .into_iter()
        .map(|msg| {
            let segments = SmsText::new(&msg.body).segments();
            let name = msg.orders.first().and_then(|o| o.customer_name.clone());
            let orders = msg.orders.iter().map(Order::reference).collect();
            WaitingOrderTextItem {
                message_id: msg.id,
                phone: msg.to,
                name,
                orders,
                text: msg.body,
                segments,
            }
        })
        .collect())
}
