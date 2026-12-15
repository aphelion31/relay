//! Purpose: DOKU SNAP token protocol support.
//! Caller: relay-server and DOKU protocol tests.
//! Dependencies: DOKU SNAP cryptography and HTTP types.
//! Main functions: Signature verification and token handling.
//! Side effects: None.

use crate::unique_header;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chrono::{DateTime, Utc};
use http::HeaderMap;
use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, crypto, decode, encode,
};
use rsa::{
    RsaPublicKey, pkcs1::DecodeRsaPublicKey, pkcs8::DecodePublicKey, traits::PublicKeyParts,
};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

const LIFETIME: i64 = 900;
const ISSUER: &str = "doku-relay";
const MAX_TIMESTAMP_SKEW: i64 = 300;

pub struct TokenAuthority {
    client_key: String,
    merchant: String,
    audience: String,
    doku_public_key: DecodingKey,
    merchant_private_key: EncodingKey,
    merchant_public_key: DecodingKey,
    validation: Validation,
}

#[derive(Debug)]
pub enum TokenError {
    Client,
    Timestamp,
    Signature,
    Grant,
    InvalidToken,
    Configuration,
    Signing,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenResponse {
    pub response_code: &'static str,
    pub response_message: &'static str,
    pub access_token: String,
    pub token_type: &'static str,
    pub expires_in: i64,
    pub additional_info: &'static str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenRequest {
    grant_type: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Claims {
    issuer: String,
    client_id: String,
    aud: String,
    iat: i64,
    exp: i64,
}

impl TokenAuthority {
    pub fn new(
        client_key: &str,
        merchant: &str,
        audience: &str,
        doku_public_pem: &[u8],
        merchant_private_pem: &[u8],
        merchant_public_pem: &[u8],
    ) -> Result<Self, TokenError> {
        let doku_public_key = rsa_public_key(doku_public_pem)?;
        let merchant_private_key = EncodingKey::from_rsa_pem(merchant_private_pem)
            .map_err(|_| TokenError::Configuration)?;
        let merchant_public_key = rsa_public_key(merchant_public_pem)?;
        let challenge = b"DOKU SNAP merchant key check";
        let signature = crypto::sign(challenge, &merchant_private_key, Algorithm::RS256)
            .map_err(|_| TokenError::Configuration)?;
        if !crypto::verify(
            &signature,
            challenge,
            &merchant_public_key,
            Algorithm::RS256,
        )
        .unwrap_or(false)
        {
            return Err(TokenError::Configuration);
        }
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[audience]);
        validation.set_required_spec_claims(&["exp", "aud"]);
        // Check expiration against the same clock supplied by the caller.
        validation.validate_exp = false;
        Ok(Self {
            client_key: client_key.to_owned(),
            merchant: merchant.to_owned(),
            audience: audience.to_owned(),
            doku_public_key,
            merchant_private_key,
            merchant_public_key,
            validation,
        })
    }

    pub fn issue(
        &self,
        headers: &HeaderMap,
        body: &[u8],
        now: DateTime<Utc>,
    ) -> Result<TokenResponse, TokenError> {
        let client_key = unique_header(headers, "x-client-key").ok_or(TokenError::Client)?;
        if !bool::from(client_key.as_bytes().ct_eq(self.client_key.as_bytes())) {
            return Err(TokenError::Client);
        }
        let timestamp = unique_header(headers, "x-timestamp").ok_or(TokenError::Timestamp)?;
        let sent_at = DateTime::parse_from_rfc3339(timestamp).map_err(|_| TokenError::Timestamp)?;
        let age = now.signed_duration_since(sent_at).num_seconds();
        if !(-MAX_TIMESTAMP_SKEW..=MAX_TIMESTAMP_SKEW).contains(&age) {
            return Err(TokenError::Timestamp);
        }
        let encoded = unique_header(headers, "x-signature").ok_or(TokenError::Signature)?;
        let signature = STANDARD
            .decode(encoded)
            .map_err(|_| TokenError::Signature)?;
        let message = format!("{client_key}|{timestamp}");
        if !crypto::verify(
            &URL_SAFE_NO_PAD.encode(signature),
            message.as_bytes(),
            &self.doku_public_key,
            Algorithm::RS256,
        )
        .unwrap_or(false)
        {
            return Err(TokenError::Signature);
        }
        let request: TokenRequest = serde_json::from_slice(body).map_err(|_| TokenError::Grant)?;
        if request.grant_type != "client_credentials" {
            return Err(TokenError::Grant);
        }

        let iat = now.timestamp();
        let access_token = encode(
            &Header::new(Algorithm::RS256),
            &Claims {
                issuer: ISSUER.to_owned(),
                client_id: self.merchant.clone(),
                aud: self.audience.clone(),
                iat,
                exp: iat + LIFETIME,
            },
            &self.merchant_private_key,
        )
        .map_err(|_| TokenError::Signing)?;
        Ok(TokenResponse {
            response_code: "2007300",
            response_message: "Successful",
            access_token,
            token_type: "Bearer",
            expires_in: LIFETIME,
            additional_info: "",
        })
    }

    pub fn validate(&self, token: &str, now: DateTime<Utc>) -> Result<(), TokenError> {
        if token.len() > 4096 {
            return Err(TokenError::InvalidToken);
        }
        let claims = decode::<Claims>(token, &self.merchant_public_key, &self.validation)
            .map_err(|_| TokenError::InvalidToken)?
            .claims;
        let timestamp = now.timestamp();
        if claims.issuer != ISSUER
            || claims.client_id != self.merchant
            || claims.iat > timestamp + MAX_TIMESTAMP_SKEW
            || claims.exp <= timestamp
            || claims.exp.checked_sub(claims.iat) != Some(LIFETIME)
        {
            return Err(TokenError::InvalidToken);
        }
        Ok(())
    }
}

fn rsa_public_key(pem: &[u8]) -> Result<DecodingKey, TokenError> {
    let pem = std::str::from_utf8(pem).map_err(|_| TokenError::Configuration)?;
    let key = RsaPublicKey::from_public_key_pem(pem)
        .or_else(|_| RsaPublicKey::from_pkcs1_pem(pem))
        .map_err(|_| TokenError::Configuration)?;
    if !(2048..=8192).contains(&key.n().bits()) {
        return Err(TokenError::Configuration);
    }
    Ok(DecodingKey::from_rsa_raw_components(
        &key.n().to_bytes_be(),
        &key.e().to_bytes_be(),
    ))
}
