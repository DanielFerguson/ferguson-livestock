use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use app::checkout::order_payments;
use app::checkout::start::{self as checkout_start, CheckoutRequest};
use app::models::{Bundle, DeliveryMethod, Drop, DropItem, DropStatus, Order, OrderItem, OrderStatus, Product};
use app::services::{CheckoutSession, CheckoutSessionStatus, FakePaymentGateway, PaymentGateway};
use app::stock::ledger::{ReserveContext, SetAsideOrder, StockLedger};
use app::stock::sales::DropSales;
use app::stock::snapshot::DropSnapshot;
use app::support::drop_revenue::DropRevenue;
use app::support::errors::DomainError;
use laravel::db;
use laravel::db::sqlx::AssertSqlSafe;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::Value;
use tokio::sync::Barrier;
use tokio::task::JoinSet;

static CONC_DB_COUNTER: AtomicU64 = AtomicU64::new(1);

struct StockedDrop {
    drop: Drop,
    box_5kg: DropItem,
    box_10kg: DropItem,
    mince: DropItem,
    delivery: DropItem,
}

async fn create_stocked_drop(boxes: i32, mince_qty: i32) -> laravel::Result<StockedDrop> {
    let drop = Drop::factory().live().create().await?;

    let box_5kg_prod = Product::factory()
        .beef_box(5)
        .state(|p, _| p.name("5kg Beef Box"))
        .create()
        .await?;
    let box_10kg_prod = Product::factory()
        .beef_box(10)
        .state(|p, _| p.name("10kg Beef Box"))
        .create()
        .await?;
    Bundle::factory()
        .for_(Bundle::product, &box_10kg_prod)
        .for_(Bundle::component, &box_5kg_prod)
        .state(|b, _| b.units(2_i16))
        .create()
        .await?;

    let mince_prod = Product::factory()
        .extra()
        .state(|p, _| p.name("500g Beef Mince"))
        .create()
        .await?;
    let delivery_prod = Product::factory()
        .delivery()
        .state(|p, _| p.name("Delivery"))
        .create()
        .await?;

    let box_5kg = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_5kg_prod)
        .state(move |d, _| {
            d.price(16_000_i32)
                .stripe_price_id("price_box")
                .quantity(Some(boxes))
                .available(Some(boxes))
                .max_per_order(1_i16)
        })
        .create()
        .await?;

    let box_10kg = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &box_10kg_prod)
        .without_stock()
        .state(|d, _| {
            d.price(30_000_i32)
                .stripe_price_id("price_large_box")
                .max_per_order(1_i16)
        })
        .create()
        .await?;

    let mince = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &mince_prod)
        .state(move |d, _| {
            d.price(1_200_i32)
                .stripe_price_id("price_mince")
                .quantity(Some(mince_qty))
                .available(Some(mince_qty))
                .max_per_order(10_i16)
        })
        .create()
        .await?;

    let delivery = DropItem::factory()
        .for_(DropItem::drop, &drop)
        .for_(DropItem::product, &delivery_prod)
        .without_stock()
        .state(|d, _| d.price(1_500_i32).stripe_price_id("price_delivery"))
        .create()
        .await?;

    Ok(StockedDrop {
        drop,
        box_5kg,
        box_10kg,
        mince,
        delivery,
    })
}

async fn create_mince_pack(shop: &StockedDrop, units: i16) -> laravel::Result<DropItem> {
    let mince_prod = Product::find_or_fail(shop.mince.product_id).await?;
    let pack = Product::factory()
        .extra()
        .state(move |p, _| p.name(format!("{units} x 500g Mince Pack")))
        .create()
        .await?;
    Bundle::factory()
        .for_(Bundle::product, &pack)
        .for_(Bundle::component, &mince_prod)
        .state(move |b, _| b.units(units))
        .create()
        .await?;

    DropItem::factory()
        .for_(DropItem::drop, &shop.drop)
        .for_(DropItem::product, &pack)
        .without_stock()
        .state(move |d, _| {
            d.price(1_000_i32 * i32::from(units))
                .stripe_price_id(format!("price_pack_{units}"))
        })
        .create()
        .await
}

