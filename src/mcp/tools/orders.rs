use std::collections::BTreeMap;

use laravel::model::Relation;
use laravel::prelude::*;
use laravel::time::civil::Date;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::conversations::{OrderConfirmationTexts, OrderTextsPreview};
use crate::actions::orders::{
    CashAddressInput, RecordCashOrderInput, give_free_items, record_cash, take_back_free_item,
};
use crate::checkout::order_payments::OrderPayments;
use crate::config::services::TwilioConfig;
use crate::mcp::support::{
    ConfirmationTokens, McpAudit, OrderReference, Presenter, destructive_annotations, non_destructive_annotations,
    read_only_annotations, run_audited_change, token_from_context, tool_error, tool_json, tool_route,
};
use crate::models::{DeliveryMethod, Drop, DropItem, Order, OrderItem, OrderStatus};
use crate::sms::quiet_hours::QuietHours;
use crate::support::australian_mobile;
use crate::support::delivery_run::DeliveryRun;
use crate::support::errors::DomainError;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListOrdersInput {
    /// Only orders in this drop.
    pub drop_id: Option<i64>,
    /// Only orders with this status.
    pub status: Option<OrderStatus>,
    /// Name, email, phone digits or order reference.
    pub search: Option<String>,
    /// How many to return, 1 to 100. Defaults to 25.
    pub limit: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct OrderRefInput {
    /// Order reference like FL-7K2QXM.
    pub order: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetOrderInput {
    /// Order reference like FL-01H8X…, its public id, or the numeric id.
    pub order: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryRunFormat {
    Rows,
    Csv,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetDeliveryRunInput {
    /// The drop id.
    pub drop_id: i64,
    /// rows (default) or csv.
    pub format: Option<DeliveryRunFormat>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct OrderLineQtyInput {
    /// A product on the drop, from get-drop.
    pub product_id: i64,
    /// How many.
    pub quantity: i32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RecordCashOrderToolInput {
    /// The drop id.
    pub drop_id: i64,
    /// What to put aside. Leave out the delivery fee; it is added for a delivery.
    pub items: Vec<OrderLineQtyInput>,
    /// Farm pickup or delivery.
    pub delivery_method: DeliveryMethod,
    /// For a delivery: one of the drop’s delivery days, YYYY-MM-DD.
    pub delivery_day: Option<String>,
    /// Who the order is for.
    pub customer_name: String,
    /// Their Australian mobile. Required for a delivery.
    pub phone: Option<String>,
    /// For a delivery: the street address.
    pub street: Option<String>,
    /// For a delivery.
    pub suburb: Option<String>,
    /// For a delivery: four digits.
    pub postcode: Option<String>,
    /// True if the cash has already been handed over. Defaults to false (Cash owed).
    pub paid: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GiveFreeItemsInput {
    /// Order reference like FL-7K2QXM.
    pub order: String,
    /// What to give.
    pub items: Vec<OrderLineQtyInput>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RemoveFreeItemInput {
    /// Order reference like FL-7K2QXM.
    pub order: String,
    /// The free item’s product id, from get-order’s lines.
    pub product_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DropIdInput {
    /// The drop id.
    pub drop_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendOrderTextsInput {
    /// The drop id.
    pub drop_id: i64,
    /// From prepare-order-texts.
    pub confirmation_token: String,
    /// Only if the owner has explicitly agreed to text customers between 8pm and 8am Melbourne.
    pub acknowledge_quiet_hours: Option<bool>,
}

pub fn router<S: Send + Sync + 'static>() -> ToolRouter<S> {
    ToolRouter::new()
        .with_route(tool_route(
            "list-orders",
            "List orders, newest first. Filter by drop, status (pending, processing, paid, fulfilled, expired, failed) or a search on name, email, phone or reference (FL-XXXXXX).",
            read_only_annotations(),
            list_orders,
        ))
        .with_route(tool_route(
            "get-order",
            "One order by its reference (FL-XXXXXX), public id or numeric id, with the customer, delivery details, items, the customer’s order page link, their feedback and Stripe ids. The page_url is the only key to the order, so give it only to that order’s customer (such as in a reply to them), never in a broadcast or to anyone else.",
            read_only_annotations(),
            get_order,
        ))
        .with_route(tool_route(
            "get-delivery-run",
            "The packing and delivery list for a drop: paid orders grouped into deliveries (by day, suburb, postcode) and farm pickups, with what to pack. Set format to csv for the spreadsheet version.",
            read_only_annotations(),
            get_delivery_run,
        ))
        .with_route(tool_route(
            "mark-order-fulfilled",
            "Mark a paid order as fulfilled (delivered or collected). Only paid orders can be fulfilled.",
            non_destructive_annotations(true),
            mark_order_fulfilled,
        ))
        .with_route(tool_route(
            "record-cash-order",
            "Record a cash order the owner is putting aside for family or friends who pay in person. Only when the owner asks; never offer cash to customers. It takes stock from the drop like a website order, at the drop’s prices (the delivery fee is added for a delivery), and can be recorded before the drop opens. It is Cash owed until mark-cash-received, unless paid is true. Nothing is texted or emailed.",
            non_destructive_annotations(false),
            record_cash_order,
        ))
        .with_route(tool_route(
            "mark-cash-received",
            "Mark a Cash owed order as paid, once the owner says the cash has been handed over. Only Cash owed orders change.",
            non_destructive_annotations(true),
            mark_cash_received,
        ))
        .with_route(tool_route(
            "cancel-cash-order",
            "Cancel a Cash owed order the person no longer wants: its stock goes back on sale on the website. Only Cash owed orders can be cancelled.",
            destructive_annotations(true, false),
            cancel_cash_order,
        ))
        .with_route(tool_route(
            "give-free-items",
            "Give a customer something free on their order, like a sample pack at pickup. Only when the owner asks. It comes out of the drop’s stock, so inventory stays right, but what they paid doesn’t change and nothing is texted or emailed. Works on Paid, Fulfilled and Cash owed orders, after the drop has closed too. Undo with remove-free-item.",
            non_destructive_annotations(false),
            give_free_items_tool,
        ))
        .with_route(tool_route(
            "remove-free-item",
            "Take a free item back off an order, when one was given by mistake: its stock goes back on sale. Only free items can come off; what the customer paid for stays.",
            destructive_annotations(false, false),
            remove_free_item,
        ))
        .with_route(tool_route(
            "prepare-order-texts",
            "Step 1 of texting a drop's customers their order confirmation now: one text each with the pickup times or their delivery night, and a link to their order's page (what they ordered, the farm's address and map). Shows, without sending: new texts for orders not yet texted (one per person, covering all their orders), texts already saved and waiting for 8am (paid in quiet hours), whose orders are left out and why (already collected, already texted, no mobile, opted out), and the cost. Paid orders are texted automatically, so this is for orders that haven't been, or to send the waiting ones early. Returns a confirmation_token for send-order-texts. Show the owner the texts and wait for their yes.",
            read_only_annotations(),
            prepare_order_texts,
        ))
        .with_route(tool_route(
            "send-order-texts",
            "Step 2: text the drop's customers their order confirmations now, exactly as prepare-order-texts showed: the new texts and those waiting for 8am. Needs its confirmation_token, and nothing changed since (a new order or a text already sent voids it). Sends real texts straight away and cannot be undone; nobody is ever texted twice about the same order.",
            destructive_annotations(false, true),
            send_order_texts,
        ))
}

fn order_texts_fingerprint(preview: &OrderTextsPreview) -> Value {
    let new_pairs: Vec<(&str, &str)> = preview
        .texts
        .iter()
        .map(|t| (t.phone.as_str(), t.text.as_str()))
        .collect();
    let waiting_ids: Vec<i64> = preview.waiting.iter().map(|w| w.message_id).collect();
    json!({
        "new": new_pairs,
        "waiting": waiting_ids,
    })
}

async fn list_orders(
    _ctx: RequestContext<RoleServer>,
    input: ListOrdersInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let limit = input.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return tool_error("limit must be between 1 and 100.");
    }

    let search = input.search.as_deref().map(str::trim).unwrap_or("");
    if search.chars().count() > 100 {
        return tool_error("search may not be greater than 100 characters.");
    }

    let mut query = Order::query().with((Order::items.with(OrderItem::product), Order::drop));

    if let Some(drop_id) = input.drop_id {
        query = query.filter(Order::drop_id.eq(drop_id));
    }

    if let Some(status) = input.status {
        query = query.filter(Order::status.eq(status));
    }

    if !search.is_empty() {
        let code = if search.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("fl-")) {
            &search[3..]
        } else {
            search
        }
        .trim_start_matches('-')
        .to_ascii_uppercase();
        let digits: String = search.chars().filter(char::is_ascii_digit).collect();

        let mut cond = Order::customer_name.contains(search)
            | Order::email.contains(search)
            | laravel::db::raw!("upper(right(public_id, 6)) = {code}");

        if !digits.is_empty() {
            cond |= Order::phone.contains(&digits);
        }

        query = query.filter(cond);
    }

    let orders = query
        .order_by(Order::id.desc())
        .limit(limit)
        .get()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let mut presented = Vec::with_capacity(orders.len());
    for order in &orders {
        presented.push(
            Presenter::order(order, false)
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        );
    }

    tool_json(&json!({ "orders": presented }))
}

async fn get_order(
    _ctx: RequestContext<RoleServer>,
    input: GetOrderInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let reference = input.order.trim();
    if reference.is_empty() || reference.chars().count() > 60 {
        return tool_error("order is required (max 60 chars).");
    }

    let matches = OrderReference::matches_flexible(reference)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if matches.len() > 1 {
        return tool_error(format!(
            "More than one order matches \"{reference}\". Use the full public id."
        ));
    }

    let Some(order) = matches.into_iter().next() else {
        return tool_error(format!(
            "No order matches \"{reference}\". Use list-orders with a search to find it."
        ));
    };

    let presented = Presenter::order(&order, true)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    tool_json(&presented)
}

async fn get_delivery_run(
    _ctx: RequestContext<RoleServer>,
    input: GetDeliveryRunInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(drop) = Drop::find(input.drop_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!("There is no drop with id {}.", input.drop_id));
    };

    let run = DeliveryRun::for_drop(&drop)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if matches!(input.format, Some(DeliveryRunFormat::Csv)) {
        let csv = run
            .to_csv()
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        return tool_json(&json!({
            "drop": drop.name,
            "csv": csv,
        }));
    }

    let present_row = |order: &Order| {
        json!({
            "order": order.reference(),
            "customer": order.customer_name,
            "phone": order.phone,
            "method": order.delivery_method,
            "day": order.delivery_day.map(|d| d.format("%Y-%m-%d")),
            "address": order.shipping_address,
            "pack": DeliveryRun::items(order),
            "total": Presenter::money(order.total),
            "fulfilled": order.fulfilled_at.is_some(),
        })
    };

    let deliveries: Vec<Value> = run.deliveries.iter().map(present_row).collect();
    let pickups: Vec<Value> = run.pickups.iter().map(present_row).collect();

    tool_json(&json!({
        "drop": drop.name,
        "deliveries": deliveries,
        "pickups": pickups,
    }))
}

async fn mark_order_fulfilled(
    ctx: RequestContext<RoleServer>,
    input: OrderRefInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let matches = OrderReference::matches(input.order.trim())
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if matches.len() != 1 {
        return tool_error(if matches.is_empty() {
            "No order matches that reference."
        } else {
            "More than one order matches; use the full public id."
        });
    }

    let mut order = matches.into_iter().next().expect("checked len == 1");

    if !OrderPayments::mark_fulfilled(&mut order)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    {
        return tool_error(format!(
            "Order {} is {}; only a paid order can be marked fulfilled.",
            order.reference(),
            order.status.label()
        ));
    }

    order
        .refresh()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let token = token_from_context(&ctx);
    McpAudit::record("mark-order-fulfilled", &raw, "done", token.as_ref());

    let presented = Presenter::order(&order, false)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "fulfilled": true,
        "order": presented,
    }))
}

async fn record_cash_order(
    ctx: RequestContext<RoleServer>,
    input: RecordCashOrderToolInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    if input.items.is_empty() || input.items.len() > 30 {
        return tool_error("items must contain between 1 and 30 lines.");
    }
    for line in &input.items {
        if line.quantity < 1 {
            return tool_error("Each item quantity must be at least 1.");
        }
    }
    if input.customer_name.trim().is_empty() || input.customer_name.chars().count() > 255 {
        return tool_error("customer_name is required (max 255 chars).");
    }

    let delivery_day = match input.delivery_day.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw_day) => match raw_day.parse::<Date>() {
            Ok(day) if day.format("%Y-%m-%d") == raw_day => Some(day),
            _ => return tool_error("delivery_day must be YYYY-MM-DD."),
        },
        None => None,
    };

    let Some(mut drop) = Drop::find(input.drop_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    drop.load_missing(Drop::items.with(DropItem::product))
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let actor = token_from_context(&ctx);

    run_audited_change("record-cash-order", &raw, actor.as_ref(), || async {
        let mut quantities = BTreeMap::new();
        for line in &input.items {
            let Some(item) = drop.items.iter().find(|i| i.product_id == line.product_id) else {
                return Err(DomainError::CannotRecordOrder(format!(
                    "Product {} isn’t on {}. Use get-drop to see what it sells.",
                    line.product_id, drop.name
                ))
                .into());
            };
            *quantities.entry(item.id).or_insert(0) += line.quantity;
        }

        let order = record_cash(
            &drop,
            RecordCashOrderInput {
                quantities,
                delivery_method: input.delivery_method,
                delivery_day,
                customer_name: input.customer_name,
                phone: input.phone,
                address: Some(CashAddressInput {
                    line1: input.street,
                    city: input.suburb,
                    postal_code: input.postcode,
                }),
                paid: input.paid.unwrap_or(false),
            },
        )
        .await?;

        Ok(json!({
            "recorded": true,
            "order": Presenter::order(&order, false).await?,
        }))
    })
    .await
}

async fn mark_cash_received(
    ctx: RequestContext<RoleServer>,
    input: OrderRefInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let matches = OrderReference::matches(input.order.trim())
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if matches.len() != 1 {
        return tool_error(if matches.is_empty() {
            "No order matches that reference."
        } else {
            "More than one order matches; use the full public id."
        });
    }

    let mut order = matches.into_iter().next().expect("checked len == 1");

    if !OrderPayments::mark_cash_received(&mut order)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    {
        return tool_error(format!(
            "Order {} is {}; only a Cash owed order can be marked paid.",
            order.reference(),
            order.status.label()
        ));
    }

    order
        .refresh()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let token = token_from_context(&ctx);
    McpAudit::record("mark-cash-received", &raw, "done", token.as_ref());

    let presented = Presenter::order(&order, false)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "paid": true,
        "order": presented,
    }))
}

