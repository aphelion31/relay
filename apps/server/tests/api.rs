//! Purpose: Integration coverage for admin API security and event management.
//! Caller: cargo test -p relay-server.
//! Dependencies: axum, relay-core, relay-server, tempfile, tower, sha2.
//! Main functions: authentication, destinations, events, limits_and_health, sigterm.
//! Side effects: Creates isolated PostgreSQL schemas and starts a temporary server process.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use relay_core::{Mode, Relay, Settings};
use relay_server::routes::{doku::Doku, midtrans::Midtrans};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use tower::ServiceExt;

const TOKEN: &str = "01234567890123456789012345678901";
const BASE: &str = "/api/midtrans/sandbox";

async fn app(dir: &tempfile::TempDir) -> Router {
    let (midtrans, channels) = Midtrans::open(
        &test_db(),
        &test_prefix(dir),
        [(Mode::Sandbox, "secret".into(), [1; 32])],
    )
    .await
    .unwrap();
    let relay = Relay::new(Settings::new(TOKEN, "https://example.com".into()), channels);
    relay_server::router(relay, Doku::default(), midtrans)
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: impl Into<Body>,
) -> (StatusCode, String) {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(auth) = auth {
        builder = builder.header("authorization", auth);
    }
    let response = app
        .clone()
        .oneshot(builder.body(body.into()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

async fn admin(app: &Router, method: &str, path: &str, body: &str) -> (StatusCode, String) {
    call(
        app,
        method,
        path,
        Some(&format!("Bearer {TOKEN}")),
        body.to_owned(),
    )
    .await
}
fn parsed(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}
fn destination(active: bool, url: &str) -> String {
    json!({"name":"Site", "url":url, "active":active, "bearerToken":"secret-bearer-value", "headers":[{"name":"x-api-key","value":"secret-header-value"}]}).to_string()
}
fn payload(order: &str) -> String {
    let sig = hex::encode(Sha512::digest(format!("{order}20010.00secret")));
    json!({"order_id":order,"status_code":"200","gross_amount":"10.00","transaction_id":order,"transaction_status":"settlement","signature_key":sig,"customer_details":{"full_name":"Alice"}}).to_string()
}

#[tokio::test]
async fn authentication_and_unknown_channels() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir).await;
    for (method, path) in [
        ("GET", "/api/channels"),
        ("GET", "/api/midtrans/sandbox/destinations"),
        ("POST", "/api/midtrans/sandbox/destinations"),
        ("PUT", "/api/midtrans/sandbox/destinations/id"),
        ("GET", "/api/midtrans/sandbox/events"),
        ("DELETE", "/api/midtrans/sandbox/events"),
        ("GET", "/api/midtrans/sandbox/events/id"),
        ("DELETE", "/api/midtrans/sandbox/events/id"),
        ("POST", "/api/midtrans/sandbox/deliveries/id/retry"),
    ] {
        for auth in [
            None,
            Some("Basic wrong"),
            Some("Bearer wrong"),
            Some("Bearer "),
        ] {
            assert_eq!(
                call(&app, method, path, auth, "{}").await.0,
                StatusCode::UNAUTHORIZED,
                "{method} {path}"
            );
        }
    }
    assert_eq!(
        admin(&app, "GET", "/api/channels", "").await.0,
        StatusCode::OK
    );
    for path in [
        "/api/unknown/sandbox/events",
        "/api/midtrans/unknown/events",
        "/api/doku/sandbox/events",
    ] {
        assert_eq!(
            admin(&app, "GET", path, "").await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[tokio::test]
async fn destinations() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir).await;
    let path = format!("{BASE}/destinations");
    for url in [
        "http://example.com",
        "https://localhost",
        "https://127.0.0.1",
        "https://192.168.1.1",
        "https://user:pass@example.com",
    ] {
        assert_eq!(
            admin(&app, "POST", &path, &destination(true, url)).await.0,
            StatusCode::BAD_REQUEST,
            "{url}"
        );
    }
    let (status, body) = admin(
        &app,
        "POST",
        &path,
        &destination(true, "https://example.com/hook"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = parsed(&body)["id"].as_str().unwrap().to_owned();
    assert!(!body.contains("secret-bearer-value") && !body.contains("secret-header-value"));
    let (status, body) = admin(&app, "GET", &path, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parsed(&body).as_array().unwrap().len(), 1);
    assert!(!body.contains("secret-bearer-value") && !body.contains("secret-header-value"));
    let path = format!("{path}/{id}");
    let (status, body) = admin(
        &app,
        "PUT",
        &path,
        &destination(false, "https://example.com/other"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parsed(&body)["active"], false);
    assert!(!body.contains("secret-bearer-value") && !body.contains("secret-header-value"));
    assert_eq!(
        admin(
            &app,
            "PUT",
            &path,
            &destination(true, "https://example.com/hook")
        )
        .await
        .0,
        StatusCode::OK
    );
    // The API currently exposes no destination deletion endpoint.
    assert_eq!(
        admin(&app, "DELETE", &path, "").await.0,
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn events() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir).await;
    let destinations = format!("{BASE}/destinations");
    let (_, body) = admin(
        &app,
        "POST",
        &destinations,
        &destination(true, "https://example.com/hook"),
    )
    .await;
    let id = parsed(&body)["id"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&app, "POST", "/webhooks/midtrans", None, payload("first"))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        admin(
            &app,
            "PUT",
            &format!("{destinations}/{id}"),
            &destination(false, "https://example.com/hook")
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "POST", "/webhooks/midtrans", None, payload("second"))
            .await
            .0,
        StatusCode::OK
    );
    let events = format!("{BASE}/events");
    let (_, body) = admin(&app, "GET", &format!("{events}?search=first"), "").await;
    let found = parsed(&body);
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["amount"], "10.00");
    assert_eq!(found[0]["customer"], "Alice");
    let first = found[0]["id"].as_str().unwrap();
    let delivery = found[0]["deliveries"][0]["id"].as_str().unwrap();
    assert_eq!(
        admin(
            &app,
            "POST",
            &format!("{BASE}/deliveries/{delivery}/retry"),
            ""
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        admin(&app, "GET", &format!("{events}/{first}"), "").await.0,
        StatusCode::OK
    );
    assert_eq!(
        admin(&app, "GET", &format!("{events}/missing"), "").await.0,
        StatusCode::NOT_FOUND
    );
    let (_, body) = admin(&app, "GET", &format!("{events}?status=canceled"), "").await;
    assert_eq!(parsed(&body).as_array().unwrap().len(), 1);
    assert_eq!(
        admin(&app, "GET", &format!("{events}?status=bogus"), "")
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (_, body) = admin(&app, "GET", &format!("{events}?offset=1"), "").await;
    assert_eq!(parsed(&body).as_array().unwrap().len(), 1);
    let (_, body) = admin(&app, "GET", &format!("{events}?search=second"), "").await;
    let value = parsed(&body);
    let second = value[0]["id"].as_str().unwrap();
    assert_eq!(
        admin(&app, "DELETE", &format!("{events}/{second}"), "")
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        admin(&app, "DELETE", &format!("{events}/{first}"), "")
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, "POST", "/webhooks/midtrans", None, payload("third"))
            .await
            .0,
        StatusCode::OK
    );
    let (status, body) = admin(&app, "DELETE", &events, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parsed(&body)["deleted"], 1);
}

#[tokio::test]
async fn limits_and_health() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir).await;
    assert_eq!(
        call(&app, "GET", "/health", None, "").await.0,
        StatusCode::NO_CONTENT
    );
    let huge = "x".repeat(256 * 1024 + 1);
    assert_eq!(
        call(&app, "POST", "/webhooks/midtrans", None, huge.clone())
            .await
            .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        admin(&app, "POST", &format!("{BASE}/destinations"), &huge)
            .await
            .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
}

#[cfg(unix)]
#[test]
fn sigterm_shuts_down_server() {
    use std::{
        net::TcpListener,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut child = Command::new(env!("CARGO_BIN_EXE_relay"))
        .env_clear()
        .current_dir(dir.path())
        .env("RELAY_ADMIN_TOKEN", TOKEN)
        .env("RELAY_BIND", format!("127.0.0.1:{port}"))
        .env("DATABASE_URL", test_db())
        .env("RELAY_DB_SCHEMA_PREFIX", test_prefix(&dir))
        .env("MIDTRANS_SANDBOX_SERVER_KEY", "secret")
        .env("MIDTRANS_SANDBOX_ENCRYPTION_KEY", "01".repeat(32))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() && Instant::now() < deadline {
        assert!(child.try_wait().unwrap().is_none(), "server exited early");
        thread::sleep(Duration::from_millis(25));
    }
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok(),
        "server did not start"
    );
    assert!(
        Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("SIGTERM shutdown timed out");
        }
        thread::sleep(Duration::from_millis(25));
    }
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