fn qty_map(pairs: &[(i64, i32)]) -> BTreeMap<i64, i32> {
    pairs.iter().copied().collect()
}

fn reserve_ctx(fingerprint: &str) -> ReserveContext {
    ReserveContext {
        session_fingerprint: fingerprint.to_owned(),
        ..Default::default()
    }
}

async fn check_stock_invariant(drop_id: i64) -> laravel::Result<HashMap<i64, (i32, i32, i32)>> {
    let items = DropItem::query()
        .filter(DropItem::drop_id.eq(drop_id) & DropItem::quantity.is_not_null())
        .with(DropItem::product)
        .get()
        .await?;

    let order_items = OrderItem::query()
        .filter(OrderItem::stock_drop_item_id.is_not_null())
        .with(OrderItem::order)
        .get()
        .await?;

    let mut held_by_stock: HashMap<i64, i32> = HashMap::new();
    for line in order_items {
        if line.order.drop_id == drop_id
            && line.order.released_at.is_none()
            && let Some(stock_id) = line.stock_drop_item_id
        {
            *held_by_stock.entry(stock_id).or_insert(0) += line.quantity * line.stock_units;
        }
    }

    let mut report = HashMap::new();
    for item in items {
        let quantity = item.quantity.unwrap_or(0);
        let available = item.available.unwrap_or(0);
        let held = *held_by_stock.get(&item.id).unwrap_or(&0);
        assert_eq!(
            available + held,
            quantity,
            "stock invariant failed for {}: available={available}, held={held}, quantity={quantity}",
            item.product.slug
        );
        report.insert(item.id, (quantity, available, held));
    }

    Ok(report)
}

fn test_pg_admin_and_db_urls(db_name: &str) -> (String, String) {
    let base = std::env::var("TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| "postgres://root@127.0.0.1:5432/ferguson_livestock_testing".to_owned());

    let (prefix, _old_db) = base.rsplit_once('/').expect("DATABASE_URL must have database path");
    (format!("{prefix}/postgres"), format!("{prefix}/{db_name}"))
}

struct EphemeralConcurrencyDb {
    admin_url: String,
    db_name: String,
    app: Application,
}

impl EphemeralConcurrencyDb {
    async fn create() -> laravel::Result<Self> {
        let seq = CONC_DB_COUNTER.fetch_add(1, Ordering::Relaxed);
        let db_name = format!("ferguson_livestock_conc_{}_{}", std::process::id(), seq);
        let (admin_url, db_url) = test_pg_admin_and_db_urls(&db_name);

        let admin_pool = db::sqlx::PgPool::connect(&admin_url).await?;
        db::sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{db_name}\"")))
            .execute(&admin_pool)
            .await?;
        db::sqlx::query(AssertSqlSafe(format!("CREATE DATABASE \"{db_name}\"")))
            .execute(&admin_pool)
            .await?;
        admin_pool.close().await;

        let app = app::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("APP_ENV", "testing"),
                ("APP_DEBUG", "true"),
                ("CACHE_STORE", "memory"),
                ("DB_CONNECTION", "postgres"),
                ("DB_MAX_CONNECTIONS", "50"),
                ("MAIL_MAILER", "log"),
                ("QUEUE_CONNECTION", "sync"),
                ("SESSION_DRIVER", "memory"),
                ("WORKFLOW_STORE", "memory"),
            ])
            .with_env("DATABASE_URL", &db_url)
            .create();

        app.command("migrate").await.assert_successful();

        Ok(Self {
            admin_url,
            db_name,
            app,
        })
    }

    async fn cleanup(self) -> laravel::Result<()> {
        let admin_url = self.admin_url;
        let db_name = self.db_name;
        drop(self.app);

        let admin_pool = db::sqlx::PgPool::connect(&admin_url).await?;
        db::sqlx::query(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()",
        )
        .bind(&db_name)
        .execute(&admin_pool)
        .await?;
        db::sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{db_name}\"")))
            .execute(&admin_pool)
            .await?;
        admin_pool.close().await;

        Ok(())
    }
}

