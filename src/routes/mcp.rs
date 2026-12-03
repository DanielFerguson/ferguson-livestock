use laravel::prelude::*;

pub fn routes(route: &mut Router) {
    crate::http::handlers::mcp::routes(route);
}
