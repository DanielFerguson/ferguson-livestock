use laravel::http::{Redirect, Request, Response};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::ToSpan;
use laravel::validation::{InvalidInput, ValidationError};
use serde::Serialize;
use serde_json::json;

use crate::actions::orders::{
    announce_arrival as announce_arrival_action, can_announce_arrival, change_delivery_night,
    delivery_night_choices_for,
};
use crate::config::shop;
use crate::http::handlers::pages;
use crate::mail::in_house;
use crate::mail::new_feedback::NewFeedbackNotification;
use crate::mail::order_confirmation::OrderConfirmation;
use crate::models::{DeliveryMethod, Order, OrderFeedback, OrderItem, OrderStatus, PaymentMethod};
use crate::support::errors::DomainError;
use crate::support::money;

const CHANGEABLE_EITHER: &str = "either";

#[derive(Clone, Debug, Serialize)]
struct OrderItemView {
    name: String,
    quantity: i32,
    free: bool,
    unit_price_formatted: String,
    line_total_formatted: String,
}

#[derive(Clone, Debug, Serialize)]
struct NightChoiceView {
    value: String,
    label: String,
    selected: bool,
}

#[laravel::input]
#[validate(anyone, form = "night")]
pub struct ChangeNightInput {
    #[validate(required.message("Choose a night."), max_length(10))]
    pub night: String,
}

#[laravel::input]
#[validate(anyone, form = "feedback")]
pub struct LeaveFeedbackInput {
    #[validate(
        required.message("Choose from 1 to 5 stars."),
        invalid = "Choose from 1 to 5 stars.",
        between(1, 5).message("Choose from 1 to 5 stars."),
    )]
    pub rating: i16,

    #[validate(max_length(2000).message("Please keep it under 2,000 characters."))]
    pub comment: Option<String>,
}

async fn find_placed_order(token: &str) -> laravel::Result<Order> {
    if !Order::is_valid_access_token(token) {
        laravel::abort!(404);
    }

    Order::query()
        .filter(Order::access_token.eq(token) & Order::status.is_in(Order::placed_statuses().to_vec()))
        .first()
        .await?
        .or_abort(404)
}

