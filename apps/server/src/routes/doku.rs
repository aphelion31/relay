//! Purpose: DOKU webhook routes and channel setup.
//! Caller: lib.rs and integration tests.
//! Dependencies: relay-core, relay-doku, config.
//! Main functions: Doku::from_env, Doku::router, receive.
//! Side effects: Opens channel databases and records verified notifications.

use crate::{
    config::{encryption_key, optional},
    routes::api::ApiError,
};
use anyhow::{Context, Result, anyhow, bail};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{OriginalUri, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use relay_core::{Channel, Forward, Incoming, Job, Mode, Provider, Relay};
use relay_doku::{self as snap, Profile};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

const VA_PATH: &str = "/v1/transfer-va/payment";
const VA_V11_PATH: &str = "/v1.1/transfer-va/payment";
const DEBIT_PATH: &str = "/v1.0/debit/notify";
const QRIS_PATH: &str = "/v1.0/qr/qr-mpm-notify";
const TOKEN_PATH: &str = "/v1.0/access-token/b2b";
const B2B_ENV_KEYS: [&str; 4] = [
    "DOKU_PUBLIC_KEY_FILE",
    "MERCHANT_PRIVATE_KEY_FILE",
    "MERCHANT_PUBLIC_KEY_FILE",
    "CLIENT_KEY",
];

#[derive(Clone)]
struct Environment {
    partner_id: Arc<str>,
    secret: Arc<str>,
    b2b: Option<Arc<snap::TokenAuthority>>,
}
#[derive(Clone, Default)]
pub struct Doku {
    environments: BTreeMap<Mode, Environment>,
}

/// PEM material for the optional SNAP B2B authority.
pub struct B2bKeys<'a> {
    pub client_key: &'a str,
    pub doku_public: &'a [u8],
    pub merchant_private: &'a [u8],
    pub merchant_public: &'a [u8],
}

impl Doku {
    #[allow(clippy::too_many_arguments)]
    pub async fn add_channel(
        &mut self,
        mode: Mode,
        database_url: &str,
        schema_prefix: &str,
        partner_id: String,
        secret: String,
        key: [u8; 32],
        b2b: Option<B2bKeys<'_>>,
    ) -> Result<Channel> {
        let authority = if let Some(keys) = b2b {
            for id in [keys.client_key, partner_id.as_str()] {
                if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_graphic()) {
                    bail!("B2B client and merchant IDs must be visible ASCII");
                }
            }
            Some(Arc::new(
                snap::TokenAuthority::new(
                    keys.client_key,
                    &partner_id,
                    mode.name(),
                    keys.doku_public,
                    keys.merchant_private,
                    keys.merchant_public,
                )
                .map_err(|_| anyhow!("Invalid DOKU B2B RSA key or mismatched merchant key pair"))?,
            ))
        } else {
            None
        };
        let mut endpoints = Vec::new();
        let root = format!("/webhooks/doku/{}", mode.name());
        if authority.is_some() {
            endpoints.push(("Token URL B2B", format!("{root}{TOKEN_PATH}")));
        }
        for (label, path) in [
            ("Virtual Account", VA_PATH),
            ("Virtual Account v1.1", VA_V11_PATH),
            ("Direct Debit / E-wallet", DEBIT_PATH),
            ("QRIS MPM", QRIS_PATH),
        ] {
            endpoints.push((label, format!("{root}{path}")));
        }
        let forward = DokuForward {
            partner_id: partner_id.clone(),
            secret: secret.clone(),
        };
        let channel = Channel::open(
            Provider::Doku,
            mode,
            database_url,
            schema_prefix,
            key,
            forward,
        )
        .await?
        .with_endpoints(endpoints);
        self.environments.insert(
            mode,
            Environment {
                partner_id: partner_id.into(),
                secret: secret.into(),
                b2b: authority,
            },
        );
        Ok(channel)
    }
    pub async fn from_env(database_url: &str, schema_prefix: &str) -> Result<(Self, Vec<Channel>)> {
        let mut doku = Self::default();
        let mut channels = Vec::new();
        let mut previous: Option<([u8; 32], String)> = None;
        for mode in Mode::ALL {
            let prefix = format!("DOKU_{}", mode.name().to_uppercase());
            let b2b = B2B_ENV_KEYS.map(|suffix| optional(&format!("{prefix}_B2B_{suffix}")));
            let [partner, secret, key] = ["CLIENT_ID", "SECRET_KEY", "ENCRYPTION_KEY"]
                .map(|suffix| optional(&format!("{prefix}_{suffix}")));
            let (partner, secret, key) = match (partner, secret, key) {
                (Some(partner), Some(secret), Some(key)) => (partner, secret, key),
                (None, None, None) if b2b.iter().all(Option::is_none) => continue,
                _ => bail!("Complete CLIENT_ID, SECRET_KEY and ENCRYPTION_KEY for {prefix}"),
            };
            let key = encryption_key(&format!("{prefix}_ENCRYPTION_KEY"), &key)?;
            if previous
                .as_ref()
                .is_some_and(|(old_key, old_secret)| *old_key == key || *old_secret == secret)
            {
                bail!("Use distinct DOKU secrets and encryption keys for Sandbox and Production");
            }
            previous = Some((key, secret.clone()));
            let [doku_key, private, public, client] = b2b;
            let material = match (doku_key, private, public) {
                (None, None, None) if client.is_none() => None,
                (Some(doku_key), Some(private), Some(public)) => {
                    let read = |file: String, suffix| -> Result<Vec<u8>> {
                        if file.trim_start().starts_with("-----BEGIN ") {
                            Ok(file.replace("\\n", "\n").into_bytes())
                        } else {
                            std::fs::read(file)
                                .with_context(|| format!("Read {prefix}_B2B_{suffix}"))
                        }
                    };
                    Some((
                        read(doku_key, B2B_ENV_KEYS[0])?,
                        read(private, B2B_ENV_KEYS[1])?,
                        read(public, B2B_ENV_KEYS[2])?,
                        client.unwrap_or_else(|| partner.clone()),
                    ))
                }
                _ => bail!("Set all three B2B key file paths for {prefix}"),
            };
            let keys = material.as_ref().map(|(d, p, u, c)| B2bKeys {
                client_key: c,
                doku_public: d,
                merchant_private: p,
                merchant_public: u,
            });
            channels.push(
                doku.add_channel(
                    mode,
                    database_url,
                    schema_prefix,
                    partner,
                    secret,
                    key,
                    keys,
                )
                .await
                .with_context(|| format!("Configure B2B keys for {prefix}"))?,
            );
        }
        Ok((doku, channels))
    }
    fn environment(&self, mode: Mode) -> Result<&Environment, ApiError> {
        self.environments.get(&mode).ok_or_else(ApiError::missing)
    }
    pub fn router(self) -> Router<Relay> {
        Router::new()
            .route(
                "/webhooks/doku/{mode}/v1.0/access-token/b2b",
                post(issue_b2b),
            )
            .route(
                "/webhooks/doku/{mode}/v1/transfer-va/payment",
                post(virtual_account),
            )
            .route(
                "/webhooks/doku/{mode}/v1.1/transfer-va/payment",
                post(virtual_account),
            )
            .route("/webhooks/doku/{mode}/v1.0/debit/notify", post(debit))
            .route("/webhooks/doku/{mode}/v1.0/qr/qr-mpm-notify", post(qris))
            .layer(Extension(self))
    }
}
struct DokuForward {
    partner_id: String,
    secret: String,
}
impl Forward for DokuForward {
    fn headers(&self, job: &Job, path: &str, timestamp: &str) -> Vec<(&'static str, String)> {
        vec![
            ("x-timestamp", timestamp.into()),
            ("x-partner-id", self.partner_id.clone()),
            ("x-client-key", self.partner_id.clone()),
            ("x-external-id", job.external_id.clone()),
            (
                "x-signature",
                snap::sign_symmetric("POST", path, "", &job.body, timestamp, &self.secret),
            ),
            ("x-doku-external-id", job.external_id.clone()),
            ("x-doku-profile", job.profile.clone()),
        ]
    }
}

