//! Purpose: Midtrans webhook routes and channel setup. STUB: replaced by the midtrans port.
//! Caller: lib.rs.
//! Dependencies: relay-core, relay-midtrans.
//! Main functions: Midtrans::from_env, Midtrans::router.
//! Side effects: Opens channel databases.

use anyhow::Result;
use axum::Router;
use relay_core::{Channel, Relay};
use std::path::Path;

/// Midtrans protocol state shared by its webhook handlers.
#[derive(Clone, Default)]
pub struct Midtrans {}

impl Midtrans {
    /// Opens one channel per configured mode. Unconfigured modes are skipped.
    pub async fn from_env(_data_dir: &Path) -> Result<(Self, Vec<Channel>)> {
        Ok((Self::default(), Vec::new()))
    }

    /// Webhook routes under /webhooks/midtrans.
    pub fn router(self) -> Router<Relay> {
        Router::new()
    }
}
