//! Purpose: DOKU callback and admin integration parity tests.
//! Caller: cargo test -p relay-server.
//! Dependencies: relay-server, relay-core, DOKU SNAP.
//! Main functions: Integration tests for notifications and B2B.
//! Side effects: Creates isolated PostgreSQL schemas.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use relay_core::{Channel, Mode, Relay, Settings};
use relay_server::routes::{
    doku::{B2bKeys, Doku},
    midtrans::Midtrans,
};
use rsa::{
    RsaPrivateKey, RsaPublicKey,
    pkcs1v15::{Signature, SigningKey},
    pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding},
    rand_core::OsRng,
    signature::{SignatureEncoding, Signer},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};
use tower::ServiceExt;

const ADMIN: &str = "admin-token-for-integration-tests-123456789";
const BODY: &str = r#"{ "partnerServiceId":"  123","customerNo":"001","virtualAccountNo":"  123001","virtualAccountName":"Nama Pelanggan","trxId":"inv1","paymentRequestId":"payment1" }"#;
const COMPACT: &str = r#"{"partnerServiceId":"  123","customerNo":"001","virtualAccountNo":"  123001","virtualAccountName":"Nama Pelanggan","trxId":"inv1","paymentRequestId":"payment1"}"#;

async fn make_app(dir: &tempfile::TempDir) -> (Router, Doku, Vec<Channel>) {
    let mut doku = Doku::default();
    let mut channels = Vec::new();
    for (mode, key, encryption) in [
        (Mode::Sandbox, "sandbox-key", [3; 32]),
        (Mode::Production, "production-key", [4; 32]),
    ] {
        channels.push(
            doku.add_channel(
                mode,
                &test_db(),
                &test_prefix(dir),
                "merchant".into(),
                key.into(),
                encryption,
                None,
            )
            .await
            .unwrap(),
        );
    }
    let relay = Relay::new(
        Settings::new(ADMIN, "http://localhost:3000".into()),
        channels.clone(),
    );
    (
        relay_server::router(relay, doku.clone(), Midtrans::default()),
        doku,
        channels,
    )
}

