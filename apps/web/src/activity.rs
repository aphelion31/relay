//! Purpose: Activity history, delivery details and queue actions.
//! Caller: Dashboard router.
//! Dependencies: relay-core store, Askama and HTMX.
//! Main functions: routes, activity, detail, action.
//! Side effects: Retries deliveries and deletes idle history.
use crate::shell::{self, Shell};
use askama::Template;
use axum::{
    Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use relay_core::{DELIVERY_STATES, EventQuery, PAGE_SIZE, Relay};
use serde::Deserialize;

#[derive(Default, Deserialize)]
struct Filters {
    search: Option<String>,
    status: Option<String>,
    profile: Option<String>,
    offset: Option<u32>,
}
struct Row {
    id: String,
    profile: String,
    reference: String,
    external_id: String,
    payment_status: String,
    amount: String,
    customer: String,
    time: String,
    iso: String,
    deliveries: Vec<DeliveryView>,
}
struct DeliveryView {
    id: String,
    name: String,
    state: String,
    code: String,
    attempts: i64,
    status: String,
    outcome: String,
    next: String,
    retry: bool,
}
struct Data {
    root: String,
    rows: Vec<Row>,
    search: String,
    status: String,
    profile: String,
    profiles: Vec<String>,
    previous: u32,
    next: u32,
    has_previous: bool,
    has_next: bool,
}
#[derive(Template)]
#[template(path = "activity.html")]
struct Page {
    shell: Shell,
    data: Data,
}
#[derive(Template)]
#[template(path = "activity_table.html")]
struct Table {
    data: Data,
}
#[derive(Template)]
#[template(path = "event_detail.html")]
struct Detail {
    root: String,
    row: Row,
    body: String,
}
fn label(state: &str) -> &str {
    match state {
        "queued" => "Dalam antrean",
        "sending" => "Sedang dikirim",
        "succeeded" => "Terkirim",
        "failed" => "Gagal",
        "canceled" => "Dibatalkan",
        _ => state,
    }
}
fn outcome(value: &str) -> &str {
    match value {
        "destination_blocked" => "Domain tidak mengarah ke alamat publik.",
        "destination_disabled" => "Website dinonaktifkan.",
        "lease_expired" => "Percobaan terhenti sebelum selesai.",
        "invalid_credentials" => "Kredensial tidak dapat dibaca.",
        "network_error" => "Koneksi ke website gagal.",
        "timeout" => "Website tidak merespons tepat waktu.",
        "http_error" => "Website menolak pengiriman.",
        _ => value,
    }
}
fn row(event: relay_core::Event) -> Row {
    let (time, iso) = shell::time(event.received_at);
    Row {
        id: event.id,
        profile: event.profile,
        reference: event.reference,
        external_id: event.external_id,
        payment_status: event.payment_status.unwrap_or_else(|| "-".into()),
        amount: event
            .amount
            .as_deref()
            .map(shell::amount)
            .unwrap_or_else(|| "-".into()),
        customer: event.customer.unwrap_or_else(|| "-".into()),
        time,
        iso,
        deliveries: event
            .deliveries
            .into_iter()
            .map(|d| DeliveryView {
                id: d.id,
                name: d.destination_name,
                state: label(&d.state).into(),
                code: d.state,
                attempts: d.attempts,
                status: d
                    .last_status
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "-".into()),
                outcome: d.outcome.as_deref().map(outcome).unwrap_or("-").into(),
                next: d
                    .next_attempt_at
                    .map(|v| shell::time(v).0)
                    .unwrap_or_else(|| "-".into()),
                retry: d.can_retry,
            })
            .collect(),
    }
}
async fn data(relay: &Relay, p: &str, m: &str, f: Filters) -> Option<Data> {
    let c = shell::channel(relay, p, m)?;
    let status = f.status.unwrap_or_default();
    let status = if DELIVERY_STATES.contains(&status.as_str()) {
        status
    } else {
        String::new()
    };
    let search = f.search.unwrap_or_default();
    let profile = f.profile.unwrap_or_default();
    let offset = f.offset.unwrap_or(0);
    let query = EventQuery {
        offset,
        status: (!status.is_empty()).then(|| status.clone()),
        profile: (!profile.is_empty()).then(|| profile.clone()),
        search: (!search.is_empty()).then(|| search.clone()),
    };
    let mut events = c.store().events(&query).await.ok()?;
    let has_next = events.len() > PAGE_SIZE as usize;
    events.truncate(PAGE_SIZE as usize);
    Some(Data {
        root: format!("/c/{p}/{m}"),
        rows: events.into_iter().map(row).collect(),
        search,
        status,
        profile,
        profiles: c.store().profiles().await.ok()?,
        previous: offset.saturating_sub(PAGE_SIZE),
        next: offset.saturating_add(PAGE_SIZE),
        has_previous: offset > 0,
        has_next,
    })
}
async fn activity(
    State(relay): State<Relay>,
    Path((p, m)): Path<(String, String)>,
    Query(f): Query<Filters>,
    headers: HeaderMap,
) -> Response {
    let Some(c) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    let Some(data) = data(&relay, &p, &m, f).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if headers
        .get("hx-target")
        .is_some_and(|v| v == "activity-region")
    {
        crate::render(Table { data })
    } else {
        crate::render(Page {
            shell: shell::shell(&relay, c, "activity"),
            data,
        })
    }
}
async fn detail(
    State(relay): State<Relay>,
    Path((p, m, id)): Path<(String, String, String)>,
) -> Response {
    let Some(c) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    match c.store().event(&id).await {
        Ok(Some(event)) => {
            let body = event
                .body
                .map(|s| {
                    serde_json::from_str::<serde_json::Value>(&s)
                        .ok()
                        .and_then(|v| serde_json::to_string_pretty(&v).ok())
                        .unwrap_or(s)
                })
                .unwrap_or_else(|| "Payload telah dihapus sesuai masa retensi".into());
            crate::render(Detail {
                root: format!("/c/{p}/{m}"),
                row: row(event.event),
                body,
            })
        }
        Ok(None) => shell::not_found(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn refresh(relay: &Relay, p: &str, m: &str, message: &str) -> Response {
    let Some(data) = data(relay, p, m, Filters::default()).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut response = crate::render(Table { data });
    shell::toast(&mut response, message);
    response
}
async fn retry(
    State(relay): State<Relay>,
    Path((p, m, id)): Path<(String, String, String)>,
) -> Response {
    let Some(c) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    match c.store().retry(&id).await {
        Ok(ok) => {
            refresh(
                &relay,
                &p,
                &m,
                if ok {
                    "Pengiriman dijadwalkan ulang"
                } else {
                    "Pengiriman tidak tersedia untuk dikirim ulang"
                },
            )
            .await
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn remove(
    State(relay): State<Relay>,
    Path((p, m, id)): Path<(String, String, String)>,
) -> Response {
    let Some(c) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    match c.store().delete_event(&id).await {
        Ok(ok) => {
            refresh(
                &relay,
                &p,
                &m,
                if ok {
                    "Riwayat dihapus"
                } else {
                    "Riwayat aktif tidak dapat dihapus"
                },
            )
            .await
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn remove_all(State(relay): State<Relay>, Path((p, m)): Path<(String, String)>) -> Response {
    let Some(c) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    match c.store().delete_events().await {
        Ok(n) => refresh(&relay, &p, &m, &format!("{n} riwayat dihapus")).await,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
pub(crate) fn routes() -> Router<Relay> {
    Router::new()
        .route("/c/{provider}/{mode}/activity", get(activity))
        .route(
            "/c/{provider}/{mode}/events/{id}",
            get(detail).delete(remove),
        )
        .route("/c/{provider}/{mode}/events", delete(remove_all))
        .route("/c/{provider}/{mode}/deliveries/{id}/retry", post(retry))
}
