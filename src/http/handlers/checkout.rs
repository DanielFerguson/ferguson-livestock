use std::collections::BTreeMap;

use laravel::http::{Redirect, Request, Response, StatusCode};
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::view::view;
use serde_json::json;

use crate::checkout::order_payments::OrderPayments;
use crate::checkout::start::{CheckoutRequest, StartCheckout};
use crate::http::handlers::pages;
use crate::models::{DeliveryMethod, Drop, DropItem, Order, OrderItem, OrderStatus, ProductType};
use crate::services::PaymentGateway;
use crate::stock::ledger::StockLedger;
use crate::support::ad_campaign::AdCampaign;
use crate::support::errors::DomainError;
use crate::support::meta::MetaVisitor;
use crate::support::money;

const CANCELLED_NOTICE: &str = "Your order was cancelled and nothing was charged.";

#[laravel::input]
#[validate(anyone)]
pub struct CheckoutInput {
    pub drop_id: i64,
    #[serde(default, rename = "box")]
    pub box_id: Option<String>,
    #[serde(default)]
    pub extras: BTreeMap<String, i32>,
    #[serde(default)]
    pub quantities: BTreeMap<String, i32>,
    #[serde(default)]
    pub delivery_method: Option<String>,
    #[serde(default)]
    pub delivery_day: Option<String>,
    #[serde(default)]
    pub either_night: bool,
    #[serde(default)]
    pub early_access_token: Option<String>,
    #[serde(default, rename = "cf-turnstile-response", alias = "turnstile_token")]
    pub turnstile_token: Option<String>,
}

#[laravel::query]
struct SessionQuery {
    session_id: Option<String>,
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let input: CheckoutInput = request.json()?;

    let delivery_method = match input.delivery_method.as_deref() {
        Some("delivery") => DeliveryMethod::Delivery,
        Some("pickup") => DeliveryMethod::Pickup,
        _ => {
            return Ok(json_problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Choose delivery or farm pickup.",
            ));
        }
    };

    let quantities = parse_quantities(&input);
    let chosen_day = input
        .delivery_day
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "either")
        .and_then(|s| s.parse::<Date>().ok());
    let either_night = input.either_night || input.delivery_day.as_deref() == Some("either");

    let session_id = request.session()?.id().to_owned();
    let ip = request.ip().to_string();
    let visitor = Some(MetaVisitor::from_request(&request));
    let campaign = request
        .cookie(AdCampaign::COOKIE)
        .as_deref()
        .and_then(AdCampaign::from_cookie_value);

    let checkout_request = CheckoutRequest {
        drop_id: input.drop_id,
        quantities: quantities.clone(),
        delivery_method,
        delivery_day: chosen_day,
        session_id,
        ip,
        bot_check_token: input.turnstile_token.clone().unwrap_or_default(),
        early_access_token: input.early_access_token.clone(),
        visitor,
        campaign,
        either_night,
    };

    match StartCheckout::run(checkout_request).await {
        Ok(redirect_url) => Ok(Json(json!({ "redirect_url": redirect_url })).into_response()),
        Err(error) => map_checkout_error(error, &input, &quantities).await,
    }
}

pub async fn cancel(request: Request) -> laravel::Result<Redirect> {
    let query: SessionQuery = request.query().await?;
    let session_id = query.session_id.as_deref().unwrap_or("");

    let Some(mut order) = find_order_by_session(session_id).await? else {
        return Ok(Redirect::to("/order"));
    };

    if order.status != OrderStatus::Pending {
        return if matches!(order.status, OrderStatus::Expired | OrderStatus::Failed) {
            Ok(back_to_order_page(&order)
                .await?
                .with("checkout.notice", CANCELLED_NOTICE))
        } else {
            Ok(Redirect::to(format!("/order-confirmed?session_id={session_id}")))
        };
    }

    let gateway = laravel::resolve::<dyn PaymentGateway>().await?;
    let session = match gateway.expire_checkout_session(session_id).await {
        Ok(session) => session,
        Err(err)
            if matches!(
                err.downcast_ref::<DomainError>(),
                Some(DomainError::PaymentProviderUnavailable(_))
            ) =>
        {
            return back_to_order_page(&order).await;
        }
        Err(err) => return Err(err),
    };

    OrderPayments::apply(&mut order, &session).await?;

    if session.is_paid() || session.is_awaiting_payment() {
        return Ok(Redirect::to(format!("/order-confirmed?session_id={session_id}")));
    }

    Ok(back_to_order_page(&order)
        .await?
        .with("checkout.notice", CANCELLED_NOTICE))
}

