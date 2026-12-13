//! Purpose: Outgoing request assembly and outcome classification.
//! Caller: cargo test.
//! Dependencies: A loopback axum receiver.
//! Main functions: Tests only.
//! Side effects: Loopback sockets, temporary files.

use super::*;
use crate::{Forward, Incoming, Mode, Provider};
use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde_json::json;

const BODY: &[u8] = br#"{ "latestTransactionStatus": "00" }"#;

struct Stamp;

impl Forward for Stamp {
    fn headers(&self, job: &Job, path: &str, _: &str) -> Vec<(&'static str, String)> {
        vec![
            ("x-test-path", path.to_owned()),
            ("x-test-reference", job.reference.clone()),
            ("x-test-profile", job.profile.clone()),
        ]
    }
}

#[tokio::test]
async fn destination_receives_original_body_and_its_combined_authentication() {
    let temp = tempfile::tempdir().unwrap();
    let relay = Channel::open(
        Provider::Midtrans,
        Mode::Sandbox,
        &std::env::var("RELAY_TEST_DATABASE_URL").expect("Set RELAY_TEST_DATABASE_URL"),
        &format!(
            "t_{}_",
            temp.path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        [2; 32],
        Stamp,
    )
    .await
    .unwrap();
    let input = serde_json::from_value(json!({
        "name": "example",
        "url": "https://example.com/callback",
        "active": true,
        "bearerToken": "site-token",
        "headers": [{"name":"X-API-Key","value":"site-api-key"}, {"name":"api_key","value":"n8n-key"}]
    })).unwrap();
    relay.save_destination(None, input).await.ok().unwrap();
    let incoming = Incoming {
        profile: "payment".into(),
        external_id: "123".into(),
        identity: "event".into(),
        reference: "invoice-1".into(),
        status: Some("settlement".into()),
        amount: None,
        customer: None,
    };
    assert!(relay.accept(&incoming, BODY).await.unwrap());
    let job = relay.store.claim(30, 4).await.unwrap().unwrap();
    let receiver = Router::new().route(
        "/callback",
        post(|headers: HeaderMap, bytes: Bytes| async move {
            let required = [
                ("authorization", "Bearer site-token"),
                ("x-api-key", "site-api-key"),
                ("api_key", "n8n-key"),
                ("x-relay-provider", "midtrans"),
                ("x-relay-environment", "sandbox"),
                ("x-test-path", "/callback"),
                ("x-test-reference", "invoice-1"),
                ("x-test-profile", "payment"),
                ("content-type", "application/json"),
            ];
            assert!(required.iter().all(|(header, value)| {
                headers.get(*header).is_some_and(|header| header == *value)
            }));
            assert!(headers.contains_key("x-relay-event-id"));
            assert!(headers.contains_key("x-relay-timestamp"));
            assert_eq!(&bytes[..], BODY);
            StatusCode::NO_CONTENT
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/callback", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    let server = tokio::spawn(async { axum::serve(listener, receiver).await.unwrap() });
    // Only the request assembly uses loopback in this test. The production
    // connection layer separately requires public DNS and HTTPS.
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = outgoing_request(&client, url, &relay, &job).unwrap();
    assert_eq!(request.headers()["x-relay-delivery-id"], job.id.as_str());
    let result = execute_request(&client, request).await;
    assert!(result.success);
    assert_eq!(result.status, Some(StatusCode::NO_CONTENT.as_u16()));
    server.abort();
}

#[tokio::test]
async fn temporary_failure_is_retriable_and_preserves_http_status() {
    let receiver = Router::new().route(
        "/callback",
        post(|| async { StatusCode::SERVICE_UNAVAILABLE }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/callback", listener.local_addr().unwrap());
    let server = tokio::spawn(async { axum::serve(listener, receiver).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = client.post(url).build().unwrap();
    let result = execute_request(&client, request).await;
    assert!(!result.success);
    assert!(result.transient);
    assert_eq!(result.status, Some(503));
    server.abort();
}
