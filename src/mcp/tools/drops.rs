use std::collections::HashSet;

use laravel::db;
use laravel::model::Relation;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::CallToolResult;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, schemars};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::actions::drops::{self, SaveDropInput, SetDropItemInput};
use crate::actions::preflight::RunDropPreflight;
use crate::actions::products::{self, SaveProductInput};
use crate::mcp::support::{
    ConfirmationTokens, Presenter, destructive_annotations, non_destructive_annotations, parse_melbourne_datetime,
    read_only_annotations, run_audited_change, token_from_context, tool_error, tool_json, tool_route,
};
use crate::models::{Bundle, Drop, DropItem, DropStatus, Order, Product, ProductType};
use crate::stock::sales::DropSales;
use crate::support::errors::DomainError;

#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DropStatusFilter {
    Draft,
    Announced,
    Scheduled,
    Live,
    SoldOut,
    Closed,
}

impl From<DropStatusFilter> for DropStatus {
    fn from(value: DropStatusFilter) -> Self {
        match value {
            DropStatusFilter::Draft => Self::Draft,
            DropStatusFilter::Announced => Self::Announced,
            DropStatusFilter::Scheduled => Self::Scheduled,
            DropStatusFilter::Live => Self::Live,
            DropStatusFilter::SoldOut => Self::SoldOut,
            DropStatusFilter::Closed => Self::Closed,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProductTypeInput {
    Box,
    Extra,
    Delivery,
}

impl From<ProductTypeInput> for ProductType {
    fn from(value: ProductTypeInput) -> Self {
        match value {
            ProductTypeInput::Box => Self::Box,
            ProductTypeInput::Extra => Self::Extra,
            ProductTypeInput::Delivery => Self::Delivery,
        }
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListDropsInput {
    /// Only drops with this status.
    pub status: Option<DropStatusFilter>,
    /// How many to return, 1 to 50. Defaults to 15.
    pub limit: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DropIdInput {
    /// The drop id.
    pub drop_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateDropItemInput {
    /// From list-products.
    pub product_id: i64,
    /// From list-stripe-prices.
    pub stripe_price_id: String,
    /// Defaults to the Stripe price amount. Must match Stripe.
    pub price_cents: Option<i32>,
    /// Units for sale. Only for products with their own stock; leave out for the delivery fee and for bundles, which use the stock of what they are a bundle of.
    pub quantity: Option<i32>,
    /// Limit per order. Defaults to 10.
    pub max_per_order: Option<i16>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateDropInput {
    /// Shown in the admin, e.g. "November drop".
    pub name: String,
    /// When orders open, ISO-8601. No offset means Melbourne time, e.g. 2026-11-14T09:00:00.
    pub opens_at: String,
    /// Optional closing time. Leave out to stay open until sold out, closed by hand, or the next drop opens.
    pub closes_at: Option<String>,
    /// Dates customers can choose for delivery, YYYY-MM-DD.
    pub delivery_days: Option<Vec<String>>,
    /// Show "Next drop: {date}" on the website while it is still a draft.
    pub announce_date: Option<bool>,
    /// Products on this drop.
    pub items: Option<Vec<CreateDropItemInput>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateDropInput {
    /// The drop id.
    pub drop_id: i64,
    /// New name.
    pub name: Option<String>,
    /// New opening time, ISO-8601 (no offset = Melbourne).
    pub opens_at: Option<String>,
    /// New closing time, ISO-8601 (no offset = Melbourne).
    pub closes_at: Option<String>,
    /// Remove the closing time.
    pub clear_closes_at: Option<bool>,
    /// Replaces the delivery days, YYYY-MM-DD.
    pub delivery_days: Option<Vec<String>>,
    /// Show or hide the date on the website (drafts only).
    pub announce_date: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PreparePublishDropInput {
    /// The drop id.
    pub drop_id: i64,
    /// Allow publishing even though the pre-flight found problems. Only with the owner's explicit agreement.
    pub ignore_preflight_problems: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PublishDropInput {
    /// The drop id.
    pub drop_id: i64,
    /// From prepare-publish-drop.
    pub confirmation_token: String,
    /// Must match what you passed to prepare-publish-drop.
    pub ignore_preflight_problems: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DeleteDropInput {
    /// The drop id.
    pub drop_id: i64,
    /// From prepare-delete-drop.
    pub confirmation_token: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EnableEarlyAccessInput {
    /// The drop id.
    pub drop_id: i64,
    /// Replace the link, so the old one stops working. Default false.
    pub new_link: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetDropItemToolInput {
    /// The drop id.
    pub drop_id: i64,
    /// From list-products.
    pub product_id: i64,
    /// From list-stripe-prices. Required when adding; the price amount must match Stripe.
    pub stripe_price_id: Option<String>,
    /// Price in cents. Defaults to the Stripe price amount.
    pub price_cents: Option<i32>,
    /// Total units for sale (not units to add). Only for products with their own stock (not bundles or the delivery fee).
    pub quantity: Option<i32>,
    /// Limit per order.
    pub max_per_order: Option<i16>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RemoveDropItemInput {
    /// The drop id.
    pub drop_id: i64,
    /// The product to remove.
    pub product_id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateProductInput {
    /// Letters, numbers, dashes. Fixed forever.
    pub slug: String,
    /// box, extra or delivery. Fixed forever.
    #[serde(rename = "type")]
    pub product_type: ProductTypeInput,
    /// Shown on the site and in the admin.
    pub name: String,
    /// Shown on the site.
    pub description: Option<String>,
    /// Order on the site.
    pub sort: Option<i16>,
    /// Boxes only.
    pub box_weight_kg: Option<u16>,
    /// Boxes only: who it suits.
    pub box_best_for: Option<String>,
    /// Boxes only.
    pub box_freezer_guidance: Option<String>,
    /// Boxes only: what is in it.
    pub box_contents: Option<Vec<String>>,
    /// Make this a bundle of that product, e.g. a 5kg mince pack is a bundle of the 500g mince. Its stock is then the component's stock.
    pub bundle_of_product_id: Option<i64>,
    /// How many of the component each one uses, e.g. 10.
    pub bundle_units: Option<i16>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateProductInput {
    /// From list-products.
    pub product_id: i64,
    /// New name.
    pub name: Option<String>,
    /// Shown on the site.
    pub description: Option<String>,
    /// Order on the site.
    pub sort: Option<i16>,
    /// Boxes only.
    pub box_weight_kg: Option<u16>,
    /// Boxes only: who it suits.
    pub box_best_for: Option<String>,
    /// Boxes only.
    pub box_freezer_guidance: Option<String>,
    /// Boxes only: what is in it.
    pub box_contents: Option<Vec<String>>,
    /// Make this a bundle of that product (or change which one).
    pub bundle_of_product_id: Option<i64>,
    /// How many of the component each one uses.
    pub bundle_units: Option<i16>,
    /// Stop this being a bundle so it has stock of its own. Not allowed while it is on a drop.
    pub remove_bundle: Option<bool>,
}

pub fn router<S: Send + Sync + 'static>() -> ToolRouter<S> {
    ToolRouter::new()
        .with_route(tool_route(
            "list-drops",
            "List drops, newest first. Filter by status: draft, announced, scheduled, live, sold_out or closed.",
            read_only_annotations(),
            list_drops,
        ))
        .with_route(tool_route(
            "get-drop",
            "One drop in full: dates, delivery days, the latest pre-flight result and every item with its price, Stripe price, stock, sales and revenue.",
            read_only_annotations(),
            get_drop,
        ))
        .with_route(tool_route(
            "create-drop",
            "Create a new draft drop, optionally with its items (products with a Stripe price and stock) and delivery days in one go. It stays a draft, invisible to customers, until publish-drop. Run run-drop-preflight before publishing.",
            non_destructive_annotations(false),
            create_drop,
        ))
        .with_route(tool_route(
            "update-drop",
            "Change a drop's name, times, delivery days or whether its date is announced on the website. Only the fields you pass change. A published drop cannot be moved to overlap another drop.",
            non_destructive_annotations(true),
            update_drop,
        ))
        .with_route(tool_route(
            "duplicate-drop",
            "Copy a drop as a new draft one week later, with the same products, prices, delivery fee and delivery days (shifted a week) and every unit available again. Check the times and stock, then publish.",
            non_destructive_annotations(false),
            duplicate_drop,
        ))
        .with_route(tool_route(
            "run-drop-preflight",
            "Run the pre-flight check on a drop now: stock, delivery days, Stripe prices and webhook, and site infrastructure. Saves the result on the drop and returns whether it passed and any problems to fix.",
            non_destructive_annotations(true),
            run_drop_preflight,
        ))
        .with_route(tool_route(
            "prepare-publish-drop",
            "Step 1 of going live. Runs a fresh pre-flight check and shows exactly what publishing will do. Returns a confirmation_token for publish-drop only when the drop can be published and the pre-flight passed (or you pass ignore_preflight_problems with the owner's agreement). Show the owner the result before calling publish-drop.",
            non_destructive_annotations(true),
            prepare_publish_drop,
        ))
        .with_route(tool_route(
            "publish-drop",
            "Step 2 of going live: publish the drop. Needs the confirmation_token from prepare-publish-drop, valid for 15 minutes and for the drop exactly as previewed. Customers can order from its opening time.",
            destructive_annotations(false, false),
            publish_drop,
        ))
        .with_route(tool_route(
            "unpublish-drop",
            "Take a published drop that has not opened yet back to a draft. Not allowed once it is open.",
            non_destructive_annotations(true),
            unpublish_drop,
        ))
        .with_route(tool_route(
            "close-drop-now",
            "Stop taking orders on an open drop right now. Customers already at the payment page can still finish paying. Cannot be undone. Only for a drop that is live or sold out.",
            destructive_annotations(false, false),
            close_drop_now,
        ))
        .with_route(tool_route(
            "prepare-delete-drop",
            "Step 1 of deleting a drop. Says whether it can be deleted (only drafts, announced or scheduled drops with no orders) and returns a confirmation_token for delete-drop.",
            non_destructive_annotations(true),
            prepare_delete_drop,
        ))
        .with_route(tool_route(
            "delete-drop",
            "Step 2 of deleting a drop: permanently delete it. Needs the confirmation_token from prepare-delete-drop. Cannot be undone.",
            destructive_annotations(false, false),
            delete_drop,
        ))
        .with_route(tool_route(
            "enable-early-access",
            "Let family and close friends order a drop before it is public, through a secret link. Works while the drop is a draft, announced or scheduled, and keeps working once it opens; orders come out of the same stock. Returns the link for the owner to share themselves: nothing is texted. Asking again returns the same link; pass new_link to replace it, which stops the old one working. Keep the drop unpublished until the public should see it, since a published drop is visible on the order page before it opens.",
            non_destructive_annotations(false),
            enable_early_access,
        ))
        .with_route(tool_route(
            "disable-early-access",
            "Turn off a drop's early-access link, so it stops working. Orders already placed through it stand.",
            non_destructive_annotations(true),
            disable_early_access,
        ))
        .with_route(tool_route(
            "set-drop-item",
            "Add a product to a drop, or change an existing item: its Stripe price, price, stock quantity (total for sale) or order limit. Raising stock adds units; lowering it never goes below what customers have held or bought. Set quantity 0 to stop selling an item.",
            non_destructive_annotations(true),
            set_drop_item,
        ))
        .with_route(tool_route(
            "remove-drop-item",
            "Take a product off a drop. Refused if customers hold or have bought it, or it is on any order; set its quantity to 0 instead.",
            destructive_annotations(false, false),
            remove_drop_item,
        ))
        .with_route(crate::mcp::support::empty_tool_route(
            "list-products",
            "The catalogue: every product (boxes, extras and delivery) with its type, slug and, for a bundle, what it is a bundle of (the 10kg box is 2 × the 5kg box).",
            read_only_annotations(),
            list_products,
        ))
        .with_route(tool_route(
            "create-product",
            "Add a new product to the catalogue (a box, an extra or the delivery fee). Its slug and type can never change afterwards. Boxes need weight, best_for, freezer guidance and contents. A bundle (e.g. a 5kg mince pack made of ten 500g packs) is created with bundle_of_product_id and bundle_units. A product only sells once it is added to a drop with set-drop-item.",
            non_destructive_annotations(false),
            create_product,
        ))
        .with_route(tool_route(
            "update-product",
            "Edit a catalogue product's name, description, sort order, box details, or what it is a bundle of. Only the fields you pass change. Slug and type cannot be changed.",
            non_destructive_annotations(true),
            update_product,
        ))
}

async fn publish_fingerprint(drop: &Drop, ignoring_preflight: bool) -> laravel::Result<Value> {
    let mut drop = drop.clone();
    drop.load_missing(Drop::items).await?;
    let mut items = drop.items.clone();
    items.sort_by_key(|item| item.id);

    let item_fps: Vec<Value> = items
        .iter()
        .map(|item| {
            json!({
                "id": item.id,
                "product_id": item.product_id,
                "price": item.price,
                "stripe_price_id": item.stripe_price_id,
                "quantity": item.quantity,
                "max_per_order": item.max_per_order,
            })
        })
        .collect();

    Ok(json!({
        "drop": drop.id,
        "name": drop.name,
        "opens_at": drop.opens_at.to_string(),
        "closes_at": drop.closes_at.map(|t| t.to_string()),
        "delivery_days": drop.delivery_days.0,
        "items": item_fps,
        "preflight": drop.preflight_report.as_ref().map(|r| &r.problems),
        "ignoring_preflight": ignoring_preflight,
    }))
}

async fn delete_fingerprint(drop: &Drop) -> laravel::Result<Value> {
    let status = drop.status().await?;
    let orders_count = Order::query().filter(Order::drop_id.eq(drop.id)).count().await?;
    Ok(json!({
        "drop": drop.id,
        "status": status,
        "items": drop.items.len(),
        "orders": orders_count,
    }))
}

async fn list_drops(
    _ctx: RequestContext<RoleServer>,
    input: ListDropsInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let limit = input.limit.unwrap_or(15);
    if !(1..=50).contains(&limit) {
        return tool_error("limit must be between 1 and 50.");
    }

    let drops = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .order_by(Drop::opens_at.desc())
        .get()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let wanted_status = input.status.map(DropStatus::from);
    let mut presented = Vec::new();
    for drop in &drops {
        if let Some(target) = wanted_status {
            let status = drop
                .status()
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
            if status != target {
                continue;
            }
        }
        presented.push(
            Presenter::drop(drop, false)
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        );
        if presented.len() >= limit as usize {
            break;
        }
    }

    tool_json(&json!({ "drops": presented }))
}

async fn get_drop(
    _ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(drop) = Drop::query()
        .with(Drop::items.with((
            DropItem::product.with(Product::bundle.with(Bundle::component)),
            DropItem::order_items.with(crate::models::OrderItem::order),
        )))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let mut presented = Presenter::drop(&drop, false)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let mut items = Vec::with_capacity(drop.items.len());
    for item in &drop.items {
        let sales = DropSales::for_item(item)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        let mut item_json = Presenter::item(item);
        if let Some(obj) = item_json.as_object_mut() {
            obj.insert(
                "sales".to_owned(),
                json!({
                    "sold": sales.sold,
                    "given_away": sales.given_away,
                    "at_checkout": sales.at_checkout,
                    "left": sales.left,
                    "revenue": sales.revenue,
                }),
            );
        }
        items.push(item_json);
    }

    if let Some(obj) = presented.as_object_mut() {
        obj.insert("items".to_owned(), Value::Array(items));
    }

    tool_json(&presented)
}

async fn create_drop(
    ctx: RequestContext<RoleServer>,
    input: CreateDropInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 100 {
        return tool_error("name is required (max 100 chars).");
    }

    let opens_at = match parse_melbourne_datetime(&input.opens_at, "opens_at") {
        Ok(ts) => ts,
        Err(msg) => return tool_error(msg),
    };

    let closes_at = match input.closes_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw_close) => match parse_melbourne_datetime(raw_close, "closes_at") {
            Ok(ts) => Some(ts),
            Err(msg) => return tool_error(msg),
        },
        None => None,
    };

    if let Some(ref days) = input.delivery_days
        && days.len() > 14
    {
        return tool_error("delivery_days may not have more than 14 items.");
    }

    if let Some(ref items) = input.items {
        if items.len() > 20 {
            return tool_error("items may not have more than 20 entries.");
        }
        for line in items {
            if line.stripe_price_id.trim().is_empty() || line.stripe_price_id.chars().count() > 100 {
                return tool_error("Each item stripe_price_id is required (max 100 chars).");
            }
            if line.price_cents.is_some_and(|p| p < 0) {
                return tool_error("price_cents must be 0 or more.");
            }
            if line.quantity.is_some_and(|q| q < 0) {
                return tool_error("quantity must be 0 or more.");
            }
            if line.max_per_order.is_some_and(|m| m < 1) {
                return tool_error("max_per_order must be at least 1.");
            }
        }
    }

    let actor = token_from_context(&ctx);
    let delivery_days = input.delivery_days.unwrap_or_default();
    let announced = if input.announce_date.unwrap_or(false) {
        Some(true)
    } else {
        None
    };
    let mut lines = input.items.unwrap_or_default();

    run_audited_change("create-drop", &raw, actor.as_ref(), || async {
        let product_ids: Vec<i64> = lines.iter().map(|l| l.product_id).collect();
        let bundled: HashSet<i64> = if product_ids.is_empty() {
            HashSet::new()
        } else {
            Bundle::query()
                .filter(Bundle::product_id.is_in(product_ids))
                .pluck(Bundle::product_id)
                .await?
                .into_iter()
                .collect()
        };
        lines.sort_by_key(|line| bundled.contains(&line.product_id));

        let mut drop = db::transaction(async |_| {
            let saved = drops::save(
                None,
                SaveDropInput {
                    name: Some(name.clone()),
                    opens_at: Some(opens_at),
                    closes_at: Some(closes_at),
                    delivery_days: Some(delivery_days.clone()),
                    announced,
                },
            )
            .await?;

            for line in &lines {
                let Some(product) = Product::find(line.product_id).await? else {
                    return Err(DomainError::CannotChangeDrop(
                        "One of the items names a product that does not exist. Use list-products.".to_owned(),
                    )
                    .into());
                };

                drops::set_item(
                    &saved,
                    &product,
                    SetDropItemInput {
                        stripe_price_id: Some(line.stripe_price_id.trim().to_owned()),
                        price_cents: line.price_cents,
                        quantity: line.quantity,
                        max_per_order: line.max_per_order,
                    },
                )
                .await?;
            }

            Ok(saved)
        })
        .await?;

        drop.load(Drop::items.with(DropItem::product.with(Product::bundle.with(Bundle::component))))
            .await?;

        Ok(json!({
            "created": true,
            "drop": Presenter::drop(&drop, true).await?,
        }))
    })
    .await
}

async fn update_drop(
    ctx: RequestContext<RoleServer>,
    input: UpdateDropInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let Some(ref n) = name
        && n.chars().count() > 100
    {
        return tool_error("name may not be greater than 100 characters.");
    }

    let opens_at = match input.opens_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw_open) => match parse_melbourne_datetime(raw_open, "opens_at") {
            Ok(ts) => Some(ts),
            Err(msg) => return tool_error(msg),
        },
        None => None,
    };

    let clear_closes_at = input.clear_closes_at.unwrap_or(false);
    let closes_at = if clear_closes_at {
        Some(None)
    } else {
        match input.closes_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw_close) => match parse_melbourne_datetime(raw_close, "closes_at") {
                Ok(ts) => Some(Some(ts)),
                Err(msg) => return tool_error(msg),
            },
            None => None,
        }
    };

    if let Some(ref days) = input.delivery_days
        && days.len() > 14
    {
        return tool_error("delivery_days may not have more than 14 items.");
    }

    if name.is_none()
        && opens_at.is_none()
        && closes_at.is_none()
        && input.delivery_days.is_none()
        && input.announce_date.is_none()
    {
        return tool_error(
            "Nothing to change. Pass at least one of name, opens_at, closes_at, clear_closes_at, delivery_days or announce_date.",
        );
    }

    let actor = token_from_context(&ctx);
    let changes = SaveDropInput {
        name,
        opens_at,
        closes_at,
        delivery_days: input.delivery_days,
        announced: input.announce_date,
    };

    run_audited_change("update-drop", &raw, actor.as_ref(), || async {
        let mut updated = drops::save(Some(&mut drop), changes).await?;
        updated
            .load(Drop::items.with(DropItem::product.with(Product::bundle.with(Bundle::component))))
            .await?;
        Ok(json!({
            "updated": true,
            "drop": Presenter::drop(&updated, true).await?,
        }))
    })
    .await
}

async fn duplicate_drop(
    ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let actor = token_from_context(&ctx);

    run_audited_change("duplicate-drop", &raw, actor.as_ref(), || async {
        let mut copy = drops::duplicate(&drop).await?;
        copy.load(Drop::items.with(DropItem::product.with(Product::bundle.with(Bundle::component))))
            .await?;
        Ok(json!({
            "created": true,
            "drop": Presenter::drop(&copy, true).await?,
        }))
    })
    .await
}

async fn run_drop_preflight(
    ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let actor = token_from_context(&ctx);

    run_audited_change("run-drop-preflight", &raw, actor.as_ref(), || async {
        let report = RunDropPreflight::run(&mut drop).await?;
        Ok(report)
    })
    .await
}

async fn prepare_publish_drop(
    ctx: RequestContext<RoleServer>,
    input: PreparePublishDropInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    if let Some(blocker) = drops::publish_blocker(&drop)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    {
        let presented = Presenter::drop(&drop, true)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        return tool_json(&json!({
            "can_publish": false,
            "blocker": blocker,
            "drop": presented,
        }));
    }

    let report = RunDropPreflight::run(&mut drop)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    drop.refresh()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let ignoring = input.ignore_preflight_problems.unwrap_or(false);
    let ready = report.passed || ignoring;
    let actor = token_from_context(&ctx);

    let confirmation_token = if ready {
        let fp = publish_fingerprint(&drop, ignoring)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Some(
            ConfirmationTokens::issue("publish-drop", &format!("drop:{}", drop.id), &fp, actor.as_ref())
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        )
    } else {
        None
    };

    let will_happen = if drop.opens_at > laravel::now().timestamp() {
        "The drop goes on sale to customers at its opening time."
    } else {
        "The drop goes on sale to customers immediately, because its opening time has already passed."
    };

    let next = if ready {
        "Show the owner this, and call publish-drop with the confirmation_token once they say yes."
    } else {
        "Fix the pre-flight problems, or pass ignore_preflight_problems if the owner accepts them."
    };

    let presented = Presenter::drop(&drop, true)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "can_publish": ready,
        "preflight": report,
        "will_happen": will_happen,
        "drop": presented,
        "confirmation_token": confirmation_token,
        "next": next,
    }))
}

async fn publish_drop(
    ctx: RequestContext<RoleServer>,
    input: PublishDropInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let ignoring = input.ignore_preflight_problems.unwrap_or(false);
    let fp = publish_fingerprint(&drop, ignoring)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let actor = token_from_context(&ctx);

    let confirmed = ConfirmationTokens::consume(
        input.confirmation_token.trim(),
        "publish-drop",
        &format!("drop:{}", drop.id),
        &fp,
        actor.as_ref(),
    )
    .await
    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if !confirmed {
        return tool_error(
            "That confirmation_token is not valid for this drop as it is now (it may be used, expired, or the drop changed). Call prepare-publish-drop again and show the owner the result.",
        );
    }

    run_audited_change("publish-drop", &raw, actor.as_ref(), || async {
        let mut published = drops::publish(&mut drop).await?;
        published
            .load(Drop::items.with(DropItem::product.with(Product::bundle.with(Bundle::component))))
            .await?;
        Ok(json!({
            "published": true,
            "drop": Presenter::drop(&published, true).await?,
        }))
    })
    .await
}

async fn unpublish_drop(
    ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let actor = token_from_context(&ctx);

    run_audited_change("unpublish-drop", &raw, actor.as_ref(), || async {
        let updated = drops::unpublish(&mut drop).await?;
        Ok(json!({
            "unpublished": true,
            "drop": Presenter::drop(&updated, false).await?,
        }))
    })
    .await
}

async fn close_drop_now(
    ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let status = drop
        .status()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    if !status.is_open() {
        return tool_error(format!(
            "This drop is {}, not open, so there is nothing to close.",
            status.label()
        ));
    }

    let actor = token_from_context(&ctx);

    run_audited_change("close-drop-now", &raw, actor.as_ref(), || async {
        drops::close_now(&mut drop).await?;
        drop.refresh().await?;
        Ok(json!({
            "closed": true,
            "drop": Presenter::drop(&drop, false).await?,
        }))
    })
    .await
}

async fn prepare_delete_drop(
    ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    _raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let reason = drop
        .why_it_cant_be_deleted()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let actor = token_from_context(&ctx);

    let confirmation_token = if reason.is_none() {
        let fp = delete_fingerprint(&drop)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Some(
            ConfirmationTokens::issue("delete-drop", &format!("drop:{}", drop.id), &fp, actor.as_ref())
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
        )
    } else {
        None
    };

    let presented = Presenter::drop(&drop, true)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    tool_json(&json!({
        "can_delete": reason.is_none(),
        "reason": reason,
        "will_happen": format!("Deletes the drop \"{}\" and its items permanently.", drop.name),
        "drop": presented,
        "confirmation_token": confirmation_token,
    }))
}

async fn delete_drop(
    ctx: RequestContext<RoleServer>,
    input: DeleteDropInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let fp = delete_fingerprint(&drop)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    let actor = token_from_context(&ctx);

    let confirmed = ConfirmationTokens::consume(
        input.confirmation_token.trim(),
        "delete-drop",
        &format!("drop:{}", drop.id),
        &fp,
        actor.as_ref(),
    )
    .await
    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    if !confirmed {
        return tool_error(
            "That confirmation_token is not valid for this drop as it is now. Call prepare-delete-drop again.",
        );
    }

    let name = drop.name.clone();

    run_audited_change("delete-drop", &raw, actor.as_ref(), || async {
        drops::delete(&mut drop).await?;
        Ok(json!({
            "deleted": true,
            "name": name,
        }))
    })
    .await
}

async fn enable_early_access(
    ctx: RequestContext<RoleServer>,
    input: EnableEarlyAccessInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let actor = token_from_context(&ctx);
    let new_link = input.new_link.unwrap_or(false);

    run_audited_change("enable-early-access", &raw, actor.as_ref(), || async {
        let updated = drops::enable_early_access(&mut drop, new_link).await?;
        Ok(json!({
            "enabled": true,
            "drop": Presenter::drop(&updated, false).await?,
        }))
    })
    .await
}

async fn disable_early_access(
    ctx: RequestContext<RoleServer>,
    input: DropIdInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let actor = token_from_context(&ctx);

    run_audited_change("disable-early-access", &raw, actor.as_ref(), || async {
        let updated = drops::disable_early_access(&mut drop).await?;
        Ok(json!({
            "disabled": true,
            "drop": Presenter::drop(&updated, false).await?,
        }))
    })
    .await
}

async fn set_drop_item(
    ctx: RequestContext<RoleServer>,
    input: SetDropItemToolInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    if let Some(ref price_id) = input.stripe_price_id
        && price_id.chars().count() > 100
    {
        return tool_error("stripe_price_id may not be greater than 100 characters.");
    }
    if input.price_cents.is_some_and(|p| p < 0) {
        return tool_error("price_cents must be 0 or more.");
    }
    if input.quantity.is_some_and(|q| q < 0) {
        return tool_error("quantity must be 0 or more.");
    }
    if input.max_per_order.is_some_and(|m| m < 1) {
        return tool_error("max_per_order must be at least 1.");
    }

    let Some(drop) = Drop::query()
        .with(Drop::items.with(DropItem::product))
        .filter(Drop::id.eq(input.drop_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no drop with id {}. Use list-drops to find one.",
            input.drop_id
        ));
    };

    let Some(product) = Product::find(input.product_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no product with id {}. Use list-products.",
            input.product_id
        ));
    };

    let stripe_price_id = input
        .stripe_price_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let actor = token_from_context(&ctx);

    run_audited_change("set-drop-item", &raw, actor.as_ref(), || async {
        let item = drops::set_item(
            &drop,
            &product,
            SetDropItemInput {
                stripe_price_id,
                price_cents: input.price_cents,
                quantity: input.quantity,
                max_per_order: input.max_per_order,
            },
        )
        .await?;

        Ok(json!({
            "saved": true,
            "item": Presenter::item(&item),
        }))
    })
    .await
}

async fn remove_drop_item(
    ctx: RequestContext<RoleServer>,
    input: RemoveDropItemInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(item) = DropItem::query()
        .with(DropItem::product)
        .filter(DropItem::drop_id.eq(input.drop_id) & DropItem::product_id.eq(input.product_id))
        .first()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error("That product is not on that drop. Use get-drop to see its items.");
    };

    let product_name = item.product.name.clone();
    let actor = token_from_context(&ctx);

    run_audited_change("remove-drop-item", &raw, actor.as_ref(), || async {
        drops::remove_item(&item).await?;
        Ok(json!({
            "removed": true,
            "product": product_name,
        }))
    })
    .await
}

async fn list_products(_ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
    let products = Product::query()
        .with(Product::bundle.with(Bundle::component))
        .order_by(Product::sort)
        .get()
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

    let presented: Vec<Value> = products
        .into_iter()
        .map(|product| {
            let bundle = product.bundle.as_ref().map(|b| {
                json!({
                    "of_product_id": b.component_product_id,
                    "of": b.component.name,
                    "units": b.units,
                })
            });

            json!({
                "id": product.id,
                "slug": product.slug,
                "name": product.name,
                "type": product.product_type,
                "description": product.description,
                "bundle": bundle,
                "box_details": product.box_details,
            })
        })
        .collect();

    tool_json(&json!({ "products": presented }))
}

fn build_box_details_patch(
    weight_kg: Option<u16>,
    best_for: Option<String>,
    freezer_guidance: Option<String>,
    contents: Option<Vec<String>>,
) -> Result<Option<Value>, String> {
    let mut patch = Map::new();

    if let Some(w) = weight_kg {
        if w < 1 {
            return Err("box_weight_kg must be at least 1.".to_owned());
        }
        patch.insert("weight_kg".to_owned(), json!(w));
    }
    if let Some(bf) = best_for.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if bf.chars().count() > 200 {
            return Err("box_best_for may not be greater than 200 characters.".to_owned());
        }
        patch.insert("best_for".to_owned(), json!(bf));
    }
    if let Some(fg) = freezer_guidance.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if fg.chars().count() > 300 {
            return Err("box_freezer_guidance may not be greater than 300 characters.".to_owned());
        }
        patch.insert("freezer_guidance".to_owned(), json!(fg));
    }
    if let Some(list) = contents {
        if list.len() > 30 {
            return Err("box_contents may not have more than 30 items.".to_owned());
        }
        let cleaned: Vec<String> = list
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        for item in &cleaned {
            if item.chars().count() > 100 {
                return Err("Each box_contents item may not be greater than 100 characters.".to_owned());
            }
        }
        patch.insert("contents".to_owned(), json!(cleaned));
    }

    if patch.is_empty() {
        Ok(None)
    } else {
        Ok(Some(Value::Object(patch)))
    }
}

async fn create_product(
    ctx: RequestContext<RoleServer>,
    input: CreateProductInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let slug = input.slug.trim().to_owned();
    if slug.is_empty() || slug.chars().count() > 100 {
        return tool_error("slug is required (max 100 chars).");
    }
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 100 {
        return tool_error("name is required (max 100 chars).");
    }
    let description = input
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let Some(ref desc) = description
        && desc.chars().count() > 1000
    {
        return tool_error("description may not be greater than 1000 characters.");
    }
    if input.bundle_units.is_some_and(|u| u < 1) {
        return tool_error("bundle_units must be at least 1.");
    }

    let box_details = match build_box_details_patch(
        input.box_weight_kg,
        input.box_best_for,
        input.box_freezer_guidance,
        input.box_contents,
    ) {
        Ok(d) => d,
        Err(msg) => return tool_error(msg),
    };

    let bundle_of = match input.bundle_of_product_id {
        Some(id) => match Product::find(id)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
        {
            Some(p) => Some(p),
            None => return tool_error("There is no product with that bundle_of_product_id. Use list-products."),
        },
        None => None,
    };

    let actor = token_from_context(&ctx);
    let product_type = ProductType::from(input.product_type);

    run_audited_change("create-product", &raw, actor.as_ref(), || async {
        let saved = products::save(
            None,
            SaveProductInput {
                slug: Some(slug),
                product_type: Some(product_type),
                name: Some(name),
                description,
                sort: input.sort,
                box_details,
                bundle_of,
                bundle_units: input.bundle_units,
                remove_bundle: false,
            },
        )
        .await?;

        Ok(json!({
            "created": true,
            "product_id": saved.id,
        }))
    })
    .await
}

async fn update_product(
    ctx: RequestContext<RoleServer>,
    input: UpdateProductInput,
    raw: Value,
) -> Result<CallToolResult, ErrorData> {
    let Some(mut product) = Product::find(input.product_id)
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
    else {
        return tool_error(format!(
            "There is no product with id {}. Use list-products.",
            input.product_id
        ));
    };

    let name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let Some(ref n) = name
        && n.chars().count() > 100
    {
        return tool_error("name may not be greater than 100 characters.");
    }

    let description = input
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let Some(ref d) = description
        && d.chars().count() > 1000
    {
        return tool_error("description may not be greater than 1000 characters.");
    }

    if input.bundle_units.is_some_and(|u| u < 1) {
        return tool_error("bundle_units must be at least 1.");
    }

    let box_details = match build_box_details_patch(
        input.box_weight_kg,
        input.box_best_for,
        input.box_freezer_guidance,
        input.box_contents,
    ) {
        Ok(d) => d,
        Err(msg) => return tool_error(msg),
    };

    let bundle_of = match input.bundle_of_product_id {
        Some(id) => match Product::find(id)
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
        {
            Some(p) => Some(p),
            None => return tool_error("There is no product with that bundle_of_product_id. Use list-products."),
        },
        None => None,
    };

    let remove_bundle = input.remove_bundle.unwrap_or(false);

    if name.is_none()
        && description.is_none()
        && input.sort.is_none()
        && bundle_of.is_none()
        && input.bundle_units.is_none()
        && box_details.is_none()
        && !remove_bundle
    {
        return tool_error("Nothing to change.");
    }

    let actor = token_from_context(&ctx);

    run_audited_change("update-product", &raw, actor.as_ref(), || async {
        let saved = products::save(
            Some(&mut product),
            SaveProductInput {
                slug: None,
                product_type: None,
                name,
                description,
                sort: input.sort,
                box_details,
                bundle_of,
                bundle_units: input.bundle_units,
                remove_bundle,
            },
        )
        .await?;

        Ok(json!({
            "updated": true,
            "product_id": saved.id,
        }))
    })
    .await
}
