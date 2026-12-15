//! Purpose: Midtrans webhook routes and channel setup.
//! Caller: lib.rs and integration tests.
//! Dependencies: relay-core, relay-midtrans, axum.
//! Main functions: Midtrans::from_env, Midtrans::open, Midtrans::router.
//! Side effects: Opens channel databases and stores verified notifications.

use anyhow::{Result, bail};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Extension, State},
    http::{HeaderValue, StatusCode},
    routing::post,
};
use relay_core::{Channel, Forward, Incoming, Job, Mode, Provider, Relay};
use serde_json::json;

#[derive(Clone, Default)]
pub struct Midtrans {
    keys: Vec<(Mode, String)>,
}

impl Midtrans {
    pub async fn from_env(database_url: &str, schema_prefix: &str) -> Result<(Self, Vec<Channel>)> {
        let mut configs = Vec::new();
        for mode in [Mode::Production, Mode::Sandbox] {
            let prefix = format!("MIDTRANS_{}", mode.name().to_uppercase());
            let server = crate::config::optional(&format!("{prefix}_SERVER_KEY"));
            let encryption = crate::config::optional(&format!("{prefix}_ENCRYPTION_KEY"));
            match (server, encryption) {
                (None, None) => {}
                (Some(server), Some(encryption)) => configs.push((
                    mode,
                    server,
                    crate::config::encryption_key(
                        &format!("{prefix}_ENCRYPTION_KEY"),
                        &encryption,
                    )?,
                )),
                _ => bail!("{prefix} requires both SERVER_KEY and ENCRYPTION_KEY"),
            }
        }
        Self::open(database_url, schema_prefix, configs).await
    }

    pub async fn open(
        database_url: &str,
        schema_prefix: &str,
        configs: impl IntoIterator<Item = (Mode, String, [u8; 32])>,
    ) -> Result<(Self, Vec<Channel>)> {
        let configs: Vec<_> = configs.into_iter().collect();
        for (i, (mode, key, encryption)) in configs.iter().enumerate() {
            if key.is_empty() {
                bail!("Midtrans signature key (MIDTRANS_*_SERVER_KEY) cannot be empty");
            }
            if configs[..i]
                .iter()
                .any(|(m, k, e)| m == mode || k == key || e == encryption)
            {
                bail!("Midtrans modes, signature keys and encryption keys must be distinct");
            }
        }
        let mut keys = Vec::new();
        let mut channels = Vec::new();
        for (mode, key, encryption) in configs {
            channels.push(
                Channel::open(
                    Provider::Midtrans,
                    mode,
                    database_url,
                    schema_prefix,
                    encryption,
                    MidtransForward,
                )
                .await?
                .with_endpoints([("HTTP Notification", "/webhooks/midtrans")]),
            );
            keys.push((mode, key));
        }
        keys.sort_by_key(|(mode, _)| if *mode == Mode::Production { 0 } else { 1 });
        Ok((Self { keys }, channels))
    }

    pub fn router(self) -> Router<Relay> {
        Router::new()
            .route("/webhooks/midtrans", post(webhook))
            .route("/api/v1/webhooks/midtrans", post(webhook))
            .layer(Extension(self))
    }
}

async fn webhook(
    State(relay): State<Relay>,
    Extension(midtrans): Extension<Midtrans>,
    body: Bytes,
) -> (StatusCode, Json<serde_json::Value>) {
    let response = |status, message| (status, Json(json!({"message": message})));
    // Parse even when no keys are configured so malformed payloads stay 400.
    if !serde_json::from_slice::<serde_json::Value>(&body).is_ok_and(|v| v.is_object()) {
        return response(StatusCode::BAD_REQUEST, "invalid payload");
    }
    for (mode, key) in &midtrans.keys {
        match relay_midtrans::verify(&body, key) {
            Ok(n) => {
                let incoming = Incoming {
                    profile: "payment".into(),
                    identity: n.identity,
                    external_id: n.transaction_id,
                    reference: n.order_id,
                    status: Some(n.transaction_status),
                    amount: Some(n.gross_amount),
                    customer: if !n.customer_name.is_empty() {
                        Some(n.customer_name)
                    } else if !n.customer_email.is_empty() {
                        Some(n.customer_email)
                    } else {
                        None
                    },
                };
                let Some(channel) = relay.channel(Provider::Midtrans, *mode) else {
                    return response(StatusCode::INTERNAL_SERVER_ERROR, "failed");
                };
                return match channel.accept(&incoming, &body).await {
                    Ok(_) => response(StatusCode::OK, "ok"),
                    Err(_) => response(StatusCode::INTERNAL_SERVER_ERROR, "failed"),
                };
            }
            Err(relay_midtrans::Invalid::Input) => {
                return response(StatusCode::BAD_REQUEST, "invalid payload");
            }
            Err(relay_midtrans::Invalid::Signature) => {}
        }
    }
    response(StatusCode::UNAUTHORIZED, "invalid signature")
}

struct MidtransForward;
impl Forward for MidtransForward {
    fn headers(&self, job: &Job, _path: &str, _timestamp: &str) -> Vec<(&'static str, String)> {
        let mut headers = vec![
            ("x-forwarded-by", "midtrans-forwarder".into()),
            ("accept", "application/json".into()),
        ];
        if job
            .reference
            .bytes()
            .all(|b| b.is_ascii_graphic() || b == b' ')
            && HeaderValue::from_str(&job.reference).is_ok()
        {
            headers.push(("x-midtrans-order-id", job.reference.clone()));
        }
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&job.body)
            && let Some(status) = value
                .get("transaction_status")
                .and_then(|v| v.as_str())
                .filter(|s| {
                    s.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                        && HeaderValue::from_str(s).is_ok()
                })
        {
            headers.push(("x-midtrans-transaction-status", status.to_owned()));
        }
        headers
    }
}
