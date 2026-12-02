use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("subscribers", |table| {
            table.id();
            table.string("first_name").length(60).nullable();
            table.string("phone").length(16).unique();
            table.string("postcode").length(4).nullable();
            table.timestamp("consented_at");
            table.string("consent_source");
            table.text("consent_wording");
            table.string("consent_ip").length(45).nullable();
            table.timestamp("unsubscribed_at").nullable();
            table.string("utm_source").length(100).nullable().index();
            table.string("utm_medium").length(100).nullable();
            table.string("utm_campaign").length(150).nullable();
            table.timestamps();
        })
        .await
}
