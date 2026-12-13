//! Purpose: Authenticate dashboard sessions and reject cross-origin mutations.
//! Caller: Dashboard router and middleware.
//! Dependencies: HMAC-SHA256, relay-core, Axum, shell::base.
//! Main functions: sign_in, sign_out, authenticate, csrf.
//! Side effects: Sets and clears the session cookie.

use crate::shell::base;
use askama::Template;
use axum::{
    extract::{Form, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use hmac::{Hmac, Mac};
use relay_core::Relay;
use serde::Deserialize;
use sha2::Sha256;

#[derive(Template)]
#[template(path = "sign_in.html")]
struct SignIn {
    error: bool,
    base: String,
    version: &'static str,
}
#[derive(Deserialize)]
pub(crate) struct Login {
    token: String,
}
pub(crate) async fn sign_in_page(State(relay): State<Relay>, request: Request) -> Response {
    // Already signed in, or embedded behind a proxy that sends the admin bearer:
    // the token form would be a dead end, so go to the dashboard.
    if valid(&relay, &request) {
        return Redirect::to(&format!("{}/", base(&relay))).into_response();
    }
    crate::render(SignIn {
        error: false,
        base: base(&relay).to_owned(),
        version: crate::version(),
    })
}
pub(crate) async fn sign_in(State(relay): State<Relay>, Form(login): Form<Login>) -> Response {
    if !relay.is_admin(&login.token) {
        let mut res = crate::render(SignIn {
            error: true,
            base: base(&relay).to_owned(),
            version: crate::version(),
        });
        *res.status_mut() = StatusCode::UNAUTHORIZED;
        return res;
    }
    let exp = chrono::Utc::now().timestamp() + 43200;
    let mut mac = Hmac::<Sha256>::new_from_slice(relay.settings().admin_token.as_bytes())
        .expect("HMAC accepts all key lengths");
    mac.update(format!("relay-session-v1:{exp}").as_bytes());
    let secure = if relay.settings().public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "relay_session={exp}.{}; HttpOnly; SameSite=Strict; Path={}/; Max-Age=43200{secure}",
        hex::encode(mac.finalize().into_bytes()),
        base(&relay)
    );
    let mut response = Redirect::to(&format!("{}/", base(&relay))).into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}
pub(crate) async fn sign_out(State(relay): State<Relay>) -> Response {
    let base = base(&relay);
    let mut response = Redirect::to(&format!("{base}/sign-in")).into_response();
    let cookie = format!("relay_session=; HttpOnly; SameSite=Strict; Path={base}/; Max-Age=0");
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}
/// A request is authenticated by the session cookie, or by the admin token as
/// a bearer credential. The bearer form is what the Orbit proxy sends after its
/// own SuperAdmin check, so an embedded dashboard needs no second sign-in.
fn valid(relay: &Relay, request: &Request) -> bool {
    let bearer = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if bearer.is_some_and(|token| relay.is_admin(token)) {
        return true;
    }
    let Some(value) = request
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.split(';')
                .find_map(|c| c.trim().strip_prefix("relay_session="))
        })
    else {
        return false;
    };
    let Some((exp, signature)) = value.split_once('.') else {
        return false;
    };
    let Ok(time) = exp.parse::<i64>() else {
        return false;
    };
    if time <= chrono::Utc::now().timestamp() {
        return false;
    }
    let Ok(signature) = hex::decode(signature) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(relay.settings().admin_token.as_bytes())
    else {
        return false;
    };
    mac.update(format!("relay-session-v1:{exp}").as_bytes());
    mac.verify_slice(&signature).is_ok()
}
pub(crate) async fn authenticate(
    State(relay): State<Relay>,
    request: Request,
    next: Next,
) -> Response {
    if !valid(&relay, &request) {
        let sign_in = format!("{}/sign-in", base(&relay));
        if request.headers().contains_key("hx-request") {
            return (StatusCode::UNAUTHORIZED, [("hx-redirect", sign_in)]).into_response();
        }
        return Redirect::to(&sign_in).into_response();
    }
    next.run(request).await
}
pub(crate) async fn csrf(State(relay): State<Relay>, request: Request, next: Next) -> Response {
    if !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        let headers = request.headers();
        let allowed = if let Some(site) = headers.get("sec-fetch-site") {
            site == "same-origin"
        } else {
            // Older clients: the Origin must be the public origin. The Host header
            // is not usable here because a reverse proxy may rewrite it.
            let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
            let public = relay.settings().public_url.as_str();
            let public = public.strip_suffix(base(&relay)).unwrap_or(public);
            origin == Some(public.trim_end_matches('/'))
        };
        if !allowed {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(request).await
}
