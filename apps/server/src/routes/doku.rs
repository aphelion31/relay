//! Purpose: DOKU webhook routes and channel setup. STUB: replaced by the doku port.
//! Caller: lib.rs.
//! Dependencies: relay-core, relay-doku.
//! Main functions: Doku::from_env, Doku::router.
//! Side effects: Opens channel databases.

use anyhow::Result;
use axum::Router;
use relay_core::{Channel, Relay};
use std::path::Path;

/// DOKU protocol state shared by its webhook handlers.
#[derive(Clone, Default)]
pub struct Doku {}

impl Doku {
    /// Opens one channel per configured mode. Unconfigured modes are skipped.
    pub async fn from_env(_data_dir: &Path) -> Result<(Self, Vec<Channel>)> {
        Ok((Self::default(), Vec::new()))
    }

    /// Webhook routes under /webhooks/doku.
    pub fn router(self) -> Router<Relay> {
        Router::new()
    }
}
