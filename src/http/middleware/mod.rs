pub mod authenticate_mcp_token;
mod handle_inertia_requests;
pub mod marketing_response_cache;
pub mod prevent_indexing;
pub mod redirect_short_domain;
pub mod remember_ad_campaign;
pub mod remember_meta_ad_click;
pub mod remove_trailing_slash;
pub mod require_admin;
pub mod require_passkey;
pub mod security_headers;
pub mod validate_twilio_signature;

pub use handle_inertia_requests::HandleInertiaRequests;
