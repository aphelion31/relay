//! Purpose: Compose the embedded server-rendered dashboard.
//! Caller: relay-server router.
//! Dependencies: Axum, Askama, relay-core.
//! Main functions: router, render.
//! Side effects: Serves dashboard pages and static assets.
mod activity;
mod destinations;
mod integration;
mod session;
mod shell;
use askama::Template;
use axum::{
    Router,
    extract::Request,
    http::{HeaderValue, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use relay_core::Relay;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
};
pub(crate) fn render(template: impl Template) -> Response {
    match template.render() {
        Ok(html) => Html(html).into_response(),
        Err(error) => {
            tracing::error!(%error, "Template rendering failed");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
async fn security(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.entry("content-security-policy").or_insert(HeaderValue::from_static("default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}
/// Embedded static files: name, content type, content.
const ASSETS: [(&str, &str, &str); 9] = [
    (
        "sidebar.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/sidebar.js"),
    ),
    (
        "integration.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/integration.js"),
    ),
    (
        "app.css",
        "text/css; charset=utf-8",
        include_str!("../static/app.css"),
    ),
    (
        "app.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/app.js"),
    ),
    (
        "theme.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/theme.js"),
    ),
    (
        "basecoat.min.css",
        "text/css; charset=utf-8",
        include_str!("../static/vendor/basecoat.min.css"),
    ),
    (
        "basecoat.min.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/vendor/basecoat.min.js"),
    ),
    (
        "htmx.min.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/vendor/htmx.min.js"),
    ),
    (
        "relay-mark.svg",
        "image/svg+xml; charset=utf-8",
        include_str!("../static/relay-mark.svg"),
    ),
];
/// Cache key for asset URLs: a hash of the embedded files, so a rebuilt asset
/// gets a new URL and the year-long immutable cache never serves a stale one.
pub(crate) fn version() -> &'static str {
    static VERSION: LazyLock<String> = LazyLock::new(|| {
        let mut hasher = DefaultHasher::new();
        ASSETS.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    });
    &VERSION
}
async fn asset(path: axum::extract::Path<String>) -> Response {
    let Some((_, content_type, content)) = ASSETS.iter().find(|(name, ..)| *name == path.0) else {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, *content_type),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        *content,
    )
        .into_response()
}
pub fn router(relay: Relay) -> Router {
    let protected = Router::new()
        .route("/", get(shell::home))
        .route("/sign-out", axum::routing::post(session::sign_out))
        .merge(activity::routes())
        .merge(destinations::routes())
        .merge(integration::routes())
        .layer(middleware::from_fn_with_state(
            relay.clone(),
            session::authenticate,
        ));
    Router::new()
        .route(
            "/sign-in",
            get(session::sign_in_page).post(session::sign_in),
        )
        .route("/static/{path}", get(asset))
        .merge(protected)
        .layer(middleware::from_fn_with_state(relay.clone(), session::csrf))
        .layer(middleware::from_fn(security))
        .with_state(relay)
}
