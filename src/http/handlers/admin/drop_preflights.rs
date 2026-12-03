use laravel::http::Redirect;
use laravel::inertia;

use crate::actions::preflight;
use crate::models::Drop;

pub async fn store(mut drop: Drop) -> laravel::Result<Redirect> {
    let report = preflight::run(&mut drop).await?;

    if report.passed {
        inertia::flash(
            "toast",
            "Ready to open: Every price, the stock, delivery and the Stripe webhook check out.",
        )?;
    } else {
        inertia::flash(
            "toast_error",
            format!("Fix before opening: {}", report.problems.join(" ")),
        )?;
    }

    Ok(Redirect::back())
}
