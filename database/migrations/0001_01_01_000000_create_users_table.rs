use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.string("name");
            table.string("email").unique();
            table.timestamp("email_verified_at").nullable();
            table.string("password");
            table.remember_token();
            table.text("app_authentication_secret").nullable();
            table.text("app_authentication_recovery_codes").nullable();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("sessions", |table| {
            table.string("id").primary();
            table.big_integer("user_id").nullable().index();
            table.string("ip_address").length(45).nullable();
            table.text("user_agent").nullable();
            table.long_text("payload");
            table.timestamp("last_activity").index();
        })
        .await?;

    tx.schema()
        .create("webauthn_credentials", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("name");
            table.string("credential_id").unique();
            table.jsonb("passkey_json");
            table.timestamp("last_used_at").nullable();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("notifications", |table| {
            table.uuid("id").primary();
            table.string("type");
            table.morphs("notifiable");
            table.jsonb("data");
            table.timestamp("read_at").nullable();
            table.timestamps();
        })
        .await
}
