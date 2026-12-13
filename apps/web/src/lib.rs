//! Purpose: Server-rendered dashboard: HTMX pages built from Basecoat components. STUB.
//! Caller: apps/server mounts router at the origin root.
//! Dependencies: relay-core.
//! Main functions: router.
//! Side effects: None.

use axum::Router;
use relay_core::Relay;

/// Dashboard pages, HTMX fragments and embedded static assets.
pub fn router(_relay: Relay) -> Router {
    Router::new()
}