pub async fn confirmed(request: Request) -> laravel::Result<Response> {
    let query: SessionQuery = request.query().await?;
    let session_id = query.session_id.as_deref().unwrap_or("");

    let Some(mut order) = find_order_by_session(session_id).await? else {
        return Ok(Redirect::to("/order").into_response());
    };

    if order.status == OrderStatus::Pending {
        let gateway = laravel::resolve::<dyn PaymentGateway>().await?;
        match gateway.retrieve_checkout_session(session_id).await {
            Ok(session) => {
                OrderPayments::apply(&mut order, &session).await?;
            }
            Err(err)
                if matches!(
                    err.downcast_ref::<DomainError>(),
                    Some(DomainError::PaymentProviderUnavailable(_))
                ) => {}
            Err(err) => return Err(err),
        }
    }

    if matches!(order.status, OrderStatus::Expired | OrderStatus::Failed) {
        return Ok(Redirect::to("/order").into_response());
    }

    if !laravel::view::exists("pages.order-confirmed") {
        return Ok(Redirect::to("/order").into_response());
    }

    order
        .load_missing((Order::drop, Order::items.with(OrderItem::product)))
        .await?;

    let first_name = order.first_name().unwrap_or("friend").to_owned();
    let has_box = order
        .items
        .iter()
        .any(|item| item.product.product_type == ProductType::Box);

    let (heading, subheading) = match order.status {
        OrderStatus::Pending => (
            format!("Thanks, {first_name}!"),
            "We’re confirming your payment".to_owned(),
        ),
        OrderStatus::Processing => (
            format!("Thanks, {first_name}!"),
            "Your payment is on its way".to_owned(),
        ),
        _ => (
            format!("Order confirmed, {first_name}!"),
            if has_box {
                "Your beef box is being prepared".to_owned()
            } else {
                "Your order is being prepared".to_owned()
            },
        ),
    };

    let items: Vec<serde_json::Value> = order
        .items
        .iter()
        .map(|item| {
            json!({
                "name": item.product.name,
                "quantity": item.quantity,
                "line_total_formatted": money::format(item.line_total()),
            })
        })
        .collect();

    let order_data = json!({
        "reference": order.reference(),
        "status": order.status,
        "is_pending": order.status == OrderStatus::Pending,
        "is_processing": order.status == OrderStatus::Processing,
        "is_delivery": order.delivery_method == DeliveryMethod::Delivery,
        "email": order.email,
        "delivery_night": order.delivery_night(Some(&*order.drop)),
        "pickup_times": order.drop.pickup_times(),
        "items": items,
        "total_formatted": money::format(order.total),
    });

    let mut base = pages::base_layout_data(&request, &["source-sans", "cormorant", "caveat"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!("Order Confirmed | Ferguson Livestock"));
        obj.insert(
            "page_description".to_owned(),
            json!("Thanks for your order from Ferguson Livestock."),
        );
        obj.insert("page_robots".to_owned(), json!("noindex, follow"));
        obj.insert("ad_tracking".to_owned(), json!(false));
        obj.insert("meta_pixel_id".to_owned(), serde_json::Value::Null);
        obj.insert("meta_events".to_owned(), json!([]));
        obj.insert("first_name".to_owned(), json!(first_name));
        obj.insert("heading".to_owned(), json!(heading));
        obj.insert("subheading".to_owned(), json!(subheading));
        obj.insert("order".to_owned(), order_data);
    }

    Ok(view("pages.order-confirmed", base).into_response())
}

