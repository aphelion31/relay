//! Purpose: Verify dashboard authentication, security and activity rendering.
//! Caller: cargo test -p relay-web.
//! Dependencies: Axum, relay-core and isolated PostgreSQL schemas.
//! Main functions: Dashboard integration tests.
//! Side effects: Creates temporary databases.
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use relay_core::{Channel, Forward, Incoming, Job, Mode, Provider, Relay, Settings};
use tower::ServiceExt;
const TOKEN: &str = "fixture-admin-token-12345678901234567890";
struct NoHeaders;
impl Forward for NoHeaders {
    fn headers(&self, _: &Job, _: &str, _: &str) -> Vec<(&'static str, String)> {
        vec![]
    }
}
async fn setup() -> (tempfile::TempDir, axum::Router) {
    setup_at("http://localhost:3000").await
}
async fn setup_at(public_url: &str) -> (tempfile::TempDir, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    let channel = Channel::open(
        Provider::Midtrans,
        Mode::Sandbox,
        &test_db(),
        &test_prefix(&dir),
        [7; 32],
        NoHeaders,
    )
    .await
    .unwrap();
    channel
        .accept(
            &Incoming {
                profile: "payment".into(),
                identity: "event".into(),
                external_id: "id".into(),
                reference: "<script>alert(1)</script>".into(),
                status: Some("settlement".into()),
                amount: Some("150000.00".into()),
                customer: None,
            },
            br#"{"ok":true}"#,
        )
        .await
        .unwrap();
    let app = relay_web::router(Relay::new(
        Settings::new(TOKEN, public_url.into()),
        [channel],
    ));
    (dir, app)
}
async fn login(app: &axum::Router) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::post("/sign-in")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("sec-fetch-site", "same-origin")
                .body(Body::from(format!("token={TOKEN}")))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let cookie = response.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    cookie.split(';').next().unwrap().to_owned()
}
#[tokio::test]
async fn auth_and_csrf() {
    let (_dir, app) = setup().await;
    let response = app
        .clone()
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let response = app
        .clone()
        .oneshot(
            Request::get("/")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()["hx-redirect"], "/sign-in");
    let response = app
        .clone()
        .oneshot(
            Request::post("/sign-in")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("token=wrong"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = app
        .clone()
        .oneshot(
            Request::post("/sign-in")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("sec-fetch-site", "same-origin")
                .body(Body::from("token=wrong"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let cookie = login(&app).await;
    for invalid in [format!("{cookie}0"), "relay_session=1.00".into()] {
        let response = app
            .clone()
            .oneshot(
                Request::get("/")
                    .header("cookie", invalid)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
    }
}
#[tokio::test]
async fn activity_escape_search_and_unknown_scope() {
    let (_dir, app) = setup().await;
    let cookie = login(&app).await;
    let response = app
        .clone()
        .oneshot(
            Request::get("/c/midtrans/sandbox/activity")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().contains_key("content-security-policy"));
    let body = String::from_utf8(
        to_bytes(response.into_body(), 1_000_000)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains("&#60;script&#62;"));
    assert!(!body.contains("<script>alert(1)</script>"));
    assert!(body.contains("Rp 150.000"));
    let response = app
        .clone()
        .oneshot(
            Request::get("/c/midtrans/sandbox/activity?search=absent")
                .header("cookie", &cookie)
                .header("hx-request", "true")
                .header("hx-target", "activity-region")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = String::from_utf8(
        to_bytes(response.into_body(), 1_000_000)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!body.contains("alert(1)"));
    assert!(!body.contains("<!doctype"));
    let response = app
        .clone()
        .oneshot(
            Request::get("/c/doku/production/activity")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
#[tokio::test]
async fn static_assets_have_immutable_cache_and_types() {
    let (_dir, app) = setup().await;
    for (path, kind) in [
        ("/static/app.css", "text/css"),
        ("/static/app.js", "text/javascript"),
        ("/static/theme.js", "text/javascript"),
        ("/static/htmx.min.js", "text/javascript"),
    ] {
        let r = app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert!(
            r.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with(kind)
        );
        assert!(
            r.headers()["cache-control"]
                .to_str()
                .unwrap()
                .contains("immutable")
        );
    }
}

#[tokio::test]
async fn base_path_prefixes_urls_and_bearer_authenticates() {
    let (_dir, app) = setup_at("https://orbit.example/tools/relay").await;
    // The proxy strips the prefix, so requests arrive unprefixed.
    let response = app
        .clone()
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.headers()["location"], "/tools/relay/sign-in");
    let cookie = login(&app).await;
    assert!(cookie.starts_with("relay_session="));
    let response = app
        .clone()
        .oneshot(
            Request::get("/c/midtrans/sandbox/activity")
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = String::from_utf8(
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(body.contains(r#"href="/tools/relay/static/app.css?v="#));
    assert!(body.contains(r#"href="/tools/relay/c/midtrans/sandbox/destinations""#));
    assert!(body.contains(r#"action="/tools/relay/sign-out""#));
    // Inside Orbit the page loads Orbit's session bar, which adds the floating Orbit Hub button.
    assert!(body.contains(r#"<script defer src="/api/v1/orbit/session-bar.js"></script>"#));
    assert!(!body.contains(r#"href="/c/"#) && !body.contains(r#"="/static/"#));
    let response = app
        .oneshot(
            Request::get("/c/midtrans/sandbox/activity")
                .header(
                    "authorization",
                    "Bearer wrong-token-wrong-token-wrong-token",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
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