#[laravel::test]
async fn holds_stock_for_pending_order_at_drop_prices(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(5, 10).await?;

    let order = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1), (shop.mince.id, 3), (shop.delivery.id, 1)]),
        DeliveryMethod::Delivery,
        Some("2026-12-12".parse()?),
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-1"),
    )
    .await?;

    assert_eq!(order.status, OrderStatus::Pending);
    assert_eq!(order.total, 16_000 + 3 * 1_200 + 1_500);
    assert_eq!(order.items.len(), 3);

    let box_fresh = DropItem::find_or_fail(shop.box_5kg.id).await?;
    let mince_fresh = DropItem::find_or_fail(shop.mince.id).await?;
    assert_eq!(box_fresh.available, Some(4));
    assert_eq!(mince_fresh.available, Some(7));

    Ok(())
}

#[laravel::test]
async fn takes_two_units_of_5kg_stock_for_each_10kg_box(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(5, 10).await?;

    StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_10kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-1"),
    )
    .await?;

    let box_fresh = DropItem::find_or_fail(shop.box_5kg.id).await?;
    assert_eq!(box_fresh.available, Some(3));

    Ok(())
}

#[laravel::test]
async fn holds_everything_or_nothing_and_reports_shortfall(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(5, 2).await?;

    let err = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1), (shop.mince.id, 3)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-1"),
    )
    .await
    .unwrap_err();

    match err.downcast_ref::<DomainError>() {
        Some(DomainError::InsufficientStock { available }) => {
            assert_eq!(available, &qty_map(&[(shop.mince.id, 2)]));
        }
        other => panic!("expected InsufficientStock, got {other:?}"),
    }

    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(5));
    assert_eq!(Order::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn computes_10kg_box_shortfall_from_5kg_stock(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(1, 10).await?;

    let err = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_10kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-1"),
    )
    .await
    .unwrap_err();

    match err.downcast_ref::<DomainError>() {
        Some(DomainError::InsufficientStock { available }) => {
            assert_eq!(available, &qty_map(&[(shop.box_10kg.id, 0)]));
        }
        other => panic!("expected InsufficientStock, got {other:?}"),
    }

    Ok(())
}

#[laravel::test]
async fn only_takes_orders_while_drop_is_open_unless_early_access(_app: Application) -> laravel::Result<()> {
    let mut shop = create_stocked_drop(5, 10).await?;

    // Scheduled
    let future = laravel::now().plus(1.hour()).timestamp();
    update!(shop.drop { opens_at: future }).await?;
    let err = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-1"),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<DomainError>(),
        Some(DomainError::DropNotOpen)
    ));

    // Early access succeeds while scheduled
    update!(shop.drop {
        early_access_token: Some("secret-token".to_owned()),
    })
    .await?;
    let early_order = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        ReserveContext {
            session_fingerprint: "fp-early".to_owned(),
            early_access: true,
            ..Default::default()
        },
    )
    .await?;
    assert!(early_order.via_early_access);
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(9));

    // Draft (even if opens_at is past, published_at is null)
    update!(shop.drop {
        published_at: None::<laravel::time::Timestamp>,
        early_access_token: None::<String>,
    })
    .await?;
    let err = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-2"),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<DomainError>(),
        Some(DomainError::DropNotOpen)
    ));

    // Closed
    let past = laravel::now().minus(1.minute()).timestamp();
    update!(shop.drop {
        published_at: Some(laravel::now().minus(2.hours()).timestamp()),
        opens_at: laravel::now().minus(1.hour()).timestamp(),
        closed_at: Some(past),
    })
    .await?;
    let err = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-3"),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<DomainError>(),
        Some(DomainError::DropNotOpen)
    ));

    Ok(())
}

#[laravel::test]
async fn releases_stock_once_and_bundle_uses_recorded_stock_units(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(5, 25).await?;
    let pack = create_mince_pack(&shop, 10).await?;

    let mut order = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(pack.id, 2), (shop.mince.id, 3)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-1"),
    )
    .await?;
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(2));

    // Change bundle units later — release must still restore 10 per pack!
    let mut bundle = Bundle::first_where(Bundle::product_id.eq(pack.product_id))
        .await?
        .expect("bundle exists");
    update!(bundle { units: 4_i16 }).await?;

    assert!(StockLedger::release(&mut order).await?);
    assert!(!StockLedger::release(&mut order).await?);
    assert!(order.released_at.is_some());
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(25));

    Ok(())
}

