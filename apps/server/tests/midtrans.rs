//! Purpose: Exercise Midtrans webhook persistence and channel selection.
//! Caller: cargo test -p relay-server.
//! Dependencies: axum, tower, tempfile, sha2, relay-server.
//! Main functions: webhook_flow, configuration_validation.
//! Side effects: Creates isolated PostgreSQL schemas.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use relay_core::{DestinationInput, Mode, Provider, Relay, Settings};
use relay_server::routes::{doku::Doku, midtrans::Midtrans};
use serde_json::Value;
use sha2::{Digest, Sha512};
use tower::ServiceExt;

const TOKEN: &str = "01234567890123456789012345678901";

fn payload(key: &str, order: &str) -> String {
    let signature = hex::encode(Sha512::digest(format!("{order}20010.00{key}")));
    format!(
        "{{ \"order_id\": {order}, \"status_code\": \"200\", \"gross_amount\": \"10.00\", \"transaction_id\": \"tx\", \"transaction_status\": \"settlement\", \"customer_details\": {{\"email\":\"a@example.com\"}}, \"signature_key\": \"{signature}\" }}",
        order = serde_json::to_string(order).unwrap()
    )
}

async fn request(app: &Router, method: &str, path: &str, body: &str) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn webhook_flow() {
    let dir = tempfile::tempdir().unwrap();
    let (midtrans, channels) = Midtrans::open(
        &test_db(),
        &test_prefix(&dir),
        [
            (Mode::Sandbox, "sandbox".into(), [1; 32]),
            (Mode::Production, "production".into(), [2; 32]),
        ],
    )
    .await
    .unwrap();
    let relay = Relay::new(
        Settings::new(TOKEN, "https://relay.example.com".into()),
        channels,
    );
    let channel = relay.channel(Provider::Midtrans, Mode::Production).unwrap();
    assert!(
        channel
            .save_destination(
                None,
                DestinationInput {
                    name: "Test".into(),
                    url: "https://example.com/webhook".into(),
                    active: true,
                    bearer_token: Some("test-token".into()),
                    headers: None
                }
            )
            .await
            .is_ok()
    );
    let app = relay_server::router(relay, Doku::default(), midtrans);
    let production = payload("production", "order-prod");
    assert_eq!(
        request(&app, "POST", "/webhooks/midtrans", &production)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&app, "POST", "/webhooks/midtrans", &production)
            .await
            .0,
        StatusCode::OK
    );
    let sandbox = payload("sandbox", "order-sandbox");
    assert_eq!(
        request(&app, "POST", "/api/v1/webhooks/midtrans", &sandbox)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&app, "POST", "/webhooks/midtrans", &payload("wrong", "bad"))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&app, "POST", "/webhooks/midtrans", "not json")
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (_, events) = request(&app, "GET", "/api/midtrans/production/events", "").await;
    let events = events.as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["reference"], "order-prod");
    assert_eq!(events[0]["deliveries"][0]["state"], "queued");
    let path = format!(
        "/api/midtrans/production/events/{}",
        events[0]["id"].as_str().unwrap()
    );
    assert_eq!(request(&app, "GET", &path, "").await.1["body"], production);
    let (_, events) = request(&app, "GET", "/api/midtrans/sandbox/events", "").await;
    assert_eq!(events[0]["reference"], "order-sandbox");
    let path = format!(
        "/api/midtrans/sandbox/events/{}",
        events[0]["id"].as_str().unwrap()
    );
    assert_eq!(request(&app, "GET", &path, "").await.1["body"], sandbox);
}

#[tokio::test]
async fn configuration_validation() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        Midtrans::open(
            &test_db(),
            &test_prefix(&dir),
            [
                (Mode::Sandbox, "same".into(), [1; 32]),
                (Mode::Production, "same".into(), [2; 32])
            ]
        )
        .await
        .is_err()
    );
    assert!(
        Midtrans::open(
            &test_db(),
            &test_prefix(&dir),
            [
                (Mode::Sandbox, "one".into(), [1; 32]),
                (Mode::Production, "two".into(), [1; 32])
            ]
        )
        .await
        .is_err()
    );
}

fn test_db() -> String {
    std::env::var("RELAY_TEST_DATABASE_URL")
        .expect("Set RELAY_TEST_DATABASE_URL for PostgreSQL tests")
}
fn test_prefix(dir: &tempfile::TempDir) -> String {
    let name = dir.path().file_name().unwrap().to_string_lossy();
    format!(
        "t_{}_",
        name.as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}
