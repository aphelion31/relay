//! Purpose: Parse and authenticate Midtrans payment notifications.
//! Caller: apps/server webhook routes.
//! Dependencies: serde_json, sha2, subtle, hex.
//! Main functions: verify, Notification.
//! Side effects: None.

use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};
use subtle::ConstantTimeEq;

#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    Input,
    Signature,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Notification {
    pub order_id: String,
    pub transaction_id: String,
    pub transaction_status: String,
    pub status_code: String,
    pub gross_amount: String,
    pub fraud_status: String,
    pub payment_type: String,
    pub customer_name: String,
    pub customer_email: String,
    pub identity: String,
}

pub fn verify(body: &[u8], server_key: &str) -> Result<Notification, Invalid> {
    let value: Value = serde_json::from_slice(body).map_err(|_| Invalid::Input)?;
    let object = value.as_object().ok_or(Invalid::Input)?;
    // The four signed fields must be short strings. Everything else is display
    // data: a correctly signed notification is never rejected over it.
    let required = |name: &str| -> Result<String, Invalid> {
        match object.get(name) {
            Some(Value::String(s)) if !s.is_empty() && s.len() <= MAX_FIELD => Ok(s.clone()),
            _ => Err(Invalid::Signature),
        }
    };
    let order_id = required("order_id")?;
    let status_code = required("status_code")?;
    let gross_amount = required("gross_amount")?;
    let signature = required("signature_key")?;
    let mut expected = Sha512::new();
    for part in [&order_id, &status_code, &gross_amount, server_key] {
        expected.update(part.as_bytes());
    }
    let decoded = hex::decode(signature).map_err(|_| Invalid::Signature)?;
    if !bool::from(expected.finalize().as_slice().ct_eq(&decoded)) {
        return Err(Invalid::Signature);
    }
    let transaction_id = display(object.get("transaction_id"));
    let transaction_status = display(object.get("transaction_status"));
    let fraud_status = display(object.get("fraud_status"));
    let customer = object.get("customer_details");
    let mut hash = Sha256::new();
    for part in [
        &order_id,
        &transaction_id,
        &transaction_status,
        &status_code,
        &fraud_status,
    ] {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    }
    Ok(Notification {
        order_id,
        transaction_id,
        transaction_status,
        status_code,
        gross_amount,
        fraud_status,
        payment_type: display(object.get("payment_type")),
        customer_name: display(customer.and_then(|value| value.get("full_name"))),
        customer_email: display(customer.and_then(|value| value.get("email"))),
        identity: hex::encode(hash.finalize()),
    })
}

/// Longest stored field, in bytes.
const MAX_FIELD: usize = 256;

/// An optional display field: a string cut to MAX_FIELD bytes, anything else is empty.
fn display(value: Option<&Value>) -> String {
    let text = value.and_then(Value::as_str).unwrap_or_default();
    let mut end = text.len().min(MAX_FIELD);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signature_and_input() {
        let signature = hex::encode(Sha512::digest(b"order20010key"));
        let body = format!(
            r#"{{"order_id":"order","status_code":"200","gross_amount":"10","signature_key":"{}"}}"#,
            signature.to_uppercase()
        );
        assert_eq!(verify(body.as_bytes(), "key").unwrap().order_id, "order");
        assert_eq!(verify(body.as_bytes(), "wrong"), Err(Invalid::Signature));
        assert_eq!(verify(b"[]", "key"), Err(Invalid::Input));
        assert_eq!(verify(b"{}", "key"), Err(Invalid::Signature));
    }

    #[test]
    fn signed_notification_survives_odd_display_fields() {
        let signature = hex::encode(Sha512::digest(b"order20010key"));
        let long = "é".repeat(300);
        let body = format!(
            r#"{{"order_id":"order","status_code":"200","gross_amount":"10","signature_key":"{signature}",
                "transaction_id":42,"fraud_status":null,"payment_type":["qris"],
                "customer_details":{{"full_name":"{long}","email":7}}}}"#
        );
        let notification = verify(body.as_bytes(), "key").unwrap();
        assert_eq!(notification.transaction_id, "");
        assert_eq!(notification.payment_type, "");
        assert_eq!(notification.customer_email, "");
        assert_eq!(notification.customer_name.len(), 256);
    }
}
