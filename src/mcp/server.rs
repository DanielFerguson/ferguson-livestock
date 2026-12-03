use std::time::Instant;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, GetPromptRequestParams, GetPromptResponse, Implementation,
    ListPromptsResult, ListResourcesResult, ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams,
    ReadResourceResponse, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::Value;

use crate::mcp::support::{McpAudit, laravel_context_from_request, token_from_context};
use crate::mcp::{prompts, resources, tools};

const SERVER_INSTRUCTIONS: &str = r#"Runs Ferguson Livestock: a small beef business that sells boxes in timed "drops", takes payment through Stripe, and talks to its customers by SMS (Twilio). There is one admin, the owner.

Conventions
- Money is integer cents (AUD). Times are in Australia/Melbourne; send ISO-8601 and leave off the offset to mean Melbourne wall-clock time.
- A drop's status is derived: Draft (not published), Announced, Scheduled (published, before it opens), Live, SoldOut, Closed. "Going live" means publishing; the drop opens at its opens_at.
- Early access: a drop can have a secret link that lets family and close friends order before it is public (enable-early-access-tool). It works on an unpublished drop, uses the same stock, and keeps working once the drop opens. Keep the drop unpublished until the public should see it. The owner shares the link themselves; never text it to the wait list.
- Stock lives on a drop's items. Raising or lowering an item's quantity never takes it below what customers have already bought or are checking out.
- A bundle is a product sold as N units of another product (10kg box = 2 × 5kg box). It has no stock of its own: put its component on the drop with a quantity, then add the bundle with its own Stripe price.
- Cash orders are only for the owner's family and friends, recorded when the owner asks (record-cash-order-tool). Never offer cash payment to customers. A cash order takes stock like a website order and stays Cash owed until the owner says the cash is in (mark-cash-received-tool).
- Free items: the owner sometimes gives a customer something extra, like a sample pack at pickup. give-free-items-tool puts it on their order at no charge, from the drop's stock, so inventory stays right; remove-free-item-tool undoes one. Only when the owner asks. Nothing is texted.
- Every paid website order is texted a confirmation (one text: their pickup times or delivery night, and a link to their order's page) when it's paid, waiting until 8am if paid in quiet hours. prepare-order-texts / send-order-texts text a drop's orders that haven't been, two steps like a broadcast.

Irreversible actions (texting subscribers, scheduling a broadcast, publishing or deleting a drop, sending a reply) are two steps. Call the matching prepare/preview tool, show the owner exactly what will happen (recipients, the message, cost, any warnings) and wait for their yes in the conversation. Only then call the action tool with the confirmation_token. Never reuse or invent a token; if anything is edited after the preview, prepare again.

Text messages
- Broadcasts get the "Ferguson Livestock:" prefix and the "Reply STOP to opt out" suffix added automatically. Replies get neither.
- Do not text between 8pm and 8am Melbourne time unless the owner has explicitly agreed to it.
- Never opt anyone back in; only the subscriber can, by texting START from their own phone.
- Write in the owner's plain, friendly, no-hype voice. Keep texts short and under 640 characters."#;

#[derive(Clone)]
pub struct FergusonLivestockServer {
    tool_router: ToolRouter<Self>,
}

impl Default for FergusonLivestockServer {
    fn default() -> Self {
        Self::new()
    }
}

impl FergusonLivestockServer {
    pub fn new() -> Self {
        let mut router = ToolRouter::new();
        router.merge(tools::overview::router());
        router.merge(tools::drops::router());
        router.merge(tools::orders::router());
        router.merge(tools::broadcasts::router());
        router.merge(tools::conversations::router());
        router.merge(tools::subscribers::router());
        router.merge(tools::stripe::router());

        Self { tool_router: router }
    }
}

impl ServerHandler for FergusonLivestockServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_server_info(Implementation::new("Ferguson Livestock", "1.0.0"))
        .with_instructions(SERVER_INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tool_router.list_all()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tool_router.get(name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let started = Instant::now();
        let tool_name = request.name.to_string();
        let raw_args = Value::Object(request.arguments.clone().unwrap_or_default());
        let token = token_from_context(&context);
        let laravel_ctx = laravel_context_from_request(&context);

        let tcc = ToolCallContext::new(self, request, context);
        let fut = self.tool_router.call(tcc);
        let result = match laravel_ctx {
            Some(ctx) => ctx.scope(fut).await,
            None => fut.await,
        };
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        let outcome = match &result {
            Ok(CallToolResponse::Complete(res)) if res.is_error == Some(true) => "tool_error",
            Ok(_) => "ok",
            Err(_) => "protocol_error",
        };
        McpAudit::record_with_duration(&tool_name, &raw_args, outcome, Some(duration_ms), token.as_ref());

        result
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(resources::list_resources())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let laravel_ctx = laravel_context_from_request(&context);
        let fut = resources::read_resource(&request.uri);
        let res = match laravel_ctx {
            Some(ctx) => ctx.scope(fut).await,
            None => fut.await,
        };
        res.map(Into::into)
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        Ok(prompts::list_prompts())
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        let laravel_ctx = laravel_context_from_request(&context);
        let fut = prompts::get_prompt(request);
        let res = match laravel_ctx {
            Some(ctx) => ctx.scope(fut).await,
            None => fut.await,
        };
        res.map(Into::into)
    }
}
