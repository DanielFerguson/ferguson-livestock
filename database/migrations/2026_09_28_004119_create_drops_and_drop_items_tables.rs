use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("drops", |table| {
            table.id();
            table.string("name");
            table.timestamp("opens_at").index();
            table.timestamp("closes_at").nullable();
            table.timestamp("closed_at").nullable();
            table.timestamp("published_at").nullable();
            table.timestamp("announced_at").nullable();
            table.string("early_access_token").length(64).nullable().unique();
            table.jsonb("delivery_days").default("[]");
            table.timestamp("preflight_ran_at").nullable();
            table.jsonb("preflight_report").nullable();
            table.timestamps();
        })
        .await?;

    tx.query(
        "ALTER TABLE drops ADD CONSTRAINT drops_closes_after_opening CHECK (closes_at IS NULL OR closes_at > opens_at)",
    )
    .statement()
    .await?;

    tx.schema()
        .create("drop_items", |table| {
            table.id();
            table.foreign_id("drop_id").constrained().cascade_on_delete();
            table.foreign_id("product_id").constrained().restrict_on_delete();
            table.integer("price");
            table.string("stripe_price_id");
            table.integer("quantity").nullable();
            table.integer("available").nullable();
            table.small_integer("max_per_order").default(10);
            table.timestamps();

            table.unique(["drop_id", "product_id"]);
        })
        .await?;

    tx.query(
        "ALTER TABLE drop_items ADD CONSTRAINT drop_items_stock_bounds CHECK ((quantity IS NULL AND available IS NULL) OR (quantity IS NOT NULL AND available IS NOT NULL AND available >= 0 AND available <= quantity))",
    )
    .statement()
    .await?;

    tx.query("ALTER TABLE drop_items ADD CONSTRAINT drop_items_price_positive CHECK (price >= 0)")
        .statement()
        .await?;

    tx.query(
        "ALTER TABLE drop_items ADD CONSTRAINT drop_items_max_per_order_positive CHECK (max_per_order >= 1)",
    )
    .statement()
    .await?;

    Ok(())
}
