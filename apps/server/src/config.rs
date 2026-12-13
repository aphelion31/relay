//! Purpose: Read and validate process settings and shared environment helpers.
//! Caller: lib.rs (from_env), routes/doku.rs and routes/midtrans.rs (channel keys).
//! Dependencies: std::env, relay-core Settings.
//! Main functions: settings, database, optional, number, encryption_key.
//! Side effects: Reads process environment.

use anyhow::{Context, Result, anyhow, bail};
use relay_core::{Channel, Mode, Settings};
use std::{env, time::Duration};

/// A variable that is set and not empty.
pub fn optional(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

/// An integer variable within `min..=max`, or `default` when unset.
pub fn number(name: &str, default: i64, min: i64, max: i64) -> Result<i64> {
    match optional(name) {
        Some(value) => value
            .parse::<i64>()
            .ok()
            .filter(|value| (min..=max).contains(value))
            .ok_or_else(|| anyhow!("{name} must be between {min} and {max}")),
        None => Ok(default),
    }
}

/// Decodes a 64-character hex AES-256 key. `name` is only used in the error.
pub fn encryption_key(name: &str, value: &str) -> Result<[u8; 32]> {
    let mut key = [0_u8; 32];
    hex::decode_to_slice(value, &mut key)
        .map_err(|_| anyhow!("{name} must be 64 hexadecimal characters"))?;
    Ok(key)
}

pub fn database() -> Result<(String, String)> {
    let url = optional("DATABASE_URL").context("Set DATABASE_URL")?;
    let prefix = optional("RELAY_DB_SCHEMA_PREFIX").unwrap_or_default();
    if prefix.len() > 32
        || !prefix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        bail!(
            "RELAY_DB_SCHEMA_PREFIX must contain at most 32 lowercase letters, digits or underscores"
        );
    }
    Ok((url, prefix))
}

pub fn settings(channels: &[Channel]) -> Result<Settings> {
    let admin = env::var("RELAY_ADMIN_TOKEN").context("Set RELAY_ADMIN_TOKEN")?;
    if admin.len() < 32 || !admin.bytes().all(|byte| byte.is_ascii_graphic()) {
        bail!("RELAY_ADMIN_TOKEN must contain at least 32 visible ASCII characters");
    }
    let public_url =
        optional("RELAY_PUBLIC_URL").unwrap_or_else(|| "http://localhost:3000".to_owned());
    let public = reqwest::Url::parse(&public_url).context("Invalid RELAY_PUBLIC_URL")?;
    let production = channels
        .iter()
        .any(|channel| channel.mode() == Mode::Production);
    if public.host_str().is_none()
        || public.query().is_some()
        || public.fragment().is_some()
        || !public.username().is_empty()
        || public.password().is_some()
        || !matches!(public.scheme(), "http" | "https")
        || (public.scheme() != "https" && production)
    {
        bail!(
            "RELAY_PUBLIC_URL must be an HTTP(S) URL without query or credentials, with HTTPS required in Production"
        );
    }
    // An optional path is the prefix a reverse proxy serves Relay under.
    let public_url = format!(
        "{}{}",
        public.origin().ascii_serialization(),
        public.path().trim_end_matches('/')
    );
    let mut settings = Settings::new(admin, public_url);
    settings.max_age_seconds = number("RELAY_CALLBACK_MAX_AGE_SECONDS", 86_400, 60, 604_800)?;
    settings.payload_retention_seconds = number("RELAY_RETENTION_DAYS", 30, 1, 365)? * 86_400;
    settings.delivery_timeout =
        Duration::from_secs(number("RELAY_TIMEOUT_SECONDS", 10, 1, 60)? as u64);
    settings.worker_count = number("RELAY_WORKERS_PER_CHANNEL", 3, 1, 12)? as usize;
    Ok(settings)
}