async fn call(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let body = to_bytes(res.into_body(), 1_000_000).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn admin(method: &str, path: &str, content: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {ADMIN}"))
        .header("content-type", "application/json")
        .body(Body::from(content.to_string()))
        .unwrap()
}

fn webhook(path: &str, key: &str, body: &str, compact: &str) -> Request<Body> {
    webhook_with_token(path, key, body, compact, "fixture-token")
}

fn webhook_with_token(
    path: &str,
    key: &str,
    body: &str,
    compact: &str,
    token: &str,
) -> Request<Body> {
    let timestamp = chrono::Utc::now().to_rfc3339();
    let digest = hex::encode(Sha256::digest(compact));
    let mut mac = Hmac::<Sha512>::new_from_slice(key.as_bytes()).unwrap();
    mac.update(format!("POST:{path}:{token}:{digest}:{timestamp}").as_bytes());
    Request::post(path)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .header("x-partner-id", "merchant")
        .header("channel-id", "VA004")
        .header("x-external-id", "123")
        .header("x-timestamp", timestamp)
        .header("x-signature", STANDARD.encode(mac.finalize().into_bytes()))
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn dgpc_issues_b2b_token_and_requires_it_for_the_matching_mode() {
    let dir = tempfile::tempdir().unwrap();
    let doku_key = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
    let merchant = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
    let doku_public = RsaPublicKey::from(&doku_key)
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let merchant_public = RsaPublicKey::from(&merchant)
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let merchant_private = merchant.to_pkcs8_pem(LineEnding::LF).unwrap();
    let mut doku = Doku::default();
    let keys = || B2bKeys {
        client_key: "doku-fixture",
        doku_public: doku_public.as_bytes(),
        merchant_private: merchant_private.as_bytes(),
        merchant_public: merchant_public.as_bytes(),
    };
    let sandbox = doku
        .add_channel(
            Mode::Sandbox,
            &test_db(),
            &test_prefix(&dir),
            "merchant".into(),
            "sandbox-key".into(),
            [3; 32],
            Some(keys()),
        )
        .await
        .unwrap();
    let production = doku
        .add_channel(
            Mode::Production,
            &test_db(),
            &test_prefix(&dir),
            "merchant".into(),
            "production-key".into(),
            [4; 32],
            None,
        )
        .await
        .unwrap();
    let mixed = relay_server::router(
        Relay::new(
            Settings::new(ADMIN, "https://example.com".into()),
            [sandbox.clone(), production],
        ),
        doku.clone(),
        Midtrans::default(),
    );
    let production_payment = "/webhooks/doku/production/v1/transfer-va/payment";
    let production_token = "/webhooks/doku/production/v1.0/access-token/b2b";
    let (_, mixed_modes) = call(&mixed, admin("GET", "/api/channels", Value::Null)).await;
    // Channels list Production first. Only Sandbox has the B2B token URL here.
    assert_eq!(mixed_modes[0]["mode"], "production");
    assert_eq!(mixed_modes[1]["mode"], "sandbox");
    assert!(mixed_modes[1]["endpoints"][0]["label"] == "Token URL B2B");
    assert!(
        mixed_modes[0]["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["label"] != "Token URL B2B")
    );
    assert_eq!(
        call(
            &mixed,
            Request::post(production_token).body(Body::empty()).unwrap()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &mixed,
            webhook(production_payment, "production-key", BODY, COMPACT)
        )
        .await
        .0,
        StatusCode::OK
    );
    let production = doku
        .add_channel(
            Mode::Production,
            &test_db(),
            &test_prefix(&dir),
            "merchant".into(),
            "production-key".into(),
            [4; 32],
            Some(keys()),
        )
        .await
        .unwrap();
    let app = relay_server::router(
        Relay::new(
            Settings::new(ADMIN, "https://example.com".into()),
            [sandbox, production],
        ),
        doku,
        Midtrans::default(),
    );
    let token_path = "/webhooks/doku/sandbox/v1.0/access-token/b2b";
    let scope = "/webhooks/doku/sandbox/v1/transfer-va/payment";
    let timestamp = chrono::Utc::now().to_rfc3339();
    let message = format!("doku-fixture|{timestamp}");
    let signature: Signature = SigningKey::<Sha256>::new(doku_key).sign(message.as_bytes());
    let request = Request::post(token_path)
        .header("content-type", "application/json")
        .header("x-client-key", "doku-fixture")
        .header("x-timestamp", timestamp)
        .header("x-signature", STANDARD.encode(signature.to_bytes()))
        .body(Body::from(r#"{"grantType":"client_credentials"}"#))
        .unwrap();
    let (status, response) = call(&app, request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["responseCode"], "2007300");
    let token = response["accessToken"].as_str().unwrap();
    assert_eq!(
        call(&app, webhook(scope, "sandbox-key", BODY, COMPACT))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            webhook_with_token(production_payment, "production-key", BODY, COMPACT, token)
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, response) = call(
        &app,
        webhook_with_token(scope, "sandbox-key", BODY, COMPACT, token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["responseCode"], "2002500");
    let (_, modes) = call(&app, admin("GET", "/api/channels", Value::Null)).await;
    assert_eq!(
        modes[1]["endpoints"][0]["url"],
        format!("https://example.com{token_path}")
    );
    let (_, events) = call(&app, admin("GET", "/api/doku/sandbox/events", Value::Null)).await;
    assert_eq!(events.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn fan_out_snapshot_deduplicates_and_keeps_modes_independent() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    for (mode, name, active) in [
        ("sandbox", "a", true),
        ("sandbox", "b", true),
        ("sandbox", "c", false),
        ("production", "a", true),
    ] {
        let (status, _) = call(
            &app,
            admin(
                "POST",
                &format!("/api/doku/{mode}/destinations"),
                json!({
                    "name":name,"url":format!("https://{name}.example.com/hook"),"active":active,
                    "bearerToken":"target-secret"
                }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let sandbox = "/webhooks/doku/sandbox/v1/transfer-va/payment";
    let production = "/webhooks/doku/production/v1/transfer-va/payment";
    let (status, ack) = call(&app, webhook(sandbox, "sandbox-key", BODY, COMPACT)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ack["responseCode"], "2002500");
    assert_eq!(ack["virtualAccountData"]["partnerServiceId"], "  123");
    assert_eq!(
        call(&app, webhook(sandbox, "sandbox-key", BODY, COMPACT))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, webhook(production, "sandbox-key", BODY, COMPACT))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, webhook(production, "production-key", BODY, COMPACT))
            .await
            .0,
        StatusCode::OK
    );
    for (mode, jobs) in [("sandbox", 2), ("production", 1)] {
        let (_, page) = call(
            &app,
            admin("GET", &format!("/api/doku/{mode}/events"), Value::Null),
        )
        .await;
        assert_eq!(page.as_array().unwrap().len(), 1);
        assert_eq!(page[0]["deliveries"].as_array().unwrap().len(), jobs);
    }
}

#[tokio::test]
async fn credential_values_never_appear_in_admin_responses_and_header_names_are_unique() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    let path = "/api/doku/sandbox/destinations";
    let payload = json!({
        "name":"Billing", "url":"https://billing.example.com/notify", "active":true,
        "bearerToken":"fixture-bearer", "headers":[
            {"name":"X-API-Key","value":"fixture-key"},
            {"name":"X-Merchant-Id","value":"fixture-merchant"}
        ]
    });
    let (status, created) = call(&app, admin("POST", path, payload.clone())).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        created["headerNames"],
        json!(["X-API-Key", "X-Merchant-Id"])
    );
    let (_, listed) = call(&app, admin("GET", path, Value::Null)).await;
    assert!(!listed.to_string().contains("fixture-"));
    let (status, error) = call(
        &app,
        admin("POST", path, json!({"active":"fixture-malformed-secret"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.get("error").is_some());
    assert!(!error.to_string().contains("fixture-malformed-secret"));
    let mut duplicate = payload;
    duplicate["headers"][1]["name"] = json!("x-api-key");
    assert_eq!(
        call(&app, admin("POST", path, duplicate)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&app, Request::get(path).body(Body::empty()).unwrap())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn debit_rejects_modified_payload_and_acknowledges_valid_callback() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    let path = "/webhooks/doku/sandbox/v1.0/debit/notify";
    let body = r#"{"originalPartnerReferenceNo":"order-1","originalReferenceNo":"doku-1","originalExternalId":"1234","latestTransactionStatus":"00","transactionStatusDesc":"Success","amount":{"value":"10000.00","currency":"IDR"}}"#;
    let modified = body.replace("10000.00", "30000.00");
    assert_eq!(
        call(&app, webhook(path, "sandbox-key", &modified, body))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, ack) = call(&app, webhook(path, "sandbox-key", body, body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ack["responseCode"], "2005600");
    let code = ack["approvalCode"].as_str().unwrap();
    assert_eq!(code.len(), 12);
    assert!(code.bytes().all(|byte| byte.is_ascii_digit()));
    let (_, retry) = call(&app, webhook(path, "sandbox-key", body, body)).await;
    assert_eq!(retry["approvalCode"], code);
}

#[tokio::test]
async fn refund_payload_is_not_acknowledged_as_a_payment() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    let path = "/webhooks/doku/sandbox/v1.0/debit/notify";
    let body = r#"{"originalPartnerReferenceNo":"order-1","originalReferenceNo":"doku-1","originalExternalId":"1234","latestTransactionStatus":"00","transactionStatusDesc":"Success","amount":{"value":"10000.00","currency":"IDR"},"additionalInfo":{"refundNo":"refund-01"}}"#;
    assert_eq!(
        call(&app, webhook(path, "sandbox-key", body, body)).await.0,
        StatusCode::BAD_REQUEST
    );
    let (_, events) = call(&app, admin("GET", "/api/doku/sandbox/events", Value::Null)).await;
    assert_eq!(events, json!([]));
}

#[tokio::test]
async fn va_without_payment_id_deduplicates_using_signed_body() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    let path = "/webhooks/doku/sandbox/v1/transfer-va/payment";
    let body = COMPACT.replace(r#","paymentRequestId":"payment1""#, "");
    let mut duplicate = webhook(path, "sandbox-key", &body, &body);
    duplicate
        .headers_mut()
        .insert("x-external-id", "124".parse().unwrap());
    let (first, second) = tokio::join!(
        call(&app, webhook(path, "sandbox-key", &body, &body)),
        call(&app, duplicate),
    );
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(second.0, StatusCode::OK);
    let (_, events) = call(&app, admin("GET", "/api/doku/sandbox/events", Value::Null)).await;
    assert_eq!(events.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn va_v11_echoes_required_payment_fields() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    let path = "/webhooks/doku/sandbox/v1.1/transfer-va/payment";
    let body = r#"{"partnerServiceId":"  123","customerNo":"001","virtualAccountNo":"  123001","virtualAccountName":"Nama Pelanggan","trxId":"inv1","paymentRequestId":"5d9d57664f450e53dac1e1123069688b2026-12-10T14:37:50+07:00","paidAmount":{"value":"123.00","currency":"IDR"}}"#;
    assert_eq!(
        call(&app, webhook(path, "sandbox-key", COMPACT, COMPACT))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, ack) = call(&app, webhook(path, "sandbox-key", body, body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ack["virtualAccountData"]["paidAmount"],
        json!({"value":"123.00","currency":"IDR"})
    );
    let (_, events) = call(&app, admin("GET", "/api/doku/sandbox/events", Value::Null)).await;
    assert_eq!(events[0]["amount"], "123.00");
    assert_eq!(events[0]["customer"], "Nama Pelanggan");
    assert_eq!(
        ack["virtualAccountData"]["paymentRequestId"],
        "5d9d57664f450e53dac1e1123069688b2026-12-10T14:37:50+07:00"
    );
}

#[tokio::test]
async fn qris_mpm_acknowledges_valid_callback_and_deduplicates() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    let path = "/webhooks/doku/sandbox/v1.0/qr/qr-mpm-notify";
    let body = r#"{"originalPartnerReferenceNo":"qris-inv-1","originalReferenceNo":"doku-qr-1","amount":{"value":"150000.00","currency":"IDR"},"paidTime":"2026-12-11T09:00:00+07:00"}"#;

    let (status, ack) = call(&app, webhook(path, "sandbox-key", body, body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ack,
        json!({"responseCode":"2005200","responseMessage":"Successful"})
    );

    let mut duplicate = webhook(path, "sandbox-key", body, body);
    duplicate
        .headers_mut()
        .insert("x-external-id", "124".parse().unwrap());
    let (dup_status, _) = call(&app, duplicate).await;
    assert_eq!(dup_status, StatusCode::OK);

    let (_, events) = call(&app, admin("GET", "/api/doku/sandbox/events", Value::Null)).await;
    let list = events.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["profile"], "qris");
    assert_eq!(list[0]["reference"], "qris-inv-1");
    assert_eq!(list[0]["amount"], "150000.00");

    let (_, envs) = call(&app, admin("GET", "/api/channels", Value::Null)).await;
    let sandbox = envs
        .as_array()
        .unwrap()
        .iter()
        .find(|channel| channel["mode"] == "sandbox")
        .unwrap();
    let callbacks = sandbox["endpoints"].as_array().unwrap();
    assert!(
        callbacks.iter().any(|item| item["url"]
            == "http://localhost:3000/webhooks/doku/sandbox/v1.0/qr/qr-mpm-notify")
    );
}

#[tokio::test]
async fn webhook_responses_include_x_timestamp_and_snap_error_codes() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, _) = make_app(&dir).await;
    let path = "/webhooks/doku/sandbox/v1.0/qr/qr-mpm-notify";
    let body = r#"{"originalPartnerReferenceNo":"qris-inv-2","amount":{"value":"50000.00","currency":"IDR"}}"#;

    let ok_res = app
        .clone()
        .oneshot(webhook(path, "sandbox-key", body, body))
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    assert!(ok_res.headers().contains_key("x-timestamp"));

    let bad_sig = webhook(path, "wrong-key", body, body);
    let err_res = app.clone().oneshot(bad_sig).await.unwrap();
    assert_eq!(err_res.status(), StatusCode::UNAUTHORIZED);
    assert!(err_res.headers().contains_key("x-timestamp"));
    let err_bytes = to_bytes(err_res.into_body(), 1_000_000).await.unwrap();
    let err_json: Value = serde_json::from_slice(&err_bytes).unwrap();
    assert_eq!(err_json["responseCode"], "4012501");

    let invalid_res = app
        .clone()
        .oneshot(webhook(path, "sandbox-key", "{}", "{}"))
        .await
        .unwrap();
    assert_eq!(invalid_res.status(), StatusCode::BAD_REQUEST);
    assert!(invalid_res.headers().contains_key("x-timestamp"));
    let invalid_bytes = to_bytes(invalid_res.into_body(), 1_000_000).await.unwrap();
    let invalid_json: Value = serde_json::from_slice(&invalid_bytes).unwrap();
    assert_eq!(invalid_json["responseCode"], "4002500");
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
async fn signature_path_follows_the_webhook_url_not_the_dashboard_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let (_, doku, channels) = make_app(&dir).await;
    let payment = "/webhooks/doku/sandbox/v1/transfer-va/payment";
    let behind_orbit = || Settings::new(ADMIN, "https://orbit.example/tools/relay".into());

    // DOKU was given the Orbit URL, so it signs the prefixed path.
    let prefixed = relay_server::router(
        Relay::new(behind_orbit(), channels.clone()),
        doku.clone(),
        Midtrans::default(),
    );
    let request = || webhook(payment, "sandbox-key", BODY, COMPACT);
    assert_eq!(call(&prefixed, request()).await.0, StatusCode::UNAUTHORIZED);

    // With its own webhook domain the signed path has no prefix.
    let mut settings = behind_orbit();
    settings.webhook_url = "https://relay.example".into();
    let own_domain =
        relay_server::router(Relay::new(settings, channels), doku, Midtrans::default());
    assert_eq!(call(&own_domain, request()).await.0, StatusCode::OK);
}
