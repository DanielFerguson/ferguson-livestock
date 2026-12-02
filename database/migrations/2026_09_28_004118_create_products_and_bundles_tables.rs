use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("products", |table| {
            table.id();
            table.string("slug").unique();
            table.string("name");
            table.text("description");
            table.string("type").length(16);
            table
                .foreign_id("stock_product_id")
                .nullable()
                .references("products")
                .restrict_on_delete();
            table.small_integer("stock_units").default(1);
            table.jsonb("box_details").nullable();
            table.small_integer("sort").default(0);
            table.timestamps();
        })
        .await?;

    tx.query(
        "ALTER TABLE products ADD CONSTRAINT products_type_check CHECK (type IN ('box', 'extra', 'delivery'))",
    )
    .statement()
    .await?;

    tx.schema()
        .create("bundles", |table| {
            table.id();
            table
                .foreign_id("product_id")
                .unique()
                .references("products")
                .cascade_on_delete();
            table
                .foreign_id("component_product_id")
                .references("products")
                .restrict_on_delete();
            table.small_integer("units");
            table.timestamps();
        })
        .await?;

    tx.query("ALTER TABLE bundles ADD CONSTRAINT bundles_units_positive CHECK (units >= 1)")
        .statement()
        .await?;

    tx.query(
        "ALTER TABLE bundles ADD CONSTRAINT bundles_not_its_own_component CHECK (product_id <> component_product_id)",
    )
    .statement()
    .await?;

    Ok(())
}
