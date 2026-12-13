//! Purpose: Authenticate dashboard sessions and reject cross-origin mutations.
//! Caller: Dashboard router and middleware.
//! Dependencies: HMAC-SHA256, relay-core, Axum.
//! Main functions: sign_in, sign_out, authenticate, csrf.
//! Side effects: Sets and clears the session cookie.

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
    version: &'static str,
}
#[derive(Deserialize)]
pub(crate) struct Login {
    token: String,
}
pub(crate) async fn sign_in_page() -> Response {
    crate::render(SignIn {
        error: false,
        version: env!("CARGO_PKG_VERSION"),
    })
}
pub(crate) async fn sign_in(State(relay): State<Relay>, Form(login): Form<Login>) -> Response {
    if !relay.is_admin(&login.token) {
        let mut res = crate::render(SignIn {
            error: true,
            version: env!("CARGO_PKG_VERSION"),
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
        "relay_session={exp}.{}; HttpOnly; SameSite=Strict; Path=/; Max-Age=43200{secure}",
        hex::encode(mac.finalize().into_bytes())
    );
    let mut response = Redirect::to("/").into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}
pub(crate) async fn sign_out() -> Response {
    let mut response = Redirect::to("/sign-in").into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("relay_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"),
    );
    response
}
fn valid(relay: &Relay, request: &Request) -> bool {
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
        if request.headers().contains_key("hx-request") {
            return (StatusCode::UNAUTHORIZED, [("hx-redirect", "/sign-in")]).into_response();
        }
        return Redirect::to("/sign-in").into_response();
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
            let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
            let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
            let scheme = if relay.settings().public_url.starts_with("https://") {
                "https"
            } else {
                "http"
            };
            host.is_some_and(|host| origin == Some(format!("{scheme}://{host}").as_str()))
        };
        if !allowed {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(request).await
}
