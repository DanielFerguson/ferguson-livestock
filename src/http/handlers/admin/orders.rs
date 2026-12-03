use std::collections::{BTreeMap, HashMap};

use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::task;
use laravel::time::civil::Date;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use crate::actions::orders::{CashAddressInput, RecordCashOrderInput, record_cash};
use crate::models::{
    DeliveryMethod, Drop, DropItem, Order, OrderFeedback, OrderItem, OrderStatus, Product, ProductType,
};
use crate::stock::sales::DropSales;
use crate::support::australian_mobile;
use crate::support::customer_orders::CustomerOrders;
use crate::support::delivery_run::DeliveryRun;
use crate::support::errors::DomainError;
use crate::support::{melbourne, money};

#[laravel::query]
pub struct OrderFilters {
    #[default = "all".to_string()]
    pub tab: String,
    #[default]
    pub search: String,
    pub drop_id: Option<i64>,
    pub delivery_method: Option<DeliveryMethod>,
    pub delivery_day: Option<String>,
}

#[laravel::input]
pub struct CashOrderLineInput {
    pub drop_item_id: i64,
    pub quantity: i32,
}

#[laravel::input]
#[validate(authenticated)]
pub struct CreateCashOrderRequest {
    #[validate(required)]
    pub drop_id: i64,
    #[validate(required)]
    pub items: Vec<CashOrderLineInput>,
    #[validate(required)]
    pub delivery_method: DeliveryMethod,
    pub delivery_day: Option<String>,
    #[validate(required, max_length(255))]
    pub customer_name: String,
    pub phone: Option<String>,
    pub street: Option<String>,
    pub suburb: Option<String>,
    pub postcode: Option<String>,
    #[serde(default)]
    pub paid: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderRow {
    pub id: i64,
    pub reference: String,
    pub created_at: String,
    pub status: OrderStatus,
    pub status_label: String,
    pub status_color: String,
    pub customer_name: Option<String>,
    pub customer_note: Option<String>,
    pub delivery_summary: String,
    pub suburb: Option<String>,
    pub total_cents: i32,
    pub total_formatted: String,
    pub refunded_formatted: Option<String>,
    pub can_fulfill: bool,
    pub is_cash_owed: bool,
}

pub async fn index(Query(filters): Query<OrderFilters>) -> laravel::Result<Page> {
    let active_tab = match filters.tab.as_str() {
        "to-pick-up" | "to-deliver" | "fulfilled" | "cash-owed" | "not-paid" | "all" => filters.tab.as_str(),
        _ => "all",
    };

    let mut query = Order::query().with(Order::drop);

    match active_tab {
        "to-pick-up" => {
            query = query.filter(
                Order::status.is_in(OrderStatus::TO_FULFIL) & Order::delivery_method.eq(DeliveryMethod::Pickup),
            );
        }
        "to-deliver" => {
            query = query.filter(
                Order::status.is_in(OrderStatus::TO_FULFIL) & Order::delivery_method.eq(DeliveryMethod::Delivery),
            );
        }
        "fulfilled" => {
            query = query.filter(Order::status.eq(OrderStatus::Fulfilled));
        }
        "cash-owed" => {
            query = query.filter(Order::status.eq(OrderStatus::CashOwed));
        }
        "not-paid" => {
            query = query.filter(Order::status.is_in(OrderStatus::NOT_PAID));
        }
        _ => {
            query = query.filter(Order::status.is_in(OrderStatus::PLACED));
        }
    }

    if let Some(drop_id) = filters.drop_id {
        query = query.filter(Order::drop_id.eq(drop_id));
    }

    if let Some(method) = filters.delivery_method {
        query = query.filter(Order::delivery_method.eq(method));
    }

    if let Some(ref day_str) = filters.delivery_day
        && let Ok(day) = day_str.parse::<Date>()
    {
        query = query.filter(Order::delivery_day.eq(day));
    }

    let search = filters.search.trim().to_owned();
    if !search.is_empty() {
        let ref_needle = search.to_uppercase().replace("FL-", "").to_lowercase();
        let phone_digits = australian_mobile::search_digits(&search);
        if let Some(digits) = phone_digits {
            query = query.filter(
                Order::customer_name.contains(&search)
                    | Order::email.contains(&search)
                    | Order::phone.contains(&digits)
                    | laravel::db::raw!("strpos(lower(public_id), {ref_needle}) > 0"),
            );
        } else {
            query = query.filter(
                Order::customer_name.contains(&search)
                    | Order::email.contains(&search)
                    | laravel::db::raw!("strpos(lower(public_id), {ref_needle}) > 0"),
            );
        }
    }

    if active_tab == "to-deliver" {
        query = query
            .order_by(Order::delivery_day.asc())
            .order_by(Order::created_at.desc())
            .order_by(Order::id.desc());
    } else {
        query = query.order_by(Order::created_at.desc()).order_by(Order::id.desc());
    }

    let (
        paginator,
        to_pick_up_count,
        to_deliver_count,
        cash_owed_count,
        recent_drops,
        featured_drop,
        raw_delivery_days,
    ) = task::try_join!(
        query.paginate(25),
        Order::query()
            .filter(Order::status.is_in(OrderStatus::TO_FULFIL) & Order::delivery_method.eq(DeliveryMethod::Pickup))
            .count(),
        Order::query()
            .filter(Order::status.is_in(OrderStatus::TO_FULFIL) & Order::delivery_method.eq(DeliveryMethod::Delivery))
            .count(),
        Order::query().filter(Order::status.eq(OrderStatus::CashOwed)).count(),
        Drop::query().order_by(Drop::opens_at.desc()).limit(12).get(),
        Drop::featured(),
        Order::query()
            .filter(Order::delivery_day.is_not_null())
            .order_by(Order::delivery_day.desc())
            .limit(20)
            .pluck(Order::delivery_day),
    )?;

    let paginator = paginator.with_query_string();

    let mut customer_groups: HashMap<i64, CustomerOrders> = HashMap::new();
    for order in paginator.items() {
        if order.status.is_placed() && !customer_groups.contains_key(&order.drop_id) {
            customer_groups.insert(order.drop_id, CustomerOrders::on_drop(order.drop_id).await?);
        }
    }

    let orders = paginator.map(|order| {
        let orders_on_drop = if order.status.is_placed() {
            customer_groups
                .get(&order.drop_id)
                .map(|g| g.of(&order).len())
                .unwrap_or(1)
        } else {
            1
        };

        let suburb = order.shipping_address.as_ref().and_then(|a| a.city.clone());
        let mut note_parts = Vec::new();
        if orders_on_drop > 1 {
            note_parts.push(format!("{orders_on_drop} orders"));
        }
        if let Some(night) = order.delivery_night_short() {
            note_parts.push(night);
        }
        if order.delivery_method == DeliveryMethod::Delivery
            && let Some(ref city) = suburb
            && !city.is_empty()
        {
            note_parts.push(city.clone());
        }

        OrderRow {
            id: order.id,
            reference: order.reference(),
            created_at: melbourne::datetime(order.created_at),
            status: order.status,
            status_label: order.status.label().to_owned(),
            status_color: order.status.color().to_owned(),
            customer_name: order.customer_name.clone(),
            customer_note: (!note_parts.is_empty()).then(|| note_parts.join(" · ")),
            delivery_summary: order.delivery_summary(),
            suburb,
            total_cents: order.total,
            total_formatted: money::format(order.total),
            refunded_formatted: (order.amount_refunded > 0).then(|| money::format(order.amount_refunded)),
            can_fulfill: OrderStatus::TO_FULFIL.contains(&order.status),
            is_cash_owed: order.status == OrderStatus::CashOwed,
        }
    });

    let drops: Vec<serde_json::Value> = recent_drops
        .into_iter()
        .map(|d| json!({ "id": d.id, "name": d.name }))
        .collect();

    let featured_drop_id = featured_drop.map(|d| d.id);

    let delivery_days: Vec<serde_json::Value> = raw_delivery_days
        .into_iter()
        .flatten()
        .fold(Vec::<Date>::new(), |mut acc, d| {
            if !acc.contains(&d) {
                acc.push(d);
            }
            acc
        })
        .into_iter()
        .map(|d| {
            json!({
                "value": d.format("%Y-%m-%d"),
                "label": d.format("%a %-d %b %Y"),
            })
        })
        .collect();

    Ok(inertia::render(
        "admin/Orders/Index",
        props! {
            orders => orders,
            tabs => json!({
                "active": active_tab,
                "counts": {
                    "toPickUp": to_pick_up_count,
                    "toDeliver": to_deliver_count,
                    "cashOwed": cash_owed_count,
                },
            }),
            drops => drops,
            featuredDropId => featured_drop_id,
            deliveryDays => delivery_days,
            filters => json!({
                "tab": active_tab,
                "search": search,
                "dropId": filters.drop_id,
                "deliveryMethod": filters.delivery_method,
                "deliveryDay": filters.delivery_day,
            }),
        },
    ))
}

pub async fn create() -> laravel::Result<Page> {
    let all_drops = Drop::query()
        .with(Drop::items.with(DropItem::product.with(Product::bundle)))
        .order_by(Drop::opens_at.desc())
        .limit(12)
        .get()
        .await?;

    let mut open_drops = Vec::new();
    for drop in all_drops {
        if !drop.has_ended().await? {
            let mut items: Vec<serde_json::Value> = drop
                .items
                .iter()
                .filter(|item| item.product.product_type != ProductType::Delivery)
                .map(|item| {
                    let left = DropSales::left(&drop, item);
                    json!({
                        "id": item.id,
                        "productName": item.product.name,
                        "priceCents": item.price,
                        "priceFormatted": money::format(item.price),
                        "left": left,
                        "label": format!("{} · {} · {} left", item.product.name, money::format(item.price), left),
                        "sort": item.product.sort,
                    })
                })
                .collect();
            items.sort_by_key(|v| v.get("sort").and_then(|s| s.as_i64()).unwrap_or(0));

            let delivery_fee_cents = drop
                .items
                .iter()
                .find(|item| item.product.product_type == ProductType::Delivery)
                .map(|item| item.price)
                .unwrap_or(0);

            let delivery_days: Vec<serde_json::Value> = drop
                .delivery_day_choices()
                .into_iter()
                .map(|(value, label)| json!({ "value": value, "label": label }))
                .collect();

            open_drops.push(json!({
                "id": drop.id,
                "name": drop.name,
                "items": items,
                "deliveryFeeCents": delivery_fee_cents,
                "deliveryDays": delivery_days,
            }));
        }
    }

    let featured_id = Drop::featured().await?.map(|d| d.id);
    let default_drop_id = featured_id
        .filter(|id| {
            open_drops
                .iter()
                .any(|d| d.get("id").and_then(|v| v.as_i64()) == Some(*id))
        })
        .or_else(|| open_drops.first().and_then(|d| d.get("id").and_then(|v| v.as_i64())));

    Ok(inertia::render(
        "admin/Orders/CreateCash",
        props! {
            drops => open_drops,
            defaultDropId => default_drop_id,
        },
    ))
}

pub async fn store(Valid(input): Valid<CreateCashOrderRequest>) -> laravel::Result<Redirect> {
    let drop = Drop::find_or_fail(input.drop_id).await?;

    let mut quantities = BTreeMap::new();
    for line in &input.items {
        if line.quantity > 0 {
            *quantities.entry(line.drop_item_id).or_insert(0) += line.quantity;
        }
    }

    let delivery_day = match input.delivery_day.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => match raw.parse::<Date>() {
            Ok(day) => Some(day),
            Err(_) => invalid!(delivery_day => "Choose a valid delivery day."),
        },
        None => None,
    };

