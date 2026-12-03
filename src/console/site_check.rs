use laravel::console::{Console, command};

use crate::support::live_site_check::LiveSiteCheck;

/// Check a deployed copy of the site keeps every URL, redirect and SEO signal.
#[command("site:check")]
pub async fn site_check(
    /// The deployed site, e.g. https://fergusonlivestock.com.au.
    url: String,
    /// Expect every page to be hidden from search engines.
    #[arg(long)]
    staging: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let checks = LiveSiteCheck::new(url, staging).run().await;

    console.table(
        ["", "Check", "Detail"],
        checks.iter().map(|check| {
            [
                if check.passed { "✓" } else { "✗" },
                check.check.as_str(),
                check.detail.as_str(),
            ]
        }),
    );

    let total = checks.len();
    let failed = checks.iter().filter(|check| !check.passed).count();

    if failed > 0 {
        console.error(format!("{failed} of {total} checks failed."));
        return Ok(1);
    }

    console.info(format!("All {total} checks passed."));

    Ok(0)
}