fn parse_quantities(input: &CheckoutInput) -> BTreeMap<i64, i32> {
    let mut quantities = BTreeMap::new();

    for (raw_id, &qty) in &input.quantities {
        if qty > 0
            && let Ok(id) = raw_id.parse::<i64>()
        {
            quantities.insert(id, qty);
        }
    }

    for (raw_id, &qty) in &input.extras {
        if qty > 0
            && let Ok(id) = raw_id.parse::<i64>()
        {
            quantities.insert(id, qty);
        }
    }

    if let Some(raw_box) = input.box_id.as_deref()
        && let Ok(box_id) = raw_box.parse::<i64>()
    {
        quantities.insert(box_id, 1);
    }

    quantities
}

async fn map_checkout_error(
    error: laravel::Error,
    input: &CheckoutInput,
    quantities: &BTreeMap<i64, i32>,
) -> laravel::Result<Response> {
    match error.downcast_ref::<DomainError>() {
        Some(DomainError::InsufficientStock { .. }) => {
            let drop = Drop::query()
                .filter(Drop::id.eq(input.drop_id))
                .with(Drop::items.with(DropItem::product))
                .first_or_fail()
                .await?;
            let cut = StockLedger::fit(&drop, quantities).await?;
            let mut notices = Vec::new();

            for (&drop_item_id, &left) in &cut {
                let name = drop
                    .items
                    .iter()
                    .find(|item| item.id == drop_item_id)
                    .map(|item| item.product.name.as_str())
                    .unwrap_or("item");

                if input.box_id.as_deref() == Some(&drop_item_id.to_string()) {
                    notices.push(format!("The {name} just sold out, so we’ve taken it off your order."));
                    continue;
                }

                if left > 0 {
                    notices.push(format!(
                        "There are only {left} of the {name} left, so we’ve changed your order to {left}."
                    ));
                } else {
                    notices.push(format!("The {name} just sold out, so we’ve taken it off your order."));
                }
            }

            let problem = if cut.is_empty() {
                Some("Something in your order just sold out. Please check it and try again.".to_owned())
            } else {
                None
            };

            Ok(Json(json!({
                "notices": notices,
                "problem": problem,
                "cut": cut,
            }))
            .with_status(StatusCode::CONFLICT)
            .into_response())
        }
        Some(DomainError::FailedBotCheck | DomainError::InvalidCheckout(_) | DomainError::DropNotOpen) => {
            Ok(json_problem(StatusCode::UNPROCESSABLE_ENTITY, &error.to_string()))
        }
        Some(DomainError::TooManyCheckoutAttempts { .. }) => {
            Ok(json_problem(StatusCode::TOO_MANY_REQUESTS, &error.to_string()))
        }
        Some(DomainError::CheckoutBusy) => Ok(json_problem(StatusCode::SERVICE_UNAVAILABLE, &error.to_string())),
        Some(DomainError::PaymentProviderUnavailable(_)) => Ok(json_problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "We couldn’t reach our payment provider, so your order wasn’t placed. Please try again in a minute.",
        )),
        _ => Err(error),
    }
}

fn json_problem(status: StatusCode, problem: &str) -> Response {
    Json(json!({ "problem": problem })).with_status(status).into_response()
}

async fn find_order_by_session(session_id: &str) -> laravel::Result<Option<Order>> {
    if !is_valid_session_id(session_id) {
        return Ok(None);
    }

    Order::first_where(Order::stripe_checkout_session_id.eq(session_id)).await
}

fn is_valid_session_id(session_id: &str) -> bool {
    let Some(rest) = session_id.strip_prefix("cs_") else {
        return false;
    };

    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

async fn back_to_order_page(order: &Order) -> laravel::Result<Redirect> {
    let drop = Drop::query()
        .filter(Drop::id.eq(order.drop_id))
        .with(Drop::items)
        .first()
        .await?;

    if let Some(drop) = drop
        && order.via_early_access
        && drop.accepts_early_orders().await?
        && let Some(token) = drop.early_access_token
    {
        return Ok(Redirect::to(format!("/early/{token}")));
    }

    Ok(Redirect::to("/order"))
}