#[laravel::test]
async fn fit_trims_mixed_bundle_and_singles_and_missing_component_is_sold_out(
    _app: Application,
) -> laravel::Result<()> {
    let shop = create_stocked_drop(5, 12).await?;
    let pack = create_mince_pack(&shop, 10).await?;

    // 12 mince available: 1 pack (10) + 2 singles fit (so singles cut from 3 to 2)
    let cut = StockLedger::fit(&shop.drop, &qty_map(&[(pack.id, 1), (shop.mince.id, 3)])).await?;
    assert_eq!(cut, qty_map(&[(shop.mince.id, 2)]));

    // 13 mince available: 1 pack + 3 singles fit completely
    let mut mince = shop.mince.clone();
    update!(mince {
        quantity: Some(13_i32),
        available: Some(13_i32),
    })
    .await?;
    assert!(
        StockLedger::fit(&shop.drop, &qty_map(&[(pack.id, 1), (shop.mince.id, 3)]))
            .await?
            .is_empty()
    );

    // 9 mince available: pack drops to 0, singles (4) kept
    update!(mince {
        quantity: Some(9_i32),
        available: Some(9_i32),
    })
    .await?;
    assert_eq!(
        StockLedger::fit(&shop.drop, &qty_map(&[(pack.id, 1), (shop.mince.id, 4)])).await?,
        qty_map(&[(pack.id, 0)])
    );

    // Missing component on drop treats bundle as sold out
    DropItem::query()
        .filter(DropItem::id.eq(shop.box_5kg.id))
        .delete()
        .await?;
    let err = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_10kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(31.minutes()).timestamp(),
        reserve_ctx("fp-2"),
    )
    .await
    .unwrap_err();
    match err.downcast_ref::<DomainError>() {
        Some(DomainError::InsufficientStock { available }) => {
            assert_eq!(available, &qty_map(&[(shop.box_10kg.id, 0)]));
        }
        other => panic!("expected InsufficientStock, got {other:?}"),
    }

    Ok(())
}

#[laravel::test]
async fn add_free_and_take_back_free_enforce_guards_and_restore_stock(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(5, 10).await?;

    let mut paid = StockLedger::set_aside(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1)]),
        SetAsideOrder {
            status: OrderStatus::Paid,
            customer_name: Some("Sam".to_owned()),
            ..Default::default()
        },
    )
    .await?;
    assert_eq!(paid.total, 16_000);

    // Give free bundle + mince
    StockLedger::add_free(
        &paid,
        &qty_map(&[(shop.box_10kg.id, 1), (shop.mince.id, 2)]),
        |_| Ok(()),
    )
    .await?;
    paid.refresh().await?;
    paid.load(Order::items).await?;
    assert_eq!(paid.total, 16_000);
    assert_eq!(DropItem::find_or_fail(shop.box_5kg.id).await?.available, Some(2));
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(8));

    let free_mince = paid
        .items
        .iter()
        .find(|i| i.drop_item_id == shop.mince.id && i.free)
        .expect("free mince line")
        .clone();
    assert_eq!(free_mince.unit_price, 0);

    // Take back free mince once
    assert!(StockLedger::take_back_free(&free_mince).await?);
    assert!(!StockLedger::take_back_free(&free_mince).await?);
    assert_eq!(DropItem::find_or_fail(shop.mince.id).await?.available, Some(10));

    // Released order cannot take free items
    let mut expired = StockLedger::set_aside(
        &shop.drop,
        &qty_map(&[(shop.mince.id, 1)]),
        SetAsideOrder {
            status: OrderStatus::CashOwed,
            ..Default::default()
        },
    )
    .await?;
    StockLedger::release(&mut expired).await?;
    let err = StockLedger::add_free(&expired, &qty_map(&[(shop.mince.id, 1)]), |_| Ok(()))
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<DomainError>(),
        Some(DomainError::CannotChangeOrder(_))
    ));

    check_stock_invariant(shop.drop.id).await?;
    Ok(())
}

