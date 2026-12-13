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
    pub base: String,
    pub choices: Vec<Choice>,
    pub channel_label: String,
    pub root: String,
    pub section: String,
    pub production: bool,
    pub version: &'static str,
}
pub(crate) fn channel<'a>(relay: &'a Relay, provider: &str, mode: &str) -> Option<&'a Channel> {
    relay.channel(Provider::parse(provider)?, Mode::parse(mode)?)
}
/// Path prefix the dashboard is served under ("" at the root, "/tools/relay"
/// behind Orbit). Generated URLs and the cookie path carry it.
pub(crate) fn base(relay: &Relay) -> &str {
    relay.settings().base_path()
}
/// Dashboard root of one channel, for example "/tools/relay/c/doku/sandbox".
pub(crate) fn root(relay: &Relay, provider: &str, mode: &str) -> String {
    format!("{}/c/{provider}/{mode}", base(relay))
}
pub(crate) fn shell(relay: &Relay, channel: &Channel, section: &str) -> Shell {
    let root = root(relay, channel.provider().name(), channel.mode().name());
    let choices = relay
        .channels()
        .map(|c| Choice {
            label: format!("{} {}", c.provider().label(), c.mode().label()),
            url: format!(
                "{}/{section}",
                self::root(relay, c.provider().name(), c.mode().name())
            ),
            selected: c.provider() == channel.provider() && c.mode() == channel.mode(),
        })
        .collect();
    Shell {
        base: base(relay).to_owned(),
        choices,
        channel_label: format!("{} {}", channel.provider().label(), channel.mode().label()),
        root,
        section: section.into(),
        production: channel.mode() == Mode::Production,
        version: crate::version(),
    }
}
#[derive(Template)]
#[template(path = "not_found.html")]
struct NotFound {
    base: String,
    version: &'static str,
}
pub(crate) fn not_found(relay: &Relay) -> Response {
    let mut r = crate::render(NotFound {
        base: base(relay).to_owned(),
        version: crate::version(),
    });
    *r.status_mut() = StatusCode::NOT_FOUND;
    r
}
/// Opens a Production channel when one is configured, otherwise the first channel.
pub(crate) async fn home(State(relay): State<Relay>) -> Response {
    let production = relay.channels().find(|c| c.mode() == Mode::Production);
    match production.or_else(|| relay.channels().next()) {
        Some(c) => Redirect::to(&format!(
            "{}/activity",
            root(&relay, c.provider().name(), c.mode().name())
        ))
        .into_response(),
        None => not_found(&relay),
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
