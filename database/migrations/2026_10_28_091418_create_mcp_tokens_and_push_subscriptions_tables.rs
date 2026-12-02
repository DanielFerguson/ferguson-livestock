use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("mcp_tokens", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("name");
            table.string("token_hash").length(64).unique();
            table.timestamp("last_used_at").nullable();
            table.timestamp("expires_at").nullable();
            table.timestamp("revoked_at").nullable();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("push_subscriptions", |table| {
            table.id();
            table.morphs("subscribable");
            table.string("endpoint").length(500).unique();
            table.string("public_key").nullable();
            table.string("auth_token").nullable();
            table.string("content_encoding").nullable();
            table.timestamps();
        })
        .await
}