async fn cancel_cash_order(
    ctx: RequestContext<RoleServer>,
    input: OrderRefInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let matches = OrderReference::matches(input.order.trim())
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if matches.len() != 1 {
        return tool_error(if matches.is_empty() {
            "No order matches that reference."
        } else {
            "More than one order matches; use the full public id."
        });
    }

    let mut order = matches.into_iter().next().expect("checked len == 1");

    if !OrderPayments::cancel_cash_order(&mut order)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    {
        return tool_error(format!(
            "Order {} is {}; only a Cash owed order can be cancelled.",
            order.reference(),
            order.status.label()
        ));
    }

    order
        .refresh()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let token = token_from_context(&ctx);
    McpAudit::record("cancel-cash-order", &raw, "done", token.as_ref());

    let presented = Presenter::order(&order, false)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "cancelled": true,
        "order": presented,
    }))
}

async fn give_free_items_tool(
    ctx: RequestContext<RoleServer>,
    input: GiveFreeItemsInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    if input.items.is_empty() || input.items.len() > 30 {
        return tool_error("items must contain between 1 and 30 lines.");
    }
    for line in &input.items {
        if line.quantity < 1 {
            return tool_error("Each item quantity must be at least 1.");
        }
    }

    let matches = OrderReference::matches(input.order.trim())
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if matches.len() != 1 {
        return tool_error(if matches.is_empty() {
            "No order matches that reference."
        } else {
            "More than one order matches; use the full public id."
        });
    }

    let mut order = matches.into_iter().next().expect("checked len == 1");
    let mut drop = (*order.drop).clone();
    drop.load_missing(Drop::items)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let actor = token_from_context(&ctx);

    run_audited_change("give-free-items", &raw, actor.as_ref(), || async {
        let mut quantities = BTreeMap::new();
        for line in &input.items {
            let Some(item) = drop.items.iter().find(|i| i.product_id == line.product_id) else {
                return Err(DomainError::CannotChangeOrder(format!(
                    "Product {} isn’t on {}. Use get-drop to see what it sells.",
                    line.product_id, drop.name
                ))
                .into());
            };
            *quantities.entry(item.id).or_insert(0) += line.quantity;
        }

        let updated = give_free_items(&mut order, quantities).await?;
        Ok(json!({
            "given": true,
            "order": Presenter::order(&updated, false).await?,
        }))
    })
    .await
}

