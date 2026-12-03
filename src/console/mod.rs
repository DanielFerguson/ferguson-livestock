pub mod admin_enroll;
pub mod create_mcp_token;
pub mod prepare_rust_cutover;
pub mod response_cache_clear;
pub mod revoke_mcp_token;
pub mod run_preflights;
pub mod send_scheduled_broadcasts;
pub mod site_check;
pub mod sweep_orders;

use laravel::schedule::{self, Schedule};

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    // Cloud wakes the app for every scheduled run, so these run hourly; workflows handle exact timing.
    schedule
        .command("drops:preflight")
        .hourly()
        .on_one_runner()
        .without_overlapping();
    schedule
        .command("sms:send-scheduled")
        .hourly()
        .on_one_runner()
        .without_overlapping();
    schedule
        .command("orders:sweep")
        .hourly()
        .on_one_runner()
        .without_overlapping();
    schedule
        .command("workflow:recover")
        .hourly()
        .on_one_runner()
        .without_overlapping();

    // Keep failed jobs and finished workflow runs for 30 days before pruning.
    schedule.command("queue:flush --hours=720").daily().on_one_runner();
    schedule.command("workflow:prune --hours=720").daily().on_one_runner();
}
