use std::sync::{Arc, OnceLock};

use laravel::axum::body::Body;
use laravel::axum::http::header::{ACCEPT, CONTENT_TYPE};
use laravel::axum::http::{HeaderValue, Method};
use laravel::prelude::*;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::config::services::McpConfig;
use crate::http::middleware::authenticate_mcp_token::{authenticate_mcp_token, throttle_mcp};
use crate::mcp::server::FergusonLivestockServer;

static MCP_SERVICE: OnceLock<StreamableHttpService<FergusonLivestockServer, NeverSessionManager>> = OnceLock::new();

fn mcp_service() -> &'static StreamableHttpService<FergusonLivestockServer, NeverSessionManager> {
    MCP_SERVICE.get_or_init(|| {
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .disable_allowed_hosts();

        StreamableHttpService::new(
            || Ok(FergusonLivestockServer::new()),
            Arc::new(NeverSessionManager::default()),
            config,
        )
    })
}

pub fn routes(route: &mut Router) {
    route.middleware((authenticate_mcp_token, throttle_mcp)).group(|route| {
        route.any("/mcp/ferguson", handle);
    });
}

pub async fn handle(request: Request) -> Response {
    if !laravel::config().section::<McpConfig>().enabled {
        return Response::new((StatusCode::NOT_FOUND, "Not Found"));
    }

    let mut http_req = request.into_http();
    if let Some(ctx) = laravel::context::Context::current() {
        http_req.extensions_mut().insert(ctx);
    }

    // Ensure JSON-only clients (e.g. `postJson` / standard HTTP JSON-RPC callers) are served cleanly
    // by rmcp's StreamableHttpService when `json_response` is enabled, while preserving rejections
    // for non-JSON Accept headers.
    if http_req.method() == Method::POST {
        let accepts = http_req
            .headers()
            .get_all(ACCEPT)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join(", ");

        let has_json = accepts.to_ascii_lowercase().contains("application/json") || accepts.contains("*/*");
        let has_sse = accepts.to_ascii_lowercase().contains("text/event-stream");

        if (accepts.is_empty() || has_json) && !has_sse {
            http_req
                .headers_mut()
                .insert(ACCEPT, HeaderValue::from_static("application/json, text/event-stream"));
        }

        if !http_req.headers().contains_key(CONTENT_TYPE) {
            http_req
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        }
    }

    let response = mcp_service().handle(http_req).await;
    Response::from_http(response.map(Body::new))
}
