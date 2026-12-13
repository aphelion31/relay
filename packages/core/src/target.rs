//! Purpose: Destination input validation, sealed credentials and the SSRF-safe HTTP connection.
//! Caller: store.rs (save_destination), worker.rs (send).
//! Dependencies: AES-256-GCM, reqwest, DNS lookups.
//! Main functions: DestinationInput::prepare, Credentials::{seal, open, http_headers}, connection.
//! Side effects: connection() resolves DNS.

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, AeadCore, OsRng, Payload},
};
use anyhow::{Result, anyhow};
use reqwest::{
    Client, Url,
    header::{self, HeaderMap, HeaderName, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, time::Duration};

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Credentials {
    pub bearer_token: Option<String>,
    pub headers: Vec<CustomHeader>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct CustomHeader {
    pub name: String,
    pub value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DestinationInput {
    pub name: String,
    pub url: String,
    pub active: bool,
    pub bearer_token: Option<String>,
    pub headers: Option<Vec<HeaderInput>>,
}

#[derive(Deserialize)]
pub struct HeaderInput {
    pub name: String,
    pub value: Option<String>,
}

impl DestinationInput {
    pub(crate) fn prepare(
        self,
        previous: Credentials,
    ) -> Result<(String, String, bool, Credentials), &'static str> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err("Nama website harus berisi 1 sampai 80 karakter.");
        }
        let url = validate_url(self.url.trim())?;
        let bearer_token = self
            .bearer_token
            .or(previous.bearer_token)
            .filter(|token| !token.is_empty());
        let headers = match self.headers {
            None => previous.headers,
            Some(items) => items
                .into_iter()
                .map(|item| {
                    let value = item
                        .value
                        .or_else(|| {
                            previous
                                .headers
                                .iter()
                                .find(|old| old.name.eq_ignore_ascii_case(&item.name))
                                .map(|old| old.value.clone())
                        })
                        .ok_or("Isi nilai untuk setiap header baru.")?;
                    Ok(CustomHeader {
                        name: item.name,
                        value,
                    })
                })
                .collect::<Result<Vec<_>, &'static str>>()?,
        };
        let credentials = Credentials {
            bearer_token,
            headers,
        };
        credentials.http_headers()?;
        Ok((name.to_owned(), url.to_string(), self.active, credentials))
    }
}

impl Credentials {
    pub(crate) fn http_headers(&self) -> Result<HeaderMap, &'static str> {
        let mut headers = HeaderMap::new();
        if let Some(token) = &self.bearer_token {
            if token.len() > 8192 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err("Bearer Token tidak valid.");
            }
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| "Bearer Token tidak valid.")?;
            value.set_sensitive(true);
            headers.insert(header::AUTHORIZATION, value);
        }
        if self.headers.len() > 32 {
            return Err("Gunakan paling banyak 32 custom header.");
        }
        for item in &self.headers {
            if item.name.len() > 128 || item.value.trim().is_empty() || item.value.len() > 8192 {
                return Err("Nama atau nilai custom header tidak valid.");
            }
            let name = HeaderName::from_bytes(item.name.as_bytes())
                .map_err(|_| "Nama custom header tidak valid.")?;
            if reserved(name.as_str()) || headers.contains_key(&name) {
                return Err("Nama header sudah dipakai atau dicadangkan.");
            }
            let mut value = HeaderValue::from_str(&item.value)
                .map_err(|_| "Nilai custom header tidak valid.")?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        if headers.is_empty() {
            return Err("Tambahkan Bearer Token atau custom header.");
        }
        Ok(headers)
    }

    pub(crate) fn seal(&self, key: &[u8; 32], destination: &str) -> Result<Vec<u8>> {
        let cipher = Aes256Gcm::new(key.into());
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let serialized = serde_json::to_vec(self)?;
        let ciphertext = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: &serialized,
                    aad: destination.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("destination credential encryption failed"))?;
        let mut sealed = nonce.to_vec();
        sealed.extend(ciphertext);
        Ok(sealed)
    }

    pub(crate) fn open(sealed: &[u8], key: &[u8; 32], destination: &str) -> Result<Self> {
        let (nonce, ciphertext) = sealed
            .split_at_checked(12)
            .ok_or_else(|| anyhow!("invalid credential record"))?;
        let cipher = Aes256Gcm::new(key.into());
        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: destination.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("destination credential decryption failed"))?;
        serde_json::from_slice(&plaintext)
            .map_err(|_| anyhow!("invalid decrypted credential record"))
    }
}

fn reserved(name: &str) -> bool {
    name.starts_with("x-relay-")
        || name.starts_with("x-doku-")
        || name.starts_with("x-midtrans-")
        || name.starts_with("proxy-")
        || matches!(
            name,
            "host"
                | "connection"
                | "content-length"
                | "content-type"
                | "transfer-encoding"
                | "content-encoding"
                | "upgrade"
                | "trailer"
                | "te"
                | "expect"
                | "keep-alive"
        )
}

fn validate_url(value: &str) -> Result<Url, &'static str> {
    let url = Url::parse(value).map_err(|_| "Masukkan URL HTTPS yang valid.")?;
    let host = url.host_str().ok_or("URL tujuan memerlukan nama domain.")?;
    if value.len() > 2048
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || host.contains(':')
        || host.parse::<IpAddr>().is_ok()
        || !host.contains('.')
        || host.ends_with('.')
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return Err("Gunakan URL HTTPS dengan domain publik dan tanpa kredensial di URL.");
    }
    Ok(url)
}

fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 192 && b == 0 && matches!(c, 0 | 192))
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && matches!(b, 18 | 19)))
        }
        IpAddr::V6(ip) => {
            let [first, second, third, _, _, _, _, _] = ip.segments();
            // Permit global unicast, excluding special-purpose and documentation blocks.
            first & 0xe000 == 0x2000
                && !(first == 0x2001 && (second < 0x0200 || second == 0x0db8))
                && first != 0x2002
                && !(first == 0x3fff && second & 0xf000 == 0)
                && !(first == 0x2620 && second == 0x004f && third == 0x8000)
        }
    }
}

pub(crate) async fn connection(
    value: &str,
    timeout: Duration,
) -> Result<(Client, Url), ConnectionError> {
    let url = validate_url(value).map_err(|_| ConnectionError::Blocked)?;
    let host = url.host_str().ok_or(ConnectionError::Blocked)?;
    let port = url
        .port_or_known_default()
        .ok_or(ConnectionError::Blocked)?;
    let addresses = tokio::time::timeout(timeout, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| ConnectionError::Network)?
        .map_err(|_| ConnectionError::Network)?
        .collect::<Vec<_>>();
    if addresses.is_empty()
        || addresses
            .iter()
            .any(|address| !public_address(address.ip()))
    {
        return Err(ConnectionError::Blocked);
    }
    let client = Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .https_only(true)
        .connect_timeout(timeout)
        .timeout(timeout)
        .resolve_to_addrs(host, &addresses)
        .build()
        .map_err(|_| ConnectionError::Network)?;
    Ok((client, url))
}

pub(crate) enum ConnectionError {
    Blocked,
    Network,
}
