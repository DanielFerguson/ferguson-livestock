use laravel::console::{Console, command};
use laravel::db::{self, AnyTransaction};

const CUTOVER_MARKER: &str = "2026_09_28_004118_create_products_and_bundles_tables";

const REQUIRED_DOMAIN_TABLES: &[&str] = &[
    "users",
    "subscribers",
    "products",
    "bundles",
    "drops",
    "drop_items",
    "sms_broadcasts",
    "sms_messages",
    "conversation_states",
    "orders",
    "order_items",
    "order_feedback",
    "stripe_events",
    "mcp_tokens",
    "push_subscriptions",
    "notifications",
];

const INITIAL_RUST_MIGRATIONS: &[&str] = &[
    "0001_01_01_000000_create_users_table",
    "0001_01_01_000001_create_cache_table",
    "0001_01_01_000002_create_jobs_table",
    "0001_01_01_000003_create_workflow_tables",
    "2026_09_27_234507_create_subscribers_table",
    "2026_09_28_004118_create_products_and_bundles_tables",
    "2026_09_28_004119_create_drops_and_drop_items_tables",
    "2026_09_28_021204_create_sms_tables",
    "2026_09_28_045628_create_orders_tables",
    "2026_09_28_045630_create_stripe_events_table",
    "2026_10_28_091418_create_mcp_tokens_and_push_subscriptions_tables",
];

mod cache_tables {
    laravel::cache::tables!();
}

mod queue_tables {
    laravel::queue::tables!();
}

mod session_table {
    laravel::session::table!();
}

mod workflow_tables {
    laravel::workflow::tables!();
}

enum CutoverOutcome {
    FreshDatabase,
    AlreadyPrepared,
    Prepared {
        cleared_users: u64,
        recorded_migrations: usize,
    },
}

/// Upgrade an existing PHP Laravel PostgreSQL database in-place for Laravel for Rust.
///
/// Safe to run repeatedly: no-ops on fresh databases or databases already prepared for Rust.
#[command("db:prepare-rust-cutover")]
pub async fn prepare_rust_cutover(
    /// Run without interactive confirmation in production.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    if !force && laravel::config().app.env.is_production() {
        let confirmed = console
            .confirm("Prepare existing PHP Laravel database for Laravel for Rust?")
            .default(false)
            .await?;

        if !confirmed {
            console.info("Cancelled.");
            return Ok(());
        }
    }

    let outcome = db::transaction(async |tx| run_cutover(tx).await).await?;

    match outcome {
        CutoverOutcome::FreshDatabase => {
            console.info("Fresh database detected (no existing tables). Run migrate as usual.");
        }
        CutoverOutcome::AlreadyPrepared => {
            console.info("Database is already prepared for Laravel for Rust.");
        }
        CutoverOutcome::Prepared {
            cleared_users,
            recorded_migrations,
        } => {
            console.success(format!(
                "Prepared database for Laravel for Rust ({recorded_migrations} migrations reconciled, {cleared_users} legacy MFA user record(s) cleared)."
            ));
        }
    }

    Ok(())
}

async fn run_cutover(tx: &mut AnyTransaction<'_>) -> laravel::Result<CutoverOutcome> {
    if !tx.schema().has_table("products").await? {
        return Ok(CutoverOutcome::FreshDatabase);
    }

    let has_migrations = tx.schema().has_table("migrations").await?;
    if has_migrations {
        let already_recorded = db::query!(
            tx,
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE migration = {CUTOVER_MARKER})"
        )
        .scalar::<bool>()
        .await?
        .unwrap_or(false);

        if already_recorded {
            return Ok(CutoverOutcome::AlreadyPrepared);
        }
    }

    for &table in REQUIRED_DOMAIN_TABLES {
        if !tx.schema().has_table(table).await? {
            return Err(laravel::Error::msg(format!(
                "Cannot run Rust cutover: expected existing table `{table}` is missing."
            )));
        }
    }

    if !tx.schema().has_table("webauthn_credentials").await? {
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
    }

    if !tx.schema().has_table("workflow_runs").await? {
        workflow_tables::migrate(tx).await?;
    }

    // PHP Laravel stores unix-integer timestamps and different job/batch columns in these ephemeral tables.
    tx.query("DROP TABLE IF EXISTS job_batch_jobs, job_batches, failed_jobs, jobs, cache_locks, cache, sessions")
        .statement()
        .await?;

    session_table::migrate(tx).await?;
    cache_tables::migrate(tx).await?;
    queue_tables::migrate(tx).await?;

    // Clear Filament's PHP-encrypted TOTP/recovery columns so Encrypted<String> does not fail on User load.
    let cleared_users = tx
        .query(
            "UPDATE users
             SET app_authentication_secret = NULL,
                 app_authentication_recovery_codes = NULL
             WHERE app_authentication_secret IS NOT NULL
                OR app_authentication_recovery_codes IS NOT NULL",
        )
        .update()
        .await?;

    if !has_migrations {
        tx.schema()
            .create("migrations", |table| {
                table.id();
                table.string("migration");
                table.integer("batch");
            })
            .await?;
    }

    let next_batch = tx
        .query("SELECT COALESCE(MAX(batch), 0)::bigint + 1 FROM migrations")
        .scalar::<i64>()
        .await?
        .unwrap_or(1);

    let mut recorded_migrations = 0_usize;
    for &migration in INITIAL_RUST_MIGRATIONS {
        let exists = db::query!(
            tx,
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE migration = {migration})"
        )
        .scalar::<bool>()
        .await?
        .unwrap_or(false);

        if !exists {
            db::query!(
                tx,
                "INSERT INTO migrations (migration, batch) VALUES ({migration}, {next_batch})"
            )
            .insert()
            .await?;
            recorded_migrations += 1;
        }
    }

    Ok(CutoverOutcome::Prepared {
        cleared_users,
        recorded_migrations,
    })
}