#[laravel::test]
async fn drop_snapshot_sales_and_revenue_reflect_stock_and_orders(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(5, 25).await?;
    let pack = create_mince_pack(&shop, 10).await?;

    // Empty items serialize as `{}` when no drop exists? Verify empty drop items map serializes as `{}`.
    let empty_drop = Drop::factory().create().await?;
    let empty_stock = DropSnapshot::stock_of(&empty_drop).await?;
    let empty_json = serde_json::to_value(&empty_stock)?;
    assert_eq!(empty_json["items"], Value::Object(Default::default()));

    // Snapshot of active drop
    DropSnapshot::forget().await?;
    let snapshot = DropSnapshot::current().await?;
    let drop_view = snapshot.drop.expect("featured drop present");
    assert_eq!(drop_view.id, shop.drop.id);
    assert_eq!(drop_view.state, DropStatus::Live);
    assert!(snapshot.server_time.ends_with('Z'));
    assert!(snapshot.server_time.contains('.'));
    let mut box_item = shop.box_5kg.clone();
    box_item.load_missing(DropItem::product).await?;
    assert_eq!(snapshot.items[&box_item.product.slug].available, 5);
    assert_eq!(snapshot.items[&pack.product.slug].available, 2);
    assert_eq!(snapshot.items[&pack.product.slug].units, 10);
    assert!(!snapshot.items.contains_key("delivery"));

    // Pending order + Paid order + free item
    let _pending = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        reserve_ctx("fp-pending"),
    )
    .await?;

    let paid = StockLedger::set_aside(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1), (shop.delivery.id, 1)]),
        SetAsideOrder {
            status: OrderStatus::Paid,
            delivery_method: DeliveryMethod::Delivery,
            delivery_day: Some("2026-12-12".parse()?),
            ..Default::default()
        },
    )
    .await?;
    StockLedger::add_free(&paid, &qty_map(&[(shop.box_5kg.id, 1)]), |_| Ok(())).await?;

    let sales = DropSales::for_item(&DropItem::find_or_fail(shop.box_5kg.id).await?).await?;
    assert_eq!(sales.sold, 1);
    assert_eq!(sales.given_away, 1);
    assert_eq!(sales.at_checkout, 1);
    assert_eq!(sales.left, Some(2));
    assert_eq!(sales.revenue, 16_000);

    let revenue = DropRevenue::for_drop(&shop.drop).await?;
    assert_eq!(revenue.orders, 1);
    assert_eq!(revenue.beef, 16_000);
    assert_eq!(revenue.delivery_fees, 1_500);
    assert_eq!(revenue.revenue, 17_500);
    assert_eq!(revenue.orders_at_checkout, 1);
    assert_eq!(revenue.at_checkout, 16_000);

    let after_snapshot = DropSnapshot::current().await?;
    assert_eq!(after_snapshot.held, 1);

    Ok(())
}

