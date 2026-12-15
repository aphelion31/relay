//! Purpose: Integration tests for destination forms and secret handling.
//! Caller: cargo test -p relay-web --test destinations.
//! Dependencies: relay-core, Axum, tempfile, tower.
//! Main functions: destination form regression tests.
//! Side effects: Creates a an isolated PostgreSQL schema.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use relay_core::{Channel, Forward, Job, Mode, Provider, Relay, Settings};
use tower::ServiceExt;
struct Forwarder;
impl Forward for Forwarder {
    fn headers(&self, _: &Job, _: &str, _: &str) -> Vec<(&'static str, String)> {
        vec![]
    }
}
async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: &str,
    cookie: &str,
) -> (StatusCode, String) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("cookie", cookie)
                .header("sec-fetch-site", "same-origin")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}
const PATH: &str = "/c/midtrans/sandbox/destinations";
const FORM: &str = "name=Updated&url=https%3A%2F%2Fexample.com&active=on&bearer_token=&header_name=x-key&header_value=";

struct Fixture {
    _dir: tempfile::TempDir,
    app: Router,
    channel: Channel,
    cookie: String,
}
async fn setup() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let channel = Channel::open(
        Provider::Midtrans,
        Mode::Sandbox,
        &test_db(),
        &test_prefix(&dir),
        [7; 32],
        Forwarder,
    )
    .await
    .unwrap();
    let relay = Relay::new(
        Settings::new(
            "01234567890123456789012345678901",
            "http://localhost".into(),
        ),
        [channel.clone()],
    );
    let app = relay_web::router(relay);
    let login = app
        .clone()
        .oneshot(
            Request::post("/sign-in")
                .header("sec-fetch-site", "same-origin")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("token=01234567890123456789012345678901"))
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = login
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    Fixture {
        _dir: dir,
        app,
        channel,
        cookie,
    }
}
async fn create(f: &Fixture) -> (StatusCode, String) {
    request(&f.app, "POST", PATH, "name=%3Cscript%3E&url=https%3A%2F%2Fexample.com%2Fhook&active=on&bearer_token=secret-token&header_name=x-key&header_value=secret-value", &f.cookie).await
}
async fn update(f: &Fixture, body: &str) -> (StatusCode, String) {
    let id = f.channel.store().destinations().await.unwrap().remove(0).id;
    request(&f.app, "PUT", &format!("{PATH}/{id}"), body, &f.cookie).await
}
#[tokio::test]
async fn empty_state() {
    let f = setup().await;
    assert!(
        request(&f.app, "GET", PATH, "", &f.cookie)
            .await
            .1
            .contains("Belum ada website")
    );
}
#[tokio::test]
async fn invalid_url() {
    let f = setup().await;
    let (status, body) = request(
        &f.app,
        "POST",
        PATH,
        "name=Bad&url=http%3A%2F%2Fexample.com&bearer_token=abc",
        &f.cookie,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains("HTTPS"));
}
#[tokio::test]
async fn create_escapes_and_redacts() {
    let f = setup().await;
    let (status, body) = create(&f).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("&#60;script&#62;") && body.contains("Bearer") && body.contains("x-key"));
    assert!(!body.contains("secret-token") && !body.contains("secret-value"));
}
#[tokio::test]
async fn empty_token_keeps_bearer() {
    let f = setup().await;
    assert_eq!(create(&f).await.0, StatusCode::OK);
    assert_eq!(update(&f, FORM).await.0, StatusCode::OK);
    assert!(f.channel.store().destinations().await.unwrap()[0].has_bearer);
}
#[tokio::test]
async fn clear_bearer() {
    let f = setup().await;
    assert_eq!(create(&f).await.0, StatusCode::OK);
    assert_eq!(
        update(&f, &format!("{FORM}&clear_bearer=on")).await.0,
        StatusCode::OK
    );
    assert!(!f.channel.store().destinations().await.unwrap()[0].has_bearer);
}
#[tokio::test]
async fn empty_header_keeps_secret() {
    let f = setup().await;
    assert_eq!(create(&f).await.0, StatusCode::OK);
    assert_eq!(update(&f, FORM).await.0, StatusCode::OK);
    // A second empty update still succeeds only if the stored header value survived.
    assert_eq!(
        update(&f, &format!("{FORM}&clear_bearer=on")).await.0,
        StatusCode::OK
    );
    assert_eq!(
        f.channel.store().destinations().await.unwrap()[0].header_names,
        ["x-key"]
    );
}
#[tokio::test]
async fn unknown_id() {
    let f = setup().await;
    assert_eq!(
        request(
            &f.app,
            "GET",
            &format!("{PATH}/missing/edit"),
            "",
            &f.cookie
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}
#[tokio::test]
async fn unmatched_headers_rejected() {
    let f = setup().await;
    assert_eq!(
        request(&f.app, "POST", PATH, "header_name=x-key", &f.cookie)
            .await
            .0,
        StatusCode::BAD_REQUEST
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
