use laravel::db::{self, AnyTransaction};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("orders", |table| {
            table.id();
            table.ulid("public_id").unique();
            table
                .string("access_token")
                .length(16)
                .default(db::raw!("substr(md5(gen_random_uuid()::text), 1, 16)"))
                .unique();
            table.foreign_id("drop_id").constrained().restrict_on_delete();
            table.string("status").length(12);
            table.string("payment_method").length(8).default("stripe");
            table.string("delivery_method").length(8);
            table.date("delivery_day").nullable();
            table.string("customer_name").nullable();
            table.string("email").nullable();
            table.string("phone").length(32).nullable();
            table.jsonb("shipping_address").nullable();
            table.integer("total");
            table.integer("amount_refunded").default(0);
            table.string("stripe_checkout_session_id").nullable().unique();
            table.string("stripe_payment_intent_id").nullable().index();
            table.string("session_fingerprint").length(64).nullable().index();
            table.boolean("via_early_access").default(false);
            table.json("meta_visitor").nullable();
            table.string("utm_source").length(100).nullable().index();
            table.string("utm_medium").length(100).nullable();
            table.string("utm_campaign").length(150).nullable();
            table.timestamp("expires_at").nullable();
            table.timestamp("paid_at").nullable();
            table
                .foreign_id("confirmation_sms_message_id")
                .nullable()
                .references("sms_messages")
                .null_on_delete();
            table.timestamp("released_at").nullable();
            table.timestamp("fulfilled_at").nullable();
            table.timestamp("refunded_at").nullable();
            table.timestamps();

            table.index("drop_id");
            table.index(["status", "expires_at"]);
        })
        .await?;

    tx.query(
        "ALTER TABLE orders ADD CONSTRAINT orders_status_known CHECK (status IN ('pending', 'processing', 'paid', 'fulfilled', 'expired', 'failed', 'cash_owed'))",
    )
    .statement()
    .await?;

    tx.query(
        "ALTER TABLE orders ADD CONSTRAINT orders_payment_method_known CHECK (payment_method IN ('stripe', 'cash'))",
    )
    .statement()
    .await?;

    tx.query(
        "ALTER TABLE orders ADD CONSTRAINT orders_delivery_method_known CHECK (delivery_method IN ('delivery', 'pickup'))",
    )
    .statement()
    .await?;

    tx.query(
        "ALTER TABLE orders ADD CONSTRAINT orders_refund_within_total CHECK (amount_refunded <= total)",
    )
    .statement()
    .await?;

    tx.schema()
        .create("order_items", |table| {
            table.id();
            table.foreign_id("order_id").constrained().cascade_on_delete();
            table.foreign_id("drop_item_id").constrained().restrict_on_delete();
            table.foreign_id("product_id").constrained().restrict_on_delete();
            table.integer("quantity");
            table.integer("unit_price");
            table.boolean("free").default(false);
            table
                .foreign_id("stock_drop_item_id")
                .nullable()
                .references("drop_items")
                .restrict_on_delete();
            table.integer("stock_units").default(0);
            table.timestamps();

            table.index("order_id");
        })
        .await?;

    tx.query("ALTER TABLE order_items ADD CONSTRAINT order_items_quantity_positive CHECK (quantity > 0)")
        .statement()
        .await?;

    tx.query(
        "ALTER TABLE order_items ADD CONSTRAINT order_items_free_costs_nothing CHECK (NOT free OR unit_price = 0)",
    )
    .statement()
    .await?;

    tx.schema()
        .create("order_feedback", |table| {
            table.id();
            table
                .foreign_id("order_id")
                .unique()
                .constrained()
                .cascade_on_delete();
            table.small_integer("rating");
            table.text("comment").nullable();
            table.timestamps();
        })
        .await?;

    tx.query(
        "ALTER TABLE order_feedback ADD CONSTRAINT order_feedback_rating_is_one_to_five CHECK (rating BETWEEN 1 AND 5)",
    )
    .statement()
    .await?;

    Ok(())
}
