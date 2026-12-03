use laravel::console::{Console, command};
use laravel::time::{Dates, ToSpan};

use crate::models::{McpToken, User};

/// Create a bearer token that lets an AI client use the MCP server as the admin.
#[command("mcp:create-token", visible_alias = "mcp:token")]
pub async fn create_mcp_token(
    /// What the token is for, e.g. "Claude Code on my laptop".
    name: String,
    /// Expire the token after this many days.
    #[arg(long)]
    days: Option<i64>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let Some(admin) = User::admin().await? else {
        console.error("There is no admin user. Set SHOP_ADMIN_EMAIL and run the AdminUserSeeder first.");
        return Ok(1);
    };

    if let Some(d) = days
        && d < 1
    {
        console.error("--days must be a whole number of days, 1 or more.");
        return Ok(1);
    }

    let trimmed = name.trim();
    if trimmed.is_empty() {
        console.error("Give the token a name.");
        return Ok(1);
    }

    let expires_at = days.map(|d| laravel::now().plus(d.days()).timestamp());
    let (token, plain_text) = McpToken::issue(&admin, trimmed, expires_at).await?;

    console.info(format!(
        "Created token #{} for {}. It is shown once; store it now:",
        token.id, admin.email
    ));
    console.line(plain_text);

    Ok(0)
}
