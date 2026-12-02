use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sms_broadcasts", |table| {
            table.id();
            table.text("body");
            table.jsonb("audience").default(r#"{"postcodes": []}"#);
            table
                .foreign_id("drop_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.timestamp("scheduled_for").nullable().index();
            table.timestamp("started_at").nullable();
            table.timestamp("finished_at").nullable();
            table
                .foreign_id("created_by")
                .nullable()
                .references("users")
                .null_on_delete();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("sms_messages", |table| {
            table.id();
            table
                .foreign_id("subscriber_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.string("contact_phone").length(16);
            table
                .foreign_id("sms_broadcast_id")
                .nullable()
                .constrained()
                .cascade_on_delete();
            table.string("direction").length(8);
            table.string("to").length(16);
            table.string("from").length(16);
            table.text("body");
            table.string("status").length(12);
            table.string("twilio_sid").length(34).nullable().unique();
            table.small_integer("segments").nullable();
            table.integer("error_code").nullable();
            table.timestamp("sent_at").nullable();
            table.timestamp("delivered_at").nullable();
            table.timestamp("read_at").nullable();
            table.boolean("is_sign_up_confirmation").default(false);
            table.boolean("is_order_confirmation").default(false);
            table.timestamps();

            table.unique(["sms_broadcast_id", "subscriber_id"]);
            table.index(["sms_broadcast_id", "status"]);
            table.index(["direction", "read_at"]);
            table.index(["contact_phone", "created_at"]);
        })
        .await?;

    tx.query(
        "CREATE UNIQUE INDEX sms_messages_one_sign_up_confirmation ON sms_messages (subscriber_id) WHERE is_sign_up_confirmation",
    )
    .statement()
    .await?;

    tx.schema()
        .create("conversation_states", |table| {
            table.id();
            table.string("contact_phone").length(16).unique();
            table.timestamp("follow_up_at").nullable();
            table.timestamp("done_at").nullable();
            table.timestamps();
        })
        .await
}
