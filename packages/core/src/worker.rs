//! Purpose: Delivery loop of a channel: claim a job, POST the original body, record the outcome, retry.
//! Caller: Relay::spawn_workers.
//! Dependencies: store.rs (queue), target.rs (credentials, SSRF-safe client), the channel's Forward headers.
//! Main functions: spawn, send, outgoing_request.
//! Side effects: Outbound HTTPS requests to destinations; background tokio tasks.

use crate::{
    Channel, Settings,
    store::Job,
    target::{self, ConnectionError, Credentials},
};
use reqwest::header::{self, HeaderName, HeaderValue};
use std::time::Duration;

const MAX_ATTEMPTS: i64 = 4;
const DELAYS: [i64; 3] = [30, 120, 600];

pub(crate) fn spawn(settings: &Settings, channel: &Channel) {
    let retention = settings.payload_retention_seconds;
    let maintenance = channel.clone();
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_secs(60));
        loop {
            timer.tick().await;
            if maintenance
                .store
                .maintain(retention, MAX_ATTEMPTS)
                .await
                .is_err()
            {
                tracing::error!(channel = maintenance.name(), "Delivery maintenance failed");
            }
        }
    });
    let timeout = settings.delivery_timeout;
    for _ in 0..settings.worker_count {
        let channel = channel.clone();
        tokio::spawn(async move {
            let lease = (timeout.as_secs() * 2 + 30) as i64;
            loop {
                match channel.store.claim(lease, MAX_ATTEMPTS).await {
                    Ok(Some(job)) => {
                        let result = send(&channel, &job, timeout).await;
                        let (state, delay) = match result {
                            Outcome { success: true, .. } => ("succeeded", 0),
                            Outcome {
                                transient: true, ..
                            } if job.cycle_attempts < MAX_ATTEMPTS => {
                                ("queued", DELAYS[(job.cycle_attempts - 1) as usize])
                            }
                            _ => ("failed", 0),
                        };
                        if channel
                            .store
                            .finish(&job, result.status, result.code, state, delay)
                            .await
                            .is_err()
                        {
                            tracing::error!(
                                channel = channel.name(),
                                "Delivery bookkeeping failed"
                            );
                        }
                    }
                    Ok(None) => tokio::time::sleep(Duration::from_secs(1)).await,
                    Err(_) => {
                        tracing::error!(channel = channel.name(), "Delivery claim failed");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
        });
    }
}

struct Outcome {
    status: Option<u16>,
    code: &'static str,
    success: bool,
    transient: bool,
}

impl Outcome {
    fn error(code: &'static str, transient: bool) -> Self {
        Self {
            status: None,
            code,
            success: false,
            transient,
        }
    }
}

#[cfg(test)]
mod tests;

async fn send(channel: &Channel, job: &Job, timeout: Duration) -> Outcome {
    let (client, url) = match target::connection(&job.url, timeout).await {
        Ok(connection) => connection,
        Err(ConnectionError::Blocked) => return Outcome::error("destination_blocked", false),
        Err(ConnectionError::Network) => return Outcome::error("network_error", true),
    };
    let request = match outgoing_request(&client, url, channel, job) {
        Ok(request) => request,
        Err(_) => return Outcome::error("invalid_credentials", false),
    };
    execute_request(&client, request).await
}

async fn execute_request(client: &reqwest::Client, request: reqwest::Request) -> Outcome {
    match client.execute(request).await {
        Ok(response) => {
            let status = response.status();
            let success = status.is_success();
            Outcome {
                status: Some(status.as_u16()),
                code: if success { "delivered" } else { "http_error" },
                success,
                transient: status.is_server_error() || matches!(status.as_u16(), 408 | 425 | 429),
            }
        }
        Err(error) => Outcome::error(
            if error.is_timeout() {
                "timeout"
            } else {
                "network_error"
            },
            true,
        ),
    }
}

fn outgoing_request(
    client: &reqwest::Client,
    url: reqwest::Url,
    channel: &Channel,
    job: &Job,
) -> anyhow::Result<reqwest::Request> {
    let credentials = Credentials::open(
        &job.credentials,
        &channel.encryption_key,
        &job.destination_id,
    )?;
    let mut headers = credentials.http_headers().map_err(anyhow::Error::msg)?;
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    let timestamp = chrono::Utc::now().to_rfc3339();
    let relay = [
        ("x-relay-provider", channel.provider.name()),
        ("x-relay-environment", channel.mode.name()),
        ("x-relay-event-id", &job.event_id),
        ("x-relay-delivery-id", &job.id),
        ("x-relay-timestamp", &timestamp),
    ];
    for (name, value) in relay {
        headers.insert(name, HeaderValue::from_str(value)?);
    }
    for (name, value) in channel.forward.headers(job, url.path(), &timestamp) {
        headers.insert(
            HeaderName::from_bytes(name.as_bytes())?,
            HeaderValue::from_str(&value)?,
        );
    }
    Ok(client
        .post(url)
        .headers(headers)
        .body(job.body.clone())
        .build()?)
}
