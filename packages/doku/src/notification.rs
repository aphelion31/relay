//! Purpose: DOKU SNAP notification protocol support.
//! Caller: relay-server and DOKU protocol tests.
//! Dependencies: DOKU SNAP cryptography and HTTP types.
//! Main functions: Signature verification and token handling.
//! Side effects: None.

use crate::{bearer_token, unique_header};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use http::HeaderMap;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256, Sha512};
use subtle::ConstantTimeEq;

#[derive(Clone, Copy)]
pub enum Profile {
    VirtualAccount,
    VirtualAccountV11,
    Debit,
    Qris,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Self::VirtualAccount | Self::VirtualAccountV11 => "virtual-account",
            Self::Debit => "debit",
            Self::Qris => "qris",
        }
    }
}

pub struct Notification {
    pub profile: Profile,
    pub external_id: String,
    pub identity: String,
    pub reference: String,
    pub status: Option<String>,
    pub ack: Value,
}

pub enum Invalid {
    Input,
    Signature,
}

pub fn verify(
    headers: &HeaderMap,
    body: &[u8],
    path: &str,
    profile: Profile,
    partner_id: &str,
    secret: &str,
    max_age_seconds: i64,
) -> Result<Notification, Invalid> {
    let read = |name| unique_header(headers, name).ok_or(Invalid::Signature);
    let partner = read("x-partner-id")?;
    if !bool::from(partner.as_bytes().ct_eq(partner_id.as_bytes())) {
        return Err(Invalid::Signature);
    }
    let timestamp = read("x-timestamp")?;
    let parsed = DateTime::parse_from_rfc3339(timestamp).map_err(|_| Invalid::Signature)?;
    let age = Utc::now().signed_duration_since(parsed).num_seconds();
    if age < -300 || age > max_age_seconds {
        return Err(Invalid::Signature);
    }
    let access_token = match bearer_token(headers).map_err(|_| Invalid::Signature)? {
        Some(token) => token,
        None if matches!(profile, Profile::Debit | Profile::Qris) => "",
        None => return Err(Invalid::Signature),
    };
    let encoded = read("x-signature")?;
    let signature = if encoded.len() == 128 {
        hex::decode(encoded).map_err(|_| Invalid::Signature)?
    } else {
        STANDARD.decode(encoded).map_err(|_| Invalid::Signature)?
    };
    let external_id = read("x-external-id")?;
    if external_id.len() > 64
        || !external_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Invalid::Input);
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| Invalid::Input)?;
    let object = value.as_object().ok_or(Invalid::Input)?;
    let digest = hex::encode(Sha256::digest(compact_json(body)));
    let mut mac =
        Hmac::<Sha512>::new_from_slice(secret.as_bytes()).map_err(|_| Invalid::Signature)?;
    mac.update(format!("POST:{path}:{access_token}:{digest}:{timestamp}").as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| Invalid::Signature)?;

    let (reference, status, natural_id, mut ack) = match profile {
        Profile::VirtualAccount | Profile::VirtualAccountV11 => {
            let channel = unique_header(headers, "channel-id").ok_or(Invalid::Input)?;
            if channel.len() > 32 {
                return Err(Invalid::Input);
            }
            let reference = field(object, "trxId")?;
            let mut data = Map::new();
            for key in [
                "partnerServiceId",
                "customerNo",
                "virtualAccountNo",
                "virtualAccountName",
                "trxId",
            ] {
                data.insert(key.to_owned(), json!(field(object, key)?));
            }
            let payment_id = if object.contains_key("paymentRequestId")
                || matches!(profile, Profile::VirtualAccountV11)
            {
                let id = field(object, "paymentRequestId")?;
                if id.len() > 128 {
                    return Err(Invalid::Input);
                }
                data.insert("paymentRequestId".to_owned(), json!(id));
                Some(id)
            } else {
                None
            };
            if object.contains_key("paidAmount") || matches!(profile, Profile::VirtualAccountV11) {
                amount(object, "paidAmount")?;
            }
            for key in ["paidAmount", "virtualAccountTrxType", "additionalInfo"] {
                if let Some(value) = object.get(key) {
                    data.insert(key.to_owned(), value.clone());
                }
            }
            let id = payment_id.map(|id| json!([reference, id]).to_string());
            (
                reference,
                Some("00".to_owned()),
                id,
                json!({"responseCode":"2002500","responseMessage":"Success","virtualAccountData":data}),
            )
        }
        Profile::Debit => {
            if refund_fields(object)
                || object
                    .get("additionalInfo")
                    .and_then(Value::as_object)
                    .is_some_and(refund_fields)
            {
                return Err(Invalid::Input);
            }
            let reference = field(object, "originalPartnerReferenceNo")?;
            let status = field(object, "latestTransactionStatus")?;
            let doku_reference = field(object, "originalReferenceNo")?;
            let original_external_id = field(object, "originalExternalId")?;
            field(object, "transactionStatusDesc")?;
            amount(object, "amount")?;
            if status.len() != 2 || !status.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(Invalid::Input);
            }
            let id =
                Some(json!([reference, doku_reference, original_external_id, status]).to_string());
            (
                reference,
                Some(status.to_owned()),
                id,
                json!({"responseCode":"2005600","responseMessage":"Successful"}),
            )
        }
        Profile::Qris => {
            if refund_fields(object)
                || object
                    .get("additionalInfo")
                    .and_then(Value::as_object)
                    .is_some_and(refund_fields)
            {
                return Err(Invalid::Input);
            }
            let reference = field(object, "originalPartnerReferenceNo")
                .or_else(|_| field(object, "partnerReferenceNo"))?;
            amount(object, "amount")?;
            let status = match object.get("latestTransactionStatus") {
                Some(_) => {
                    let status = field(object, "latestTransactionStatus")?;
                    if status.len() != 2 || !status.bytes().all(|byte| byte.is_ascii_digit()) {
                        return Err(Invalid::Input);
                    }
                    status.to_owned()
                }
                None => "00".to_owned(),
            };
            let id = object
                .get("originalReferenceNo")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty() && value.len() <= 256)
                .map(|doku_reference| json!([reference, doku_reference, status]).to_string());
            (
                reference,
                Some(status),
                id,
                json!({"responseCode":"2005200","responseMessage":"Successful"}),
            )
        }
    };
    let identity = Sha256::digest(natural_id.unwrap_or(digest));
    if matches!(profile, Profile::Debit) {
        let mut prefix = [0_u8; 8];
        prefix.copy_from_slice(&identity[..8]);
        let code = u64::from_be_bytes(prefix) % 1_000_000_000_000;
        ack["approvalCode"] = json!(format!("{code:012}"));
    }
    Ok(Notification {
        profile,
        external_id: external_id.to_owned(),
        identity: hex::encode(identity),
        reference: reference.to_owned(),
        status,
        ack,
    })
}

