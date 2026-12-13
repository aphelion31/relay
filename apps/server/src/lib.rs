//! Purpose: Compose the relay: settings and channels from the environment, then one router.
//! Caller: main.rs and the integration tests under tests/.
//! Dependencies: config.rs, routes/{api,doku,midtrans}.rs, relay-core, relay-web.
//! Main functions: from_env, router.
//! Side effects: from_env reads the environment and opens the channel databases.

pub mod config;
pub mod routes;

use anyhow::{Result, bail};
use axum::{Router, extract::DefaultBodyLimit, http::StatusCode, routing::get};
use relay_core::Relay;
use routes::{doku::Doku, midtrans::Midtrans};

/// Largest request body accepted on any route.
const BODY_LIMIT: usize = 256 * 1024;

/// Builds the relay and its router from environment variables.
pub async fn from_env() -> Result<(Relay, Router)> {
    let (database_url, schema_prefix) = config::database()?;
    let (doku, mut channels) = Doku::from_env(&database_url, &schema_prefix).await?;
    let (midtrans, more) = Midtrans::from_env(&database_url, &schema_prefix).await?;
    channels.extend(more);
    if channels.is_empty() {
        bail!("Configure at least one channel: DOKU_* or MIDTRANS_* for sandbox or production");
    }
    let relay = Relay::new(config::settings(&channels)?, channels);
    Ok((relay.clone(), router(relay, doku, midtrans)))
}

/// Webhooks, JSON admin API and the dashboard behind one origin.
pub fn router(relay: Relay, doku: Doku, midtrans: Midtrans) -> Router {
    Router::new()
        .route("/health", get(|| async { StatusCode::NO_CONTENT }))
        .merge(doku.router())
        .merge(midtrans.router())
        .nest("/api", routes::api::router(relay.clone()))
        .with_state(relay.clone())
        .merge(relay_web::router(relay))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}
