use laravel::console::{Console, command};
use laravel::model::update;

use crate::models::McpToken;

/// Revoke one MCP token by id or name, or all of them.
#[command("mcp:revoke-token", visible_alias = "mcp:revoke")]
pub async fn revoke_mcp_token(
    /// The token id shown when it was created, or its name.
    target: Option<String>,
    /// Revoke every active token.
    #[arg(long)]
    all: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let now = laravel::now().timestamp();

    if all {
        let count = update!(McpToken::query().filter(McpToken::revoked_at.is_null()) {
            revoked_at: Some(now),
        })
        .await?;

        console.info(format!("Revoked {count} token(s)."));
        return Ok(0);
    }

    let Some(target) = target.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) else {
        console.error("Give a token id or name, or pass --all.");

        let active = McpToken::query()
            .filter(McpToken::revoked_at.is_null())
            .order_by(McpToken::id)
            .get()
            .await?;

        for token in active {
            let last_used = token
                .last_used_at
                .map(|ts| ts.to_string())
                .unwrap_or_else(|| "never".to_owned());
            console.line(format!("#{}  {}  last used {}", token.id, token.name, last_used));
        }

        return Ok(1);
    };

    let count = if let Ok(id) = target.parse::<i64>() {
        update!(McpToken::query().filter(McpToken::revoked_at.is_null() & McpToken::id.eq(id)) {
            revoked_at: Some(now),
        })
        .await?
    } else {
        update!(McpToken::query().filter(McpToken::revoked_at.is_null() & McpToken::name.eq(target.clone())) {
            revoked_at: Some(now),
        })
        .await?
    };

    if count == 0 {
        console.error(format!("No active token matching {target}."));
        return Ok(1);
    }

    console.info(format!("Revoked {count} token(s) matching {target}."));

    Ok(0)
}
