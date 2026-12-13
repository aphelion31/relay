//! Purpose: Provider-agnostic relay engine shared by the server and the dashboard.
//! Caller: apps/server (composition, webhooks, JSON API) and apps/web (HTMX pages).
//! Dependencies: store (PostgreSQL), target (destination credentials and SSRF guard), worker (delivery loop).
//! Main functions: Relay, Channel, Settings, Incoming, Forward.
//! Side effects: Opens PostgreSQL schemas; spawn_workers starts background delivery tasks.

mod store;
mod target;
mod worker;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;

pub use store::{
    DELIVERY_STATES, Delivery, Destination, Event, EventDetail, EventQuery, Job, PAGE_SIZE,
    SaveError, Store,
};
pub use target::{DestinationInput, HeaderInput};

/// Payment gateway a notification comes from.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Ord, PartialOrd, Eq, PartialEq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Doku,
    Midtrans,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Doku, Self::Midtrans];

    /// Lowercase key used in URLs, file names and headers.
    pub fn name(self) -> &'static str {
        match self {
            Self::Doku => "doku",
            Self::Midtrans => "midtrans",
        }
    }

    /// Display name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Doku => "DOKU",
            Self::Midtrans => "Midtrans",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.name() == value)
    }
}

/// Gateway environment. Each mode has its own keys, database and history.
/// Production sorts first, so channel lists and the dashboard lead with it.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Ord, PartialOrd, Eq, PartialEq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Production,
    Sandbox,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::Production, Self::Sandbox];

    pub fn name(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Production => "production",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sandbox => "Sandbox",
            Self::Production => "Production",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.name() == value)
    }
}

/// A verified notification, reduced to what the relay records and shows.
/// `identity` deduplicates repeats of the same notification within a profile.
pub struct Incoming {
    pub profile: String,
    pub identity: String,
    pub external_id: String,
    pub reference: String,
    pub status: Option<String>,
    pub amount: Option<String>,
    pub customer: Option<String>,
}

/// Provider-specific headers added to every forwarded request, after the
/// destination's own credentials and the `X-Relay-*` headers.
pub trait Forward: Send + Sync + 'static {
    /// `path` is the destination URL path, `timestamp` the RFC 3339 attempt time.
    fn headers(&self, job: &Job, path: &str, timestamp: &str) -> Vec<(&'static str, String)>;
}

/// A public webhook URL of a channel, shown on the integration page.
#[derive(Clone, Serialize)]
pub struct Endpoint {
    pub label: String,
    pub path: String,
}

/// One provider in one mode: its database, encryption key and forwarding rules.
#[derive(Clone)]
pub struct Channel {
    provider: Provider,
    mode: Mode,
    store: Store,
    encryption_key: [u8; 32],
    forward: Arc<dyn Forward>,
    endpoints: Arc<[Endpoint]>,
}

impl Channel {
    pub async fn open(
        provider: Provider,
        mode: Mode,
        database_url: &str,
        schema_prefix: &str,
        encryption_key: [u8; 32],
        forward: impl Forward,
    ) -> Result<Self> {
        Ok(Self {
            provider,
            mode,
            store: Store::open(
                database_url,
                &format!("{schema_prefix}{}_{}", provider.name(), mode.name()),
            )
            .await?,
            encryption_key,
            forward: Arc::new(forward),
            endpoints: Arc::new([]),
        })
    }