pub async fn show(Params(token): Params<String>, request: Request) -> laravel::Result<Response> {
    let mut order = find_placed_order(&token).await?;
    order
        .load((Order::items.with(OrderItem::product), Order::drop, Order::feedback))
        .await?;

    let also_in_text = also_in_text(&order).await?;
    let night_choices = delivery_night_choices_for(&order);
    let can_announce = can_announce_arrival(&order).await?;

    let first_name = order.first_name().unwrap_or("friend").to_owned();
    let is_refunded_in_full = order.is_refunded_in_full();
    let subheading = if is_refunded_in_full {
        "Your order has been refunded"
    } else if order.status == OrderStatus::Processing {
        "Your payment is on its way"
    } else if order.status == OrderStatus::Fulfilled && order.delivery_method == DeliveryMethod::Delivery {
        "Your order has been delivered"
    } else if order.status == OrderStatus::Fulfilled {
        "You’ve collected your order"
    } else {
        "We’re getting your order ready"
    };

    let payment_label = if order.status == OrderStatus::CashOwed {
        "Cash, still to pay"
    } else if order.payment_method == PaymentMethod::Cash {
        "Paid in cash"
    } else if order.status == OrderStatus::Processing {
        "Bank payment, clearing"
    } else {
        "Paid online"
    };

    let reference = order.reference();
    let text_us_url = format!(
        "sms:{}?&body={}",
        shop::PHONE_INTERNATIONAL,
        urlencoding::encode(&format!("Hi, about my order {reference}: "))
    );

    let items: Vec<OrderItemView> = order
        .items
        .iter()
        .map(|item| OrderItemView {
            name: item.product.name.clone(),
            quantity: item.quantity,
            free: item.free,
            unit_price_formatted: money::format(item.unit_price),
            line_total_formatted: money::format(item.line_total()),
        })
        .collect();

    let paid_or_created = order.paid_at.unwrap_or(order.created_at);
    let receipt_date = format_melbourne_date(&paid_or_created);
    let is_paid_for_receipt = order.paid_at.is_some() && order.status != OrderStatus::CashOwed;
    let printed_date = format_melbourne_date(if is_paid_for_receipt {
        order.paid_at.as_ref().unwrap_or(&order.created_at)
    } else {
        &order.created_at
    });
    let printed_status = if is_refunded_in_full {
        match order.refunded_at {
            Some(ref refunded) => format!("Refunded {}", format_melbourne_date(refunded)),
            None => "Refunded".to_owned(),
        }
    } else if is_paid_for_receipt {
        format!("Paid {printed_date}")
    } else {
        payment_label.to_owned()
    };

    let current_night = order
        .delivery_day
        .map(|d| d.format("%Y-%m-%d"))
        .unwrap_or_else(|| CHANGEABLE_EITHER.to_owned());

    let night_options: Vec<NightChoiceView> = order
        .drop
        .delivery_days
        .0
        .iter()
        .cloned()
        .chain(std::iter::once(CHANGEABLE_EITHER.to_owned()))
        .filter(|night| night == &current_night || night_choices.contains(night))
        .map(|night| {
            let label = if night == CHANGEABLE_EITHER {
                "Either night suits me".to_owned()
            } else if let Ok(date) = night.parse::<laravel::time::civil::Date>() {
                format!("{} night, {}", date.format("%A"), date.format("%-d %B"))
            } else {
                night.clone()
            };
            let selected = night == current_night;
            NightChoiceView {
                value: night,
                label,
                selected,
            }
        })
        .collect();

    let also_in_text_summary = match also_in_text.len() {
        0 => None,
        1 => Some(also_in_text[0].reference()),
        _ => {
            let refs: Vec<String> = also_in_text.iter().map(Order::reference).collect();
            let (last, head) = refs.split_last().unwrap();
            Some(format!("{} and {last}", head.join(", ")))
        }
    };

    let address_single_line = order.shipping_address.as_ref().map(|addr| {
        let mut parts = Vec::new();
        if let Some(ref l1) = addr.line1
            && !l1.trim().is_empty()
        {
            parts.push(l1.trim().to_owned());
        }
        if let Some(ref l2) = addr.line2
            && !l2.trim().is_empty()
        {
            parts.push(l2.trim().to_owned());
        }
        let city_post = format!(
            "{} {}",
            addr.city.as_deref().unwrap_or(""),
            addr.postal_code.as_deref().unwrap_or("")
        )
        .trim()
        .to_owned();
        if !city_post.is_empty() {
            parts.push(city_post);
        }
        parts.join(", ")
    });

    let mut base = pages::base_layout_data(&request, &["source-sans", "cormorant", "caveat"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert(
            "page_title".to_owned(),
            json!(format!("Your order {reference} | Ferguson Livestock")),
        );
        obj.insert("page_description".to_owned(), json!("Your Ferguson Livestock order."));
        obj.insert("page_robots".to_owned(), json!("noindex, nofollow"));
        obj.insert("ad_tracking".to_owned(), json!(false));
        obj.insert("first_name".to_owned(), json!(first_name));
        obj.insert("subheading".to_owned(), json!(subheading));
        obj.insert("payment_label".to_owned(), json!(payment_label));
        obj.insert("text_us_url".to_owned(), json!(text_us_url));
        obj.insert("can_announce_arrival".to_owned(), json!(can_announce));
        obj.insert("has_night_choices".to_owned(), json!(!night_choices.is_empty()));
        obj.insert("night_options".to_owned(), serde_json::to_value(&night_options)?);
        obj.insert("also_in_text_summary".to_owned(), json!(also_in_text_summary));
        obj.insert(
            "order".to_owned(),
            json!({
                "id": order.id,
                "access_token": order.access_token,
                "reference": reference,
                "status": order.status,
                "is_processing": order.status == OrderStatus::Processing,
                "is_fulfilled": order.status == OrderStatus::Fulfilled,
                "is_cash_owed": order.status == OrderStatus::CashOwed,
                "is_cash_method": order.payment_method == PaymentMethod::Cash,
                "is_delivery": order.delivery_method == DeliveryMethod::Delivery,
                "is_refunded_in_full": is_refunded_in_full,
                "delivery_night": order.delivery_night(Some(&order.drop)),
                "pickup_times": order.drop.pickup_times(),
                "shipping_address": order.shipping_address,
                "address_single_line": address_single_line,
                "has_email": order.email.is_some(),
                "email_hint": order.email_hint(),
                "items": items,
                "total_formatted": money::format(order.total),
                "amount_refunded": order.amount_refunded,
                "amount_refunded_formatted": money::format(order.amount_refunded),
                "receipt_date": receipt_date,
                "is_paid_for_receipt": is_paid_for_receipt,
                "printed_date": printed_date,
                "printed_status": printed_status,
                "feedback": order.feedback.as_ref().map(|f| json!({
                    "rating": f.rating,
                    "comment": f.comment,
                })),
            }),
        );
    }

    Ok(view("pages.order-details", base)
        .with_header("cache-control", "private, no-store")
        .into_response())
}

pub async fn change_night(Params(token): Params<String>, request: Request) -> laravel::Result<Redirect> {
    let mut order = find_placed_order(&token).await?;
    order.load(Order::drop).await?;
    let drop = order.drop.clone();

    let form = match request.validate::<ChangeNightInput>().await {
        Ok(form) => form,
        Err(ValidationError::Invalid(errors)) => {
            return Ok(Redirect::to(order.page_path())
                .with_fragment("delivery")
                .with_errors(errors.for_form("night"))
                .with_input(&request));
        }
        Err(ValidationError::Failed(error)) => return Err(error),
    };

    match change_delivery_night(order.clone(), &form.night).await {
        Ok(updated) => {
            let night_text = updated.delivery_night(Some(&drop)).unwrap_or_default();
            Ok(Redirect::to(updated.page_path())
                .with_fragment("delivery")
                .with("order-page.night", format!("Done. We’ll deliver on {night_text}.")))
        }
        Err(err) if err.is::<DomainError>() => {
            let errors = InvalidInput::new().for_form("night").with("night", err.to_string());
            Ok(Redirect::to(order.page_path())
                .with_fragment("delivery")
                .with_errors(errors))
        }
        Err(err) => Err(err),
    }
}

pub async fn resend_email(Params(token): Params<String>) -> laravel::Result<Redirect> {
    let order = find_placed_order(&token).await?;
    let email = order.email.clone().or_abort(404)?;

    let key = format!("order-email:{}", order.id);
    let hint = order.email_hint().unwrap_or_default();

    let message = if rate_limit::attempt(&key, Limit::per(1, 10.minutes())).await?.is_ok() {
        let mail = OrderConfirmation::for_order(order.clone()).await?;
        in_house::to(&email).queue(mail).await?;
        format!("Sent to {hint}. It should arrive in a minute or two.")
    } else {
        format!("We’ve just sent it to {hint}. Give it a few minutes, and check your junk folder.")
    };

    Ok(Redirect::to(order.page_path())
        .with_fragment("email")
        .with("order-page.email", message))
}

pub async fn leave_feedback(Params(token): Params<String>, request: Request) -> laravel::Result<Redirect> {
    let order = find_placed_order(&token).await?;

    let form = match request.validate::<LeaveFeedbackInput>().await {
        Ok(form) => form,
        Err(ValidationError::Invalid(errors)) => {
            return Ok(Redirect::to(order.page_path())
                .with_fragment("feedback")
                .with_errors(errors.for_form("feedback"))
                .with_input(&request));
        }
        Err(ValidationError::Failed(error)) => return Err(error),
    };

    let comment = form.comment.filter(|c| !c.trim().is_empty());

    let (feedback, changed, edited) = match OrderFeedback::first_where(OrderFeedback::order_id.eq(order.id)).await? {
        None => {
            let created = create!(OrderFeedback {
                order_id: order.id,
                rating: form.rating,
                comment,
            })
            .await?;
            (created, true, false)
        }
        Some(mut existing) => {
            let changed = existing.rating != form.rating || existing.comment != comment;
            if changed {
                update!(existing {
                    rating: form.rating,
                    comment,
                })
                .await?;
            }
            (existing, changed, true)
        }
    };

    if changed
        && rate_limit::attempt(
            &format!("order-feedback-email:{}", order.id),
            Limit::per(1, 10.minutes()),
        )
        .await?
        .is_ok()
    {
        let mail = NewFeedbackNotification::new(feedback, order.clone(), edited);
        in_house::to(shop::EMAIL).queue(mail).await?;
    }

    Ok(Redirect::to(order.page_path())
        .with_fragment("feedback")
        .with("order-page.feedback", "Thank you! We read every one."))
}

pub async fn announce_arrival(Params(token): Params<String>) -> laravel::Result<Redirect> {
    let mut order = find_placed_order(&token).await?;
    order.load(Order::drop).await?;

    let phone = shop::PHONE_DISPLAY;
    let pushed = if can_announce_arrival(&order).await? {
        match announce_arrival_action(&order).await {
            Ok(sent_now) => Some(sent_now),
            Err(error) => {
                laravel::report(error);
                None
            }
        }
    } else {
        None
    };

    let message = match pushed {
        Some(true) => format!(
            "Thanks, we know you’re here! Dan or Tahlia will be out in a moment. If no one’s out in 5 minutes, call us on {phone}."
        ),
        Some(false) => format!(
            "We know you’re here, and we’ll be out in a moment. If no one’s out in 5 minutes, call us on {phone}."
        ),
        None => format!("Sorry, we couldn’t pass that on. Call or text us on {phone} and we’ll come out to meet you."),
    };

    Ok(Redirect::to(order.page_path())
        .with_fragment("arrival")
        .with("order-page.arrival", message))
}

async fn also_in_text(order: &Order) -> laravel::Result<Vec<Order>> {
    let (Some(sms_id), Some(email)) = (order.confirmation_sms_message_id, order.email.as_deref()) else {
        return Ok(Vec::new());
    };

    let candidates = Order::query()
        .filter(
            Order::confirmation_sms_message_id.eq(sms_id)
                & Order::id.ne(order.id)
                & Order::status.is_in(Order::placed_statuses().to_vec()),
        )
        .order_by(Order::id)
        .get()
        .await?;

    Ok(candidates
        .into_iter()
        .filter(|other| other.email.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(email)))
        .collect())
}

fn format_melbourne_date(ts: &laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%-d %B %Y"))
        .unwrap_or_else(|_| ts.format("%-d %B %Y"))
}
