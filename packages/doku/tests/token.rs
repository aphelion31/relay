//! Purpose: Verify DOKU B2B token issuance and validation.
//! Caller: cargo test -p relay-doku.
//! Dependencies: relay-doku, RSA and HTTP types.
//! Main functions: Token authority tests.
//! Side effects: Generates test RSA keys.

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Utc;
use http::HeaderMap;
use relay_doku::{TokenAuthority, TokenError};
use rsa::{
    RsaPrivateKey, RsaPublicKey,
    pkcs1v15::{Signature, SigningKey},
    pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding},
    rand_core::OsRng,
    signature::{SignatureEncoding, Signer},
};
use sha2::Sha256;
use std::sync::OnceLock;

fn keys() -> &'static (RsaPrivateKey, RsaPrivateKey) {
    static KEYS: OnceLock<(RsaPrivateKey, RsaPrivateKey)> = OnceLock::new();
    KEYS.get_or_init(|| {
        (
            RsaPrivateKey::new(&mut OsRng, 2048).unwrap(),
            RsaPrivateKey::new(&mut OsRng, 2048).unwrap(),
        )
    })
}

fn setup(mode: &str) -> TokenAuthority {
    let (doku, merchant) = keys();
    let doku_pem = RsaPublicKey::from(doku)
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let merchant_public = RsaPublicKey::from(merchant)
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let merchant_private = merchant.to_pkcs8_pem(LineEnding::LF).unwrap();
    TokenAuthority::new(
        "fixture-client",
        "fixture-merchant",
        mode,
        doku_pem.as_bytes(),
        merchant_private.as_bytes(),
        merchant_public.as_bytes(),
    )
    .unwrap()
}

fn headers(time: chrono::DateTime<Utc>) -> HeaderMap {
    let timestamp = time.to_rfc3339();
    let signature: Signature = SigningKey::<Sha256>::new(keys().0.clone())
        .sign(format!("fixture-client|{timestamp}").as_bytes());
    let mut headers = HeaderMap::new();
    headers.insert("x-client-key", "fixture-client".parse().unwrap());
    headers.insert("x-timestamp", timestamp.parse().unwrap());
    headers.insert(
        "x-signature",
        STANDARD.encode(signature.to_bytes()).parse().unwrap(),
    );
    headers
}

#[test]
fn issued_token_is_bound_to_merchant_and_environment_and_expires() {
    let sandbox = setup("sandbox");
    let production = setup("production");
    let now = Utc::now();
    let issued = sandbox
        .issue(&headers(now), br#"{"grantType":"client_credentials"}"#, now)
        .unwrap();
    assert_eq!(issued.expires_in, 900);
    assert!(sandbox.validate(&issued.access_token, now).is_ok());
    assert!(production.validate(&issued.access_token, now).is_err());
    assert!(
        sandbox
            .validate(&issued.access_token, now + chrono::Duration::seconds(900))
            .is_err()
    );
}

#[test]
fn rejects_wrong_issuer_signature_and_stale_timestamp() {
    let sandbox = setup("sandbox");
    let now = Utc::now();
    let body = br#"{"grantType":"client_credentials"}"#;
    let mut unknown = headers(now);
    unknown.insert("x-client-key", "different".parse().unwrap());
    assert!(matches!(
        sandbox.issue(&unknown, body, now),
        Err(TokenError::Client)
    ));
    assert!(matches!(
        sandbox.issue(&headers(now), br#"{"grantType":"refresh_token"}"#, now),
        Err(TokenError::Grant)
    ));
    let mut wrong = headers(now);
    wrong.insert("x-signature", "dGVzdA==".parse().unwrap());
    assert!(matches!(
        sandbox.issue(&wrong, body, now),
        Err(TokenError::Signature)
    ));
    let old = headers(now - chrono::Duration::minutes(6));
    assert!(matches!(
        sandbox.issue(&old, body, now),
        Err(TokenError::Timestamp)
    ));
}

#[test]
fn startup_rejects_an_undersized_doku_key() {
    let weak = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
    let doku_public = RsaPublicKey::from(&weak)
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let (_, merchant) = keys();
    let merchant_public = RsaPublicKey::from(merchant)
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let merchant_private = merchant.to_pkcs8_pem(LineEnding::LF).unwrap();
    assert!(matches!(
        TokenAuthority::new(
            "fixture-client",
            "fixture-merchant",
            "sandbox",
            doku_public.as_bytes(),
            merchant_private.as_bytes(),
            merchant_public.as_bytes(),
        ),
        Err(TokenError::Configuration)
    ));
}
