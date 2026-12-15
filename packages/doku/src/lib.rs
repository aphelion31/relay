//! Purpose: DOKU SNAP lib protocol support.
//! Caller: relay-server and DOKU protocol tests.
//! Dependencies: DOKU SNAP cryptography and HTTP types.
//! Main functions: Signature verification and token handling.
//! Side effects: None.

mod notification;
mod token;

use http::{HeaderMap, header};

pub use notification::{Invalid, Notification, Profile, sign_symmetric, verify};
pub use token::{TokenAuthority, TokenError, TokenResponse};

fn unique_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    (values.next().is_none() && !first.is_empty()).then_some(first)
}

pub fn bearer_token(headers: &HeaderMap) -> Result<Option<&str>, TokenError> {
    if !headers.contains_key(header::AUTHORIZATION) {
        return Ok(None);
    }
    let (scheme, token) = unique_header(headers, header::AUTHORIZATION.as_str())
        .and_then(|value| value.split_once(' '))
        .ok_or(TokenError::InvalidToken)?;
    if !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || !token.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(TokenError::InvalidToken);
    }
    Ok(Some(token))
}
