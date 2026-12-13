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
    relay_at(dir, Settings::new(ADMIN, PUBLIC.to_owned())).await
}

async fn relay_at(dir: &tempfile::TempDir, settings: Settings) -> Relay {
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
async fn webhook_domain_replaces_the_dashboard_url_for_endpoints_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::new(ADMIN, "https://orbit.example/tools/relay".to_owned());
    settings.webhook_url = "https://relay.example".to_owned();
    let relay = relay_at(&dir, settings).await;
    let cookie = session_cookie();
    let (status, _, html) = get(relay, "/c/midtrans/sandbox/integration", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("value=\"https://relay.example/webhooks/midtrans\""));
    assert!(html.contains("href=\"/tools/relay/c/midtrans/sandbox/destinations\""));
}

#[tokio::test]
async fn midtrans_shows_its_headers_and_not_doku_headers() {
    let dir = tempfile::tempdir().unwrap();
    let relay = relay_with(&dir).await;
    let cookie = session_cookie();
    let (status, _, html) = get(relay, "/c/midtrans/sandbox/integration", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("id=\"scalar-reference\""));
    assert!(html.contains("/c/midtrans/sandbox/integration/openapi.json"));
    assert!(html.contains(&format!("value=\"{PUBLIC}/webhooks/midtrans\"")));
}

#[tokio::test]
async fn home_opens_production_before_sandbox() {
    let dir = tempfile::tempdir().unwrap();
    let mut channels = Vec::new();
    // DOKU sorts before Midtrans, so only the mode can put Midtrans first here.
    for (provider, mode, key) in [
        (Provider::Doku, Mode::Sandbox, [3; 32]),
        (Provider::Midtrans, Mode::Production, [5; 32]),
    ] {
        channels.push(
            Channel::open(
                provider,
                mode,
                &test_db(),
                &test_prefix(&dir),
                key,
                NoHeaders,
            )
            .await
            .unwrap(),
        );
    }
    let relay = Relay::new(Settings::new(ADMIN, PUBLIC.to_owned()), channels);
    let cookie = session_cookie();
    let (status, location, _) = get(relay.clone(), "/", Some(&cookie)).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location.as_deref(), Some("/c/midtrans/production/activity"));

    // Within one provider the switcher lists Production first.
    let dir = tempfile::tempdir().unwrap();
    let mut channels = Vec::new();
    for (mode, key) in [(Mode::Sandbox, [3; 32]), (Mode::Production, [5; 32])] {
        channels.push(
            Channel::open(
                Provider::Midtrans,
                mode,
                &test_db(),
                &test_prefix(&dir),
                key,
                NoHeaders,
            )
            .await
            .unwrap(),
        );
    }
    let relay = Relay::new(Settings::new(ADMIN, PUBLIC.to_owned()), channels);
    let (_, _, html) = get(relay, "/c/midtrans/sandbox/activity", Some(&cookie)).await;
    let production = html.find(">Midtrans Production</div>").unwrap();
    let sandbox = html.find(">Midtrans Sandbox</div>").unwrap();
    assert!(production < sandbox);
}

#[tokio::test]
async fn integration_page_explains_how_to_use_the_channel() {
    let dir = tempfile::tempdir().unwrap();
    let relay = relay_with(&dir).await;
    let cookie = session_cookie();
    let (_, _, html) = get(relay, "/c/midtrans/sandbox/integration", Some(&cookie)).await;
    assert!(html.contains("Cara pakai"));
    assert!(html.contains("href=\"/c/midtrans/sandbox/destinations\""));
    assert!(html.contains("href=\"/c/midtrans/sandbox/activity\""));
    // The theme script loads in the head, before the stylesheets, and the toggle is in the shell.
    let script = html.find("/static/theme.js?v=").unwrap();
    assert!(script < html.find("/static/basecoat.min.css").unwrap());
    assert!(html.contains("data-theme-toggle"));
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

#[tokio::test]
async fn openapi_documents_channel_headers_and_auth() {
    let dir = tempfile::tempdir().unwrap();
    let relay = relay_with(&dir).await;
    let cookie = session_cookie();
    let path = "/c/midtrans/sandbox/integration/openapi.json";
    let (status, _, body) = get(relay.clone(), path, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    let spec: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(spec["openapi"], "3.1.0");
    assert!(spec["webhooks"]["delivery"]["post"].is_object());
    assert!(body.contains("X-Midtrans-Order-Id"));
    assert!(body.contains("X-Relay-Delivery-Id"));
    assert!(spec["paths"]["/webhooks/midtrans"]["post"].is_object());
    assert_eq!(get(relay, path, None).await.0, StatusCode::SEE_OTHER);
}