async fn virtual_account(
    State(relay): State<Relay>,
    Extension(doku): Extension<Doku>,
    Path(mode): Path<Mode>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let profile = if uri.path().ends_with(VA_V11_PATH) {
        Profile::VirtualAccountV11
    } else {
        Profile::VirtualAccount
    };
    receive(&relay, &doku, mode, uri.path(), &headers, &body, profile).await
}

async fn issue_b2b(
    Extension(doku): Extension<Doku>,
    Path(mode): Path<Mode>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let environment = doku.environment(mode)?;
    let authority = environment.b2b.as_ref().ok_or_else(ApiError::missing)?;
    let now = chrono::Utc::now();
    let mut response = match authority.issue(&headers, &body, now) {
        Ok(token) => {
            let mut res = Json(token).into_response();
            let response_headers = res.headers_mut();
            response_headers.insert(
                "x-client-key",
                HeaderValue::from_str(&environment.partner_id).map_err(|_| {
                    ApiError(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Konfigurasi merchant tidak valid.",
                    )
                })?,
            );
            res
        }
        Err(error) => {
            let (status, code, message) = match error {
                snap::TokenError::Grant => (
                    StatusCode::BAD_REQUEST,
                    "4007301",
                    "Invalid Field Format grantType",
                ),
                snap::TokenError::Client => (
                    StatusCode::UNAUTHORIZED,
                    "4017300",
                    "Unauthorized. Unknown Client",
                ),
                snap::TokenError::Signature | snap::TokenError::Timestamp => (
                    StatusCode::UNAUTHORIZED,
                    "4017300",
                    "Unauthorized. Signature",
                ),
                _ => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "5007300",
                    "General Error",
                ),
            };
            (
                status,
                Json(json!({"responseCode":code,"responseMessage":message})),
            )
                .into_response()
        }
    };
    let response_headers = response.headers_mut();
    response_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response_headers.insert(
        "x-timestamp",
        HeaderValue::from_str(&now.to_rfc3339())
            .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Timestamp tidak valid."))?,
    );
    Ok(response)
}

