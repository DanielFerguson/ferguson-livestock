use laravel::console::{Console, command};

use crate::http::middleware::marketing_response_cache;

/// Clear the cached marketing storefront pages.
#[command("response-cache:clear")]
pub async fn response_cache_clear(console: &mut Console) -> laravel::Result<()> {
    marketing_response_cache::clear().await?;
    console.success("Marketing response cache cleared.");
    Ok(())
}
