use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("stripe_events", |table| {
            table.string("id").primary();
            table.string("type").index();
            table.jsonb("payload");
            table.timestamp("received_at");
            table.timestamp("processed_at").nullable().index();
            table.integer("attempts").default(0);
            table.text("last_error").nullable();
        })
        .await
}