async fn debit(
    State(relay): State<Relay>,
    Extension(doku): Extension<Doku>,
    Path(mode): Path<Mode>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    receive(
        &relay,
        &doku,
        mode,
        uri.path(),
        &headers,
        &body,
        Profile::Debit,
    )
    .await
}

async fn qris(
    State(relay): State<Relay>,
    Extension(doku): Extension<Doku>,
    Path(mode): Path<Mode>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    receive(
        &relay,
        &doku,
        mode,
        uri.path(),
        &headers,
        &body,
        Profile::Qris,
    )
    .await
}

async fn receive(
    relay: &Relay,
    doku: &Doku,
    mode: Mode,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
    profile: Profile,
) -> Result<Response, ApiError> {
    let environment = doku.environment(mode)?;
    // DOKU signs the path of the URL it was given, including any proxy prefix.
    let path = &format!("{}{path}", relay.settings().webhook_base_path());
    let now = chrono::Utc::now();
    let timestamp = HeaderValue::from_str(&now.to_rfc3339())
        .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Timestamp tidak valid."))?;

    let notification = match snap::verify(
        headers,
        body,
        path,
        profile,
        &environment.partner_id,
        &environment.secret,
        relay.settings().max_age_seconds,
    ) {
        Ok(notification) => notification,
        Err(snap::Invalid::Input) => {
            return Ok(webhook_error(
                StatusCode::BAD_REQUEST,
                "4002500",
                "Notifikasi SNAP tidak valid.",
                timestamp,
            ));
        }
        Err(snap::Invalid::Signature) => {
            return Ok(webhook_error(
                StatusCode::UNAUTHORIZED,
                "4012501",
                "Signature SNAP tidak valid.",
                timestamp,
            ));
        }
    };
    if let Some(authority) = environment.b2b.as_ref()
        && matches!(
            profile,
            Profile::VirtualAccount | Profile::VirtualAccountV11 | Profile::Qris
        )
    {
        let invalid_token = || {
            webhook_error(
                StatusCode::UNAUTHORIZED,
                "4012501",
                "Token B2B SNAP tidak valid.",
                timestamp.clone(),
            )
        };
        let Some(token) = (match snap::bearer_token(headers) {
            Ok(token) => token,
            Err(_) => return Ok(invalid_token()),
        }) else {
            return Ok(invalid_token());
        };
        if authority.validate(token, now).is_err() {
            return Ok(invalid_token());
        }
    }
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let amount_key = if matches!(
        profile,
        Profile::VirtualAccount | Profile::VirtualAccountV11
    ) {
        "paidAmount"
    } else {
        "amount"
    };
    let incoming = Incoming {
        profile: notification.profile.name().to_owned(),
        identity: notification.identity,
        external_id: notification.external_id,
        reference: notification.reference,
        status: notification.status,
        amount: value[amount_key]["value"].as_str().map(str::to_owned),
        customer: value["virtualAccountName"].as_str().map(str::to_owned),
    };
    relay
        .channel(Provider::Doku, mode)
        .ok_or_else(ApiError::missing)?
        .accept(&incoming, body)
        .await?;
    let mut response = Json(notification.ack).into_response();
    response.headers_mut().insert("x-timestamp", timestamp);
    Ok(response)
}

fn webhook_error(
    status: StatusCode,
    code: &'static str,
    message: &'static str,
    timestamp: HeaderValue,
) -> Response {
    let mut response = (
        status,
        Json(json!({ "responseCode": code, "responseMessage": message })),
    )
        .into_response();
    response.headers_mut().insert("x-timestamp", timestamp);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn forwarding_headers_match_snap_signature() {
        let forward = DokuForward {
            partner_id: "merchant".into(),
            secret: "secret".into(),
        };
        let job = Job {
            id: "delivery".into(),
            lease_id: "lease".into(),
            event_id: "event".into(),
            destination_id: "destination".into(),
            cycle_attempts: 0,
            url: "https://example.com/hook".into(),
            credentials: vec![],
            profile: "qris".into(),
            external_id: "123".into(),
            reference: "order".into(),
            body: br#"{ "amount": 123 }"#.to_vec(),
        };
        let timestamp = "2026-12-13T12:00:00+07:00";
        let headers: BTreeMap<_, _> = forward
            .headers(&job, "/hook", timestamp)
            .into_iter()
            .collect();
        assert_eq!(headers.len(), 7);
        assert_eq!(headers["x-timestamp"], timestamp);
        assert_eq!(headers["x-partner-id"], "merchant");
        assert_eq!(headers["x-client-key"], "merchant");
        assert_eq!(headers["x-external-id"], "123");
        assert_eq!(headers["x-doku-external-id"], "123");
        assert_eq!(headers["x-doku-profile"], "qris");
        assert_eq!(
            headers["x-signature"],
            snap::sign_symmetric("POST", "/hook", "", &job.body, timestamp, "secret")
        );
    }
}