fn field<'a>(body: &'a Map<String, Value>, key: &str) -> Result<&'a str, Invalid> {
    body.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty() && value.len() <= 256)
        .ok_or(Invalid::Input)
}

fn amount(body: &Map<String, Value>, key: &str) -> Result<(), Invalid> {
    let value = body
        .get(key)
        .and_then(Value::as_object)
        .ok_or(Invalid::Input)?;
    field(value, "value")?;
    field(value, "currency")?;
    Ok(())
}

fn refund_fields(body: &Map<String, Value>) -> bool {
    ["refundNo", "partnerRefundNo", "refundAmount"]
        .iter()
        .any(|key| body.contains_key(*key))
}

// The JSON is parsed before this runs. Keep member order, escapes and number
// spelling intact while removing insignificant JSON whitespace.
fn compact_json(body: &[u8]) -> Vec<u8> {
    let mut compact = Vec::with_capacity(body.len());
    let mut quoted = false;
    let mut escaped = false;
    for &byte in body {
        if quoted {
            compact.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else if !matches!(byte, b' ' | b'\t' | b'\r' | b'\n') {
            compact.push(byte);
            quoted = byte == b'"';
        }
    }
    compact
}

pub fn sign_symmetric(
    method: &str,
    path: &str,
    access_token: &str,
    body: &[u8],
    timestamp: &str,
    secret: &str,
) -> String {
    let digest = hex::encode(Sha256::digest(compact_json(body)));
    let mut mac = Hmac::<Sha512>::new_from_slice(secret.as_bytes())
        .expect("HMAC-SHA512 accepts keys of any length");
    mac.update(format!("{method}:{path}:{access_token}:{digest}:{timestamp}").as_bytes());
    STANDARD.encode(mac.finalize().into_bytes())
}
