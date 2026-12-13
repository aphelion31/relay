//! Purpose: Shared dashboard shell, channel selection and presentation helpers.
//! Caller: Dashboard page handlers.
//! Dependencies: relay-core, Askama, chrono.
//! Main functions: shell, channel, home, notify.
//! Side effects: None.

use askama::Template;
use axum::{
    extract::State,
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use relay_core::{Channel, Mode, Provider, Relay};

pub(crate) struct Choice {
    pub label: String,
    pub url: String,
    pub selected: bool,
}
pub(crate) struct Shell {
    pub choices: Vec<Choice>,
    pub root: String,
    pub section: String,
    pub production: bool,
    pub version: &'static str,
}
pub(crate) fn channel<'a>(relay: &'a Relay, provider: &str, mode: &str) -> Option<&'a Channel> {
    relay.channel(Provider::parse(provider)?, Mode::parse(mode)?)
}
pub(crate) fn shell(relay: &Relay, channel: &Channel, section: &str) -> Shell {
    let root = format!("/c/{}/{}", channel.provider().name(), channel.mode().name());
    let choices = relay
        .channels()
        .map(|c| Choice {
            label: format!("{} {}", c.provider().label(), c.mode().label()),
            url: format!("/c/{}/{}/{}", c.provider().name(), c.mode().name(), section),
            selected: c.provider() == channel.provider() && c.mode() == channel.mode(),
        })
        .collect();
    Shell {
        choices,
        root,
        section: section.into(),
        production: channel.mode() == Mode::Production,
        version: crate::version(),
    }
}
#[derive(Template)]
#[template(path = "not_found.html")]
struct NotFound {
    version: &'static str,
}
pub(crate) fn not_found() -> Response {
    let mut r = crate::render(NotFound {
        version: crate::version(),
    });
    *r.status_mut() = StatusCode::NOT_FOUND;
    r
}
pub(crate) async fn home(State(relay): State<Relay>) -> Response {
    match relay.channels().next() {
        Some(c) => Redirect::to(&format!(
            "/c/{}/{}/activity",
            c.provider().name(),
            c.mode().name()
        ))
        .into_response(),
        None => not_found(),
    }
}
/// Ask the page to show a toast and fire the named client events (see app.js).
/// `variant` is "success" or "error".
pub(crate) fn notify(response: &mut Response, variant: &str, message: &str, events: &[&str]) {
    let mut value = serde_json::json!({"relayToast": {"message": message, "variant": variant}});
    for event in events {
        value[*event] = true.into();
    }
    if let Ok(v) = HeaderValue::from_str(&value.to_string()) {
        response.headers_mut().insert("hx-trigger", v);
    }
}

pub(crate) fn time(seconds: i64) -> (String, String) {
    use chrono::{Datelike, Timelike};
    let Some(dt) = chrono::DateTime::from_timestamp(seconds, 0) else {
        return ("-".into(), String::new());
    };
    let dt = dt.with_timezone(&chrono::FixedOffset::east_opt(7 * 3600).expect("valid offset"));
    let months = [
        "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
    ];
    (
        format!(
            "{} {} {} {:02}.{:02}",
            dt.day(),
            months[dt.month0() as usize],
            dt.year(),
            dt.hour(),
            dt.minute()
        ),
        dt.to_rfc3339(),
    )
}
pub(crate) fn amount(value: &str) -> String {
    let Some((whole, fraction)) = value.split_once('.').or(Some((value, ""))) else {
        return value.into();
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return value.into();
    }
    let grouped: String = whole
        .chars()
        .rev()
        .enumerate()
        .flat_map(|(i, c)| {
            if i > 0 && i % 3 == 0 {
                vec!['.', c]
            } else {
                vec![c]
            }
        })
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if fraction.is_empty() || fraction.bytes().all(|b| b == b'0') {
        format!("Rp {grouped}")
    } else {
        format!("Rp {grouped},{fraction}")
    }
}