async fn remove_free_item(
    ctx: RequestContext<RoleServer>,
    input: RemoveFreeItemInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let matches = OrderReference::matches(input.order.trim())
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if matches.len() != 1 {
        return tool_error(if matches.is_empty() {
            "No order matches that reference."
        } else {
            "More than one order matches; use the full public id."
        });
    }

    let mut order = matches.into_iter().next().expect("checked len == 1");
    let Some(line) = order
        .items
        .iter()
        .rfind(|line| line.free && line.product_id == input.product_id)
        .cloned()
    else {
        return tool_error(format!(
            "Order {} has no free item with product id {}. Use get-order to see its lines.",
            order.reference(),
            input.product_id
        ));
    };

    let actor = token_from_context(&ctx);

    run_audited_change("remove-free-item", &raw, actor.as_ref(), || async {
        take_back_free_item(&line).await?;
        order.refresh().await?;
        order.load((Order::items.with(OrderItem::product), Order::drop)).await?;

        Ok(json!({
            "removed": true,
            "order": Presenter::order(&order, false).await?,
        }))
    })
    .await
}

async fn prepare_order_texts(
    ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(drop) = Drop::find(input.drop_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let preview = OrderConfirmationTexts::preview(&drop)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let segments: usize = preview.texts.iter().map(|t| t.segments).sum::<usize>()
        + preview.waiting.iter().map(|w| w.segments).sum::<usize>();
    let segment_cost = laravel::config().section::<TwilioConfig>().segment_cost_cents;
    let quiet_hours = QuietHours::contains(laravel::now().timestamp());
    let anything = !preview.texts.is_empty() || !preview.waiting.is_empty();

    let actor = token_from_context(&ctx);
    let confirmation_token = if anything {
        Some(
            ConfirmationTokens::issue(
                "send-order-texts",
                &format!("order-texts:{}", drop.id),
                &order_texts_fingerprint(&preview),
                actor.as_ref(),
            )
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        )
    } else {
        None
    };

    let texts: Vec<Value> = preview
        .texts
        .iter()
        .map(|t| {
            json!({
                "to": australian_mobile::readable(&t.phone),
                "name": t.name,
                "orders": t.orders,
                "text": t.text,
                "texts": t.segments,
            })
        })
        .collect();

    let waiting: Vec<Value> = preview
        .waiting
        .iter()
        .map(|w| {
            json!({
                "to": australian_mobile::readable(&w.phone),
                "name": w.name,
                "orders": w.orders,
                "text": w.text,
                "texts": w.segments,
            })
        })
        .collect();

    let next = if !anything {
        "Nobody is waiting for an order text.".to_owned()
    } else if quiet_hours {
        "Show the owner every text and the skipped orders, and call send-order-texts with the confirmation_token once they say yes, with acknowledge_quiet_hours only if they agreed to text now.".to_owned()
    } else {
        "Show the owner every text and the skipped orders, and call send-order-texts with the confirmation_token once they say yes.".to_owned()
    };

    tool_json(&json!({
        "people": preview.texts.len() + preview.waiting.len(),
        "texts_in_total": segments,
        "estimated_cost": Presenter::money((segments as i32).saturating_mul(segment_cost)),
        "warnings": if quiet_hours {
            vec!["It is quiet hours (8pm to 8am Melbourne). Only send now if the owner has agreed to text customers at this hour."]
        } else {
            Vec::new()
        },
        "texts": texts,
        "waiting_for_8am": waiting,
        "skipped": preview.skipped,
        "confirmation_token": confirmation_token,
        "next": next,
    }))
}

async fn send_order_texts(
    ctx: RequestContext<RoleServer>,
    input: SendOrderTextsInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(drop) = Drop::find(input.drop_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    if QuietHours::contains(laravel::now().timestamp()) && !input.acknowledge_quiet_hours.unwrap_or(false) {
        return tool_error(
            "It is quiet hours (8pm to 8am Melbourne). Send only if the owner has agreed to text customers now, with acknowledge_quiet_hours.",
        );
    }

    let preview = OrderConfirmationTexts::preview(&drop)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let actor = token_from_context(&ctx);

    let confirmed = ConfirmationTokens::consume(
        input.confirmation_token.trim(),
        "send-order-texts",
        &format!("order-texts:{}", drop.id),
        &order_texts_fingerprint(&preview),
        actor.as_ref(),
    )
    .await
    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if !confirmed {
        return tool_error(
            "That confirmation_token is not valid for these texts (used, expired, or the orders changed since). Call prepare-order-texts again and show the owner the texts.",
        );
    }

    let people = OrderConfirmationTexts::send_now(&drop)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    McpAudit::record("send-order-texts", &raw, &format!("queued {people}"), actor.as_ref());

    tool_json(&json!({
        "queued": people,
        "next": "The texts are going out now, one by one. A customer who replies shows up in list-conversations.",
    }))
}