#[laravel::test]
async fn reclaim_is_atomic_when_stock_is_insufficient(_app: Application) -> laravel::Result<()> {
    let shop = create_stocked_drop(1, 10).await?;

    let mut expired = StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        reserve_ctx("fp-1"),
    )
    .await?;
    StockLedger::release(&mut expired).await?;
    assert!(expired.released_at.is_some());

    // Another buyer takes the last box
    StockLedger::reserve(
        &shop.drop,
        &qty_map(&[(shop.box_5kg.id, 1)]),
        DeliveryMethod::Pickup,
        None,
        laravel::now().plus(15.minutes()).timestamp(),
        reserve_ctx("fp-2"),
    )
    .await?;

    // Direct standalone reclaim must return false AND preserve released_at
    assert!(!StockLedger::reclaim(&expired).await?);
    let fresh = Order::find_or_fail(expired.id).await?;
    assert!(fresh.released_at.is_some());

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_buyers_race_for_last_five_boxes_and_last_10kg_box() -> laravel::Result<()> {
    let env = EphemeralConcurrencyDb::create().await?;
    let app = env.app.clone();

    let (drop_id, box_id, large_box_id) = app
        .clone()
        .scope(async move || {
            let shop = create_stocked_drop(5, 10).await?;
            Ok::<_, laravel::Error>((shop.drop.id, shop.box_5kg.id, shop.box_10kg.id))
        })
        .await?;

    // Race 1: 20 buyers race for 5 x 5kg boxes
    let barrier = Arc::new(Barrier::new(20));
    let mut set = JoinSet::new();

    for buyer in 1..=20 {
        let app_i = app.clone();
        let barrier_i = Arc::clone(&barrier);
        set.spawn(async move {
            app_i
                .scope(async move || {
                    let drop = Drop::find_or_fail(drop_id).await?;
                    barrier_i.wait().await;
                    let res = StockLedger::reserve(
                        &drop,
                        &qty_map(&[(box_id, 1)]),
                        DeliveryMethod::Pickup,
                        None,
                        laravel::now().plus(15.minutes()).timestamp(),
                        reserve_ctx(&format!("buyer-5kg-{buyer}")),
                    )
                    .await;
                    Ok::<_, laravel::Error>(classify_reserve(res))
                })
                .await
        });
    }

    let mut outcomes: HashMap<&'static str, usize> = HashMap::new();
    while let Some(joined) = set.join_next().await {
        let outcome = joined.expect("task panicked")?;
        *outcomes.entry(outcome).or_insert(0) += 1;
    }
    assert_eq!(outcomes.get("held").copied().unwrap_or(0), 5);
    assert_eq!(outcomes.get("sold_out").copied().unwrap_or(0), 15);
    assert_eq!(outcomes.get("busy").copied().unwrap_or(0), 0);

    app.clone()
        .scope(async move || {
            let report = check_stock_invariant(drop_id).await?;
            assert_eq!(report[&box_id], (5, 0, 5));
            Ok::<_, laravel::Error>(())
        })
        .await?;

    // Race 2: Fresh drop with 3 x 5kg stock, 20 buyers race for 10kg box (2 units each -> 1 winner, 1 leftover)
    let (drop2_id, box2_id, large_id) = app
        .clone()
        .scope(async move || {
            let shop = create_stocked_drop(3, 10).await?;
            Ok::<_, laravel::Error>((shop.drop.id, shop.box_5kg.id, shop.box_10kg.id))
        })
        .await?;

    let barrier2 = Arc::new(Barrier::new(20));
    let mut set2 = JoinSet::new();

    for buyer in 1..=20 {
        let app_i = app.clone();
        let barrier_i = Arc::clone(&barrier2);
        set2.spawn(async move {
            app_i
                .scope(async move || {
                    let drop = Drop::find_or_fail(drop2_id).await?;
                    barrier_i.wait().await;
                    let res = StockLedger::reserve(
                        &drop,
                        &qty_map(&[(large_id, 1)]),
                        DeliveryMethod::Pickup,
                        None,
                        laravel::now().plus(15.minutes()).timestamp(),
                        reserve_ctx(&format!("buyer-10kg-{buyer}")),
                    )
                    .await;
                    Ok::<_, laravel::Error>(classify_reserve(res))
                })
                .await
        });
    }

    let mut outcomes2: HashMap<&'static str, usize> = HashMap::new();
    while let Some(joined) = set2.join_next().await {
        let outcome = joined.expect("task panicked")?;
        *outcomes2.entry(outcome).or_insert(0) += 1;
    }
    assert_eq!(outcomes2.get("held").copied().unwrap_or(0), 1);
    assert_eq!(outcomes2.get("sold_out").copied().unwrap_or(0), 19);
    assert_eq!(outcomes2.get("busy").copied().unwrap_or(0), 0);

    app.clone()
        .scope(async move || {
            let report = check_stock_invariant(drop2_id).await?;
            assert_eq!(report[&box2_id], (3, 1, 2));
            Ok::<_, laravel::Error>(())
        })
        .await?;

    // Ignore unused variable warning
    let _ = large_box_id;

    env.cleanup().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn opposite_order_carts_bundles_and_release_pay_races_never_deadlock_or_oversell() -> laravel::Result<()> {
    let env = EphemeralConcurrencyDb::create().await?;
    let app = env.app.clone();

    // Test A: 20 [box, mince] + 20 [mince, box] buyers (40 total) on 8 boxes, 12 mince -> 6 held, 34 sold out, 0 busy
    let (drop_id, box_id, mince_id) = app
        .clone()
        .scope(async move || {
            let shop = create_stocked_drop(8, 12).await?;
            Ok::<_, laravel::Error>((shop.drop.id, shop.box_5kg.id, shop.mince.id))
        })
        .await?;

    let barrier = Arc::new(Barrier::new(40));
    let mut set = JoinSet::new();

    for buyer in 1..=20 {
        let app_f = app.clone();
        let barrier_f = Arc::clone(&barrier);
        set.spawn(async move {
            app_f
                .scope(async move || {
                    let drop = Drop::find_or_fail(drop_id).await?;
                    barrier_f.wait().await;
                    let res = StockLedger::reserve(
                        &drop,
                        &qty_map(&[(box_id, 1), (mince_id, 2)]),
                        DeliveryMethod::Pickup,
                        None,
                        laravel::now().plus(15.minutes()).timestamp(),
                        reserve_ctx(&format!("fwd-{buyer}")),
                    )
                    .await;
                    Ok::<_, laravel::Error>(classify_reserve(res))
                })
                .await
        });

        let app_b = app.clone();
        let barrier_b = Arc::clone(&barrier);
        set.spawn(async move {
            app_b
                .scope(async move || {
                    let drop = Drop::find_or_fail(drop_id).await?;
                    barrier_b.wait().await;
                    let res = StockLedger::reserve(
                        &drop,
                        &qty_map(&[(mince_id, 2), (box_id, 1)]),
                        DeliveryMethod::Pickup,
                        None,
                        laravel::now().plus(15.minutes()).timestamp(),
                        reserve_ctx(&format!("bwd-{buyer}")),
                    )
                    .await;
                    Ok::<_, laravel::Error>(classify_reserve(res))
                })
                .await
        });
    }

    let mut outcomes: HashMap<&'static str, usize> = HashMap::new();
    while let Some(joined) = set.join_next().await {
        let outcome = joined.expect("task panicked")?;
        *outcomes.entry(outcome).or_insert(0) += 1;
    }
    assert_eq!(outcomes.get("held").copied().unwrap_or(0), 6);
    assert_eq!(outcomes.get("sold_out").copied().unwrap_or(0), 34);
    assert_eq!(outcomes.get("busy").copied().unwrap_or(0), 0);

    app.clone()
        .scope(async move || {
            let report = check_stock_invariant(drop_id).await?;
            assert_eq!(report[&mince_id], (12, 0, 12));
            assert_eq!(report[&box_id], (8, 2, 6));
            Ok::<_, laravel::Error>(())
        })
        .await?;

    // Test B: checkout_start::run 25 buyers racing for 10 boxes end-to-end
    let app_b = app.clone();
    let (drop2_id, box2_id) = app_b
        .clone()
        .scope(async move || {
            let fake = Arc::new(FakePaymentGateway::new());
            app_b.swap_as(fake as Arc<dyn PaymentGateway>);
            let shop = create_stocked_drop(10, 10).await?;
            Ok::<_, laravel::Error>((shop.drop.id, shop.box_5kg.id))
        })
        .await?;

    let barrier2 = Arc::new(Barrier::new(25));
    let mut set2 = JoinSet::new();
    for buyer in 1..=25 {
        let app_i = app.clone();
        let barrier_i = Arc::clone(&barrier2);
        set2.spawn(async move {
            app_i
                .scope(async move || {
                    barrier_i.wait().await;
                    let res = checkout_start::run(CheckoutRequest {
                        drop_id: drop2_id,
                        quantities: qty_map(&[(box2_id, 1)]),
                        delivery_method: DeliveryMethod::Pickup,
                        delivery_day: None,
                        session_id: format!("checkout-visitor-{buyer}"),
                        ip: format!("192.0.2.{buyer}"),
                        bot_check_token: String::new(),
                        early_access_token: None,
                        visitor: None,
                        campaign: None,
                        either_night: false,
                    })
                    .await;
                    Ok::<_, laravel::Error>(match res {
                        Ok(_) => "held",
                        Err(err) => match err.downcast_ref::<DomainError>() {
                            Some(DomainError::InsufficientStock { .. }) => "sold_out",
                            Some(DomainError::CheckoutBusy) => "busy",
                            other => panic!("unexpected checkout error: {other:?} / {err}"),
                        },
                    })
                })
                .await
        });
    }

    let mut outcomes2: HashMap<&'static str, usize> = HashMap::new();
    while let Some(joined) = set2.join_next().await {
        let outcome = joined.expect("task panicked")?;
        *outcomes2.entry(outcome).or_insert(0) += 1;
    }
    assert_eq!(outcomes2.get("held").copied().unwrap_or(0), 10);
    assert_eq!(outcomes2.get("sold_out").copied().unwrap_or(0), 15);
    assert_eq!(outcomes2.get("busy").copied().unwrap_or(0), 0);

    // Test C: Concurrent expire vs pay race (6 orders x 2 = 12 concurrent tasks)
    let order_ids: Vec<(i64, String)> = app
        .clone()
        .scope(async move || {
            let shop = create_stocked_drop(6, 6).await?;
            let mut created = Vec::new();
            for buyer in 1..=6 {
                let mut order = StockLedger::reserve(
                    &shop.drop,
                    &qty_map(&[(shop.box_5kg.id, 1)]),
                    DeliveryMethod::Pickup,
                    None,
                    laravel::now().plus(15.minutes()).timestamp(),
                    reserve_ctx(&format!("race-payer-{buyer}")),
                )
                .await?;
                let session_id = format!("cs_test_race_{buyer}");
                update!(order {
                    stripe_checkout_session_id: Some(session_id.clone()),
                })
                .await?;
                created.push((order.id, session_id));
            }
            Ok::<_, laravel::Error>(created)
        })
        .await?;

    let barrier3 = Arc::new(Barrier::new(order_ids.len() * 2));
    let mut set3 = JoinSet::new();
    for (order_id, session_id) in order_ids.clone() {
        let app_e = app.clone();
        let barrier_e = Arc::clone(&barrier3);
        set3.spawn(async move {
            app_e
                .scope(async move || {
                    let mut order = Order::find_or_fail(order_id).await?;
                    barrier_e.wait().await;
                    let _ = order_payments::mark_expired(&mut order).await?;
                    Ok::<_, laravel::Error>(())
                })
                .await
        });

        let app_p = app.clone();
        let barrier_p = Arc::clone(&barrier3);
        set3.spawn(async move {
            app_p
                .scope(async move || {
                    let mut order = Order::find_or_fail(order_id).await?;
                    let session = CheckoutSession {
                        id: session_id,
                        status: CheckoutSessionStatus::Complete,
                        payment_status: "paid".to_owned(),
                        url: None,
                        order_public_id: Some(order.public_id.to_string()),
                        payment_intent_id: Some(format!("pi_race_{order_id}")),
                        customer_name: Some("Race Buyer".to_owned()),
                        email: Some("race@example.test".to_owned()),
                        phone: None,
                        shipping_address: None,
                    };
                    barrier_p.wait().await;
                    let _ = order_payments::mark_paid(&mut order, &session).await?;
                    Ok::<_, laravel::Error>(())
                })
                .await
        });
    }

    while let Some(joined) = set3.join_next().await {
        joined.expect("task panicked")?;
    }

    app.clone()
        .scope(async move || {
            for (order_id, _) in order_ids {
                let order = Order::find_or_fail(order_id).await?;
                assert_eq!(order.status, OrderStatus::Paid);
                assert!(order.released_at.is_none());
            }
            Ok::<_, laravel::Error>(())
        })
        .await?;

    env.cleanup().await?;
    Ok(())
}

fn classify_reserve(res: laravel::Result<Order>) -> &'static str {
    match res {
        Ok(_) => "held",
        Err(err) => match err.downcast_ref::<DomainError>() {
            Some(DomainError::InsufficientStock { .. }) => "sold_out",
            Some(DomainError::CheckoutBusy) => "busy",
            other => panic!("unexpected reserve error: {other:?} / {err}"),
        },
    }
}