    let address = if input.delivery_method == DeliveryMethod::Delivery {
        Some(CashAddressInput {
            line1: input.street.clone(),
            city: input.suburb.clone(),
            postal_code: input.postcode.clone(),
        })
    } else {
        None
    };

    let order = match record_cash(
        &drop,
        RecordCashOrderInput {
            quantities,
            delivery_method: input.delivery_method,
            delivery_day,
            customer_name: input.customer_name.clone(),
            phone: input.phone.clone(),
            address,
            paid: input.paid,
        },
    )
    .await
    {
        Ok(order) => order,
        Err(err) => {
            if let Some(DomainError::CannotRecordOrder(message)) = err.downcast_ref::<DomainError>() {
                invalid!(customer_name => message.clone());
            }
            return Err(err);
        }
    };

    inertia::flash("toast", format!("Recorded cash order {}", order.reference()))?;

    Ok(redirect!(show, &order))
}

pub async fn show(mut order: Order) -> laravel::Result<Page> {
    order
        .load((
            Order::drop.with(Drop::items.with(DropItem::product.with(Product::bundle))),
            Order::items.with(OrderItem::product),
            Order::feedback,
        ))
        .await?;

    let grouped = CustomerOrders::on_drop(order.drop_id).await?;
    let mut customer_orders = grouped.of(&order);
    if !customer_orders.iter().any(|o| o.id == order.id) {
        customer_orders = vec![order.clone()];
    }

    let mut customer_orders_prop = Vec::with_capacity(customer_orders.len());
    let mut hand_over_choices = Vec::new();
    let mut to_hand_over_ids = Vec::new();

    for mut co in customer_orders {
        co.load_missing(Order::items.with(OrderItem::product)).await?;

        let mut note_parts = Vec::new();
        if co.id == order.id {
            note_parts.push("This one".to_owned());
        }
        if co.status == OrderStatus::CashOwed {
            note_parts.push(format!("Collect {} cash", money::format(co.total)));
        }
        if co.status == OrderStatus::Fulfilled
            && let Some(day) = co.fulfilled_day()
        {
            note_parts.push(day);
        }
        if co.delivery_summary() != order.delivery_summary() {
            note_parts.push(co.delivery_summary());
        }

        let items: Vec<serde_json::Value> = co
            .items
            .iter()
            .filter(|item| item.product.product_type != ProductType::Delivery)
            .map(|item| {
                json!({
                    "id": item.id,
                    "line": format!("{} × {}", item.quantity, item.product.name),
                    "free": item.free,
                })
            })
            .collect();

        customer_orders_prop.push(json!({
            "id": co.id,
            "reference": co.reference(),
            "status": co.status,
            "statusLabel": co.status.label(),
            "statusColor": co.status.color(),
            "note": (!note_parts.is_empty()).then(|| note_parts.join(" · ")),
            "items": items,
        }));

        if OrderStatus::TO_FULFIL.contains(&co.status) {
            to_hand_over_ids.push(co.id);
        }

        let status_note = match co.status {
            OrderStatus::CashOwed => Some(format!("collect {} cash", money::format(co.total))),
            OrderStatus::Fulfilled => Some(
                format!("already handed over {}", co.fulfilled_day().unwrap_or_default())
                    .trim()
                    .to_owned(),
            ),
            OrderStatus::Processing => Some("payment still clearing".to_owned()),
            _ => None,
        };
        let mut hand_over_parts = vec![co.reference()];
        if let Some(sn) = status_note {
            hand_over_parts.push(sn);
        }
        if co.delivery_summary() != order.delivery_summary() {
            hand_over_parts.push(co.delivery_summary());
        }

        let items_summary = DeliveryRun::items(&co);
        hand_over_choices.push(json!({
            "id": co.id,
            "label": hand_over_parts.join(" · "),
            "description": items_summary,
            "canHandOver": OrderStatus::TO_FULFIL.contains(&co.status),
        }));
    }

    let can_one_tap_fulfill =
        to_hand_over_ids.len() == 1 && to_hand_over_ids[0] == order.id && order.status == OrderStatus::Paid;

    let mut free_item_options: Vec<serde_json::Value> = order
        .drop
        .items
        .iter()
        .filter(|item| item.product.product_type != ProductType::Delivery)
        .map(|item| {
            let left = DropSales::left(&order.drop, item);
            json!({
                "id": item.id,
                "label": format!("{} · {} left", item.product.name, left),
                "sort": item.product.sort,
            })
        })
        .collect();
    free_item_options.sort_by_key(|v| v.get("sort").and_then(|s| s.as_i64()).unwrap_or(0));

    let free_lines: Vec<serde_json::Value> = order
        .items
        .iter()
        .filter(|line| line.free)
        .map(|line| {
            json!({
                "id": line.id,
                "label": format!("{} × {}", line.quantity, line.product.name),
            })
        })
        .collect();

    let can_take_free = crate::actions::orders::can_take_free_items(&order);
    let can_remove_free = order.released_at.is_none() && !free_lines.is_empty();

    let subheading = {
        let status_part = if order.status == OrderStatus::CashOwed {
            format!("{}, collect {}", order.status.label(), money::format(order.total))
        } else {
            order.status.label().to_owned()
        };
        let mut parts = vec![status_part];
        if let Some(ref name) = order.customer_name
            && !name.is_empty()
        {
            parts.push(name.clone());
        }
        parts.push(order.delivery_summary());
        parts.join(" · ")
    };

    let address_formatted = order.shipping_address.as_ref().map(|addr| {
        let city_post = format!(
            "{} {}",
            addr.city.as_deref().unwrap_or(""),
            addr.postal_code.as_deref().unwrap_or("")
        )
        .trim()
        .to_owned();
        [
            addr.line1.as_deref(),
            addr.line2.as_deref(),
            (!city_post.is_empty()).then_some(city_post.as_str()),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
    });

    let feedback_prop = order.feedback.as_ref().map(|fb: &OrderFeedback| {
        json!({
            "stars": fb.stars(),
            "rating": fb.rating,
            "comment": fb.comment,
            "updatedAt": melbourne::datetime(fb.updated_at),
        })
    });

    let items_heading = if customer_orders_prop.len() == 1 {
        "Items".to_owned()
    } else {
        let who = order.first_name().unwrap_or("this customer");
        format!("Everything for {who} · {} orders", customer_orders_prop.len())
    };

    Ok(inertia::render(
        "admin/Orders/Show",
        props! {
            order => json!({
                "id": order.id,
                "reference": order.reference(),
                "subheading": subheading,
                "status": order.status,
                "statusLabel": order.status.label(),
                "statusColor": order.status.color(),
                "paymentMethod": order.payment_method,
                "paymentLabel": order.payment_method.label(),
                "dropId": order.drop_id,
                "dropName": order.drop.name,
                "createdAt": melbourne::datetime(order.created_at),
                "paidAt": order.paid_at.map(melbourne::datetime),
                "fulfilledAt": order.fulfilled_at.map(melbourne::datetime),
                "totalCents": order.total,
                "totalFormatted": money::format(order.total),
                "amountRefundedCents": order.amount_refunded,
                "amountRefundedFormatted": (order.amount_refunded > 0).then(|| money::format(order.amount_refunded)),
                "pageUrl": order.page_url(),
                "customerName": order.customer_name,
                "firstName": order.first_name(),
                "email": order.email,
                "phone": order.phone,
                "phoneReadable": order.phone.as_deref().map(australian_mobile::readable),
                "deliveryMethod": order.delivery_method,
                "deliveryLabel": order.delivery_method.label(),
                "deliveryDayFormatted": order.delivery_day.map(|d| d.format("%A %-d %B")),
                "addressFormatted": address_formatted,
                "stripePaymentIntentId": order.stripe_payment_intent_id,
                "stripeCheckoutSessionId": order.stripe_checkout_session_id,
                "isCashOwed": order.status == OrderStatus::CashOwed,
                "canTakeFreeItems": can_take_free,
                "canRemoveFreeItem": can_remove_free,
            }),
            itemsHeading => items_heading,
            customerOrders => customer_orders_prop,
            handOver => json!({
                "canHandOver": !to_hand_over_ids.is_empty(),
                "canOneTap": can_one_tap_fulfill,
                "defaultOrderIds": to_hand_over_ids,
                "choices": hand_over_choices,
            }),
            freeItemOptions => free_item_options,
            freeLines => free_lines,
            feedback => feedback_prop,
        },
    ))
}
