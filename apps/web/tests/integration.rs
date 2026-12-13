//! Purpose: Integration tests for the Integrasi page: endpoint URLs, forwarded headers, auth and 404 handling.
//! Caller: cargo test -p relay-web --test integration.
//! Dependencies: relay-web router, relay-core, tempfile, tower (oneshot), hmac and sha2 for the session cookie.
//! Main functions: Test cases, relay builder, signed cookie helper.
//! Side effects: Creates isolated PostgreSQL schemas.

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use hmac::{Hmac, Mac};
use relay_core::{Channel, Forward, Job, Mode, Provider, Relay, Settings};
use sha2::Sha256;
use tower::ServiceExt;

const ADMIN: &str = "integration-test-admin-token-0123456789";
const PUBLIC: &str = "https://relay.example.com";

struct NoHeaders;

impl Forward for NoHeaders {
    fn headers(&self, _job: &Job, _path: &str, _timestamp: &str) -> Vec<(&'static str, String)> {
        Vec::new()
    }
}

/// Builds a session cookie the same way session.rs does, so the middleware accepts it.
fn session_cookie() -> String {
    let exp = chrono::Utc::now().timestamp() + 3600;
    let mut mac = Hmac::<Sha256>::new_from_slice(ADMIN.as_bytes()).unwrap();
    mac.update(format!("relay-session-v1:{exp}").as_bytes());
    format!(
        "relay_session={exp}.{}",
        hex::encode(mac.finalize().into_bytes())
    )
}

async fn relay_with(dir: &tempfile::TempDir) -> Relay {
    let midtrans = Channel::open(
        Provider::Midtrans,
        Mode::Sandbox,
        &test_db(),
        &test_prefix(dir),
        [7; 32],
        NoHeaders,
    )
    .await
    .unwrap()
    .with_endpoints([("HTTP Notification", "/webhooks/midtrans")]);
    let doku = Channel::open(
        Provider::Doku,
        Mode::Production,
        &test_db(),
        &test_prefix(dir),
        [9; 32],
        NoHeaders,
    )
    .await
    .unwrap()
    .with_endpoints([(
        "Virtual Account",
        "/webhooks/doku/production/v1/transfer-va/payment",
    )]);
    let settings = Settings::new(ADMIN, PUBLIC.to_owned());
    Relay::new(settings, [midtrans, doku])
}

async fn get(
    relay: Relay,
    path: &str,
    cookie: Option<&str>,
) -> (StatusCode, Option<String>, String) {
    let mut request = Request::builder().uri(path);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let response = relay_web::router(relay)
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        location,
        String::from_utf8_lossy(&body).into_owned(),
    )
}

#[tokio::test]
async fn lists_endpoint_urls_with_public_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let relay = relay_with(&dir).await;
    let cookie = session_cookie();
    let (status, _, html) = get(relay, "/c/doku/production/integration", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(&format!(
        "value=\"{PUBLIC}/webhooks/doku/production/v1/transfer-va/payment\""
    )));
    assert!(html.contains("data-copy-from=\"#endpoint-1\""));
}

#[tokio::test]
async fn midtrans_shows_its_headers_and_not_doku_headers() {
    let dir = tempfile::tempdir().unwrap();
    let relay = relay_with(&dir).await;
    let cookie = session_cookie();
    let (status, _, html) = get(relay, "/c/midtrans/sandbox/integration", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("X-Midtrans-Order-Id"));
    assert!(html.contains("X-Relay-Delivery-Id"));
    assert!(!html.contains("X-DOKU-Profile"));
    assert!(html.contains(&format!("value=\"{PUBLIC}/webhooks/midtrans\"")));
}

#[tokio::test]
async fn unknown_channel_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let relay = relay_with(&dir).await;
    let cookie = session_cookie();
    let (status, _, _) = get(relay, "/c/doku/sandbox/integration", Some(&cookie)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unauthenticated_request_redirects_to_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let relay = relay_with(&dir).await;
    let (status, location, _) = get(relay, "/c/midtrans/sandbox/integration", None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location.as_deref(), Some("/sign-in"));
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