    /// Sets the webhook paths (label, path) shown on the integration page.
    pub fn with_endpoints<L: Into<String>, P: Into<String>>(
        mut self,
        endpoints: impl IntoIterator<Item = (L, P)>,
    ) -> Self {
        self.endpoints = endpoints
            .into_iter()
            .map(|(label, path)| Endpoint {
                label: label.into(),
                path: path.into(),
            })
            .collect();
        self
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn endpoints(&self) -> &[Endpoint] {
        &self.endpoints
    }

    /// File and log name, e.g. `midtrans-sandbox`.
    pub fn name(&self) -> String {
        format!("{}-{}", self.provider.name(), self.mode.name())
    }

    /// Records a verified notification and queues it for every active destination.
    /// Returns false when the same notification was already recorded.
    pub async fn accept(&self, incoming: &Incoming, body: &[u8]) -> Result<bool> {
        self.store.accept(incoming, body).await
    }

    /// Creates (`id` None) or updates a destination. Omitted secrets keep their stored value.
    pub async fn save_destination(
        &self,
        id: Option<String>,
        input: DestinationInput,
    ) -> Result<Destination, SaveError> {
        self.store
            .save_destination(id, input, &self.encryption_key)
            .await
    }
}

/// Process-wide settings.
pub struct Settings {
    pub admin_token: Arc<str>,
    /// Public base URL without a trailing slash: an origin such as
    /// `https://relay.example.com`, optionally followed by the path prefix a
    /// reverse proxy serves Relay under (`https://orbit.example.com/tools/relay`).
    pub public_url: String,
    /// Base URL providers send callbacks to. Same as `public_url` unless the
    /// webhooks have their own domain (`https://relay.example.com`).
    pub webhook_url: String,
    pub max_age_seconds: i64,
    pub payload_retention_seconds: i64,
    pub delivery_timeout: Duration,
    pub worker_count: usize,
}

impl Settings {
    pub fn new(admin_token: impl Into<Arc<str>>, public_url: String) -> Self {
        Self {
            admin_token: admin_token.into(),
            webhook_url: public_url.clone(),
            public_url,
            max_age_seconds: 24 * 3600,
            payload_retention_seconds: 30 * 24 * 3600,
            delivery_timeout: Duration::from_secs(10),
            worker_count: 3,
        }
    }

    /// Path prefix of `public_url` ("" at the root, "/tools/relay" behind Orbit).
    /// The proxy strips it before the request reaches Relay, so routes stay
    /// unprefixed; generated dashboard URLs carry it.
    pub fn base_path(&self) -> &str {
        path_prefix(&self.public_url)
    }

    /// Path prefix of `webhook_url`. Providers sign the path of the URL they
    /// were given, so signature checks use this one.
    pub fn webhook_base_path(&self) -> &str {
        path_prefix(&self.webhook_url)
    }
}

fn path_prefix(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.find('/')
        .map_or("", |start| rest[start..].trim_end_matches('/'))
}

/// Shared application state: settings plus every configured channel.
#[derive(Clone)]
pub struct Relay(Arc<Inner>);

struct Inner {
    settings: Settings,
    channels: BTreeMap<(Provider, Mode), Channel>,
}

impl Relay {
    pub fn new(settings: Settings, channels: impl IntoIterator<Item = Channel>) -> Self {
        Self(Arc::new(Inner {
            settings,
            channels: channels
                .into_iter()
                .map(|channel| ((channel.provider, channel.mode), channel))
                .collect(),
        }))
    }

    pub fn settings(&self) -> &Settings {
        &self.0.settings
    }

    /// Configured channels, ordered by provider, Production before Sandbox.
    pub fn channels(&self) -> impl Iterator<Item = &Channel> {
        self.0.channels.values()
    }

    pub fn channel(&self, provider: Provider, mode: Mode) -> Option<&Channel> {
        self.0.channels.get(&(provider, mode))
    }

    /// Constant-time comparison against the admin token.
    pub fn is_admin(&self, token: &str) -> bool {
        bool::from(
            token
                .as_bytes()
                .ct_eq(self.0.settings.admin_token.as_bytes()),
        )
    }

    /// Absolute URL a provider calls for a webhook path on this relay.
    pub fn webhook_url(&self, path: &str) -> String {
        format!("{}{path}", self.0.settings.webhook_url)
    }

    /// Starts the delivery and maintenance tasks of every channel.
    pub fn spawn_workers(&self) {
        for channel in self.channels() {
            worker::spawn(&self.0.settings, channel);
        }
    }
}
