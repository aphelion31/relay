//! Purpose: Integration page: webhook URLs to paste into the provider, forwarded headers, retry schedule.
//! Caller: Dashboard router (routes()), mounted behind the session middleware.
//! Dependencies: Askama, axum, relay-core (Channel::endpoints, Relay::webhook_url), shell.rs.
//! Main functions: routes, page, Endpoint view model.
//! Side effects: None.

use askama::Template;
use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::get,
};
use relay_core::{Channel, Provider, Relay};

use crate::shell::{self, Shell};

/// One webhook URL shown as a labelled read-only input.
pub(crate) struct Endpoint {
    pub id: String,
    pub label: String,
    pub url: String,
}

/// One forwarded header with its Indonesian explanation.
pub(crate) struct HeaderRow {
    pub name: &'static str,
    pub meaning: &'static str,
}

#[derive(Template)]
#[template(path = "integration.html")]
struct Page {
    shell: Shell,
    provider: &'static str,
    endpoints: Vec<Endpoint>,
    relay_headers: &'static [HeaderRow],
    provider_headers: &'static [HeaderRow],
}

const RELAY_HEADERS: [HeaderRow; 5] = [
    HeaderRow {
        name: "X-Relay-Provider",
        meaning: "Nama penyedia pembayaran: doku atau midtrans.",
    },
    HeaderRow {
        name: "X-Relay-Environment",
        meaning: "Mode channel: sandbox atau production.",
    },
    HeaderRow {
        name: "X-Relay-Event-Id",
        meaning: "ID notifikasi yang dicatat relay.",
    },
    HeaderRow {
        name: "X-Relay-Delivery-Id",
        meaning: "ID pengiriman untuk satu notifikasi dan satu website. Sama pada setiap retry.",
    },
    HeaderRow {
        name: "X-Relay-Timestamp",
        meaning: "Waktu percobaan pengiriman ini dalam format RFC 3339.",
    },
];

const DOKU_HEADERS: [HeaderRow; 7] = [
    HeaderRow {
        name: "X-TIMESTAMP",
        meaning: "Waktu pembuatan signature SNAP.",
    },
    HeaderRow {
        name: "X-PARTNER-ID",
        meaning: "Partner ID merchant DOKU.",
    },
    HeaderRow {
        name: "X-CLIENT-KEY",
        meaning: "Client key merchant, sama dengan partner ID.",
    },
    HeaderRow {
        name: "X-EXTERNAL-ID",
        meaning: "ID eksternal dari notifikasi DOKU.",
    },
    HeaderRow {
        name: "X-SIGNATURE",
        meaning: "Signature SNAP untuk path tujuan, dihitung ulang dengan secret mode ini.",
    },
    HeaderRow {
        name: "X-DOKU-External-Id",
        meaning: "ID eksternal DOKU, sama dengan X-EXTERNAL-ID.",
    },
    HeaderRow {
        name: "X-DOKU-Profile",
        meaning: "Jenis notifikasi: virtual-account, debit, atau qris.",
    },
];

const MIDTRANS_HEADERS: [HeaderRow; 2] = [
    HeaderRow {
        name: "X-Forwarded-By",
        meaning: "Penanda asal notifikasi: midtrans-forwarder.",
    },
    HeaderRow {
        name: "X-Midtrans-Order-Id",
        meaning: "Order ID dari notifikasi Midtrans.",
    },
];

fn provider_headers(provider: Provider) -> &'static [HeaderRow] {
    match provider {
        Provider::Doku => &DOKU_HEADERS,
        Provider::Midtrans => &MIDTRANS_HEADERS,
    }
}

fn endpoints(relay: &Relay, channel: &Channel) -> Vec<Endpoint> {
    channel
        .endpoints()
        .iter()
        .enumerate()
        .map(|(index, endpoint)| Endpoint {
            id: format!("endpoint-{}", index + 1),
            label: endpoint.label.clone(),
            url: relay.webhook_url(&endpoint.path),
        })
        .collect()
}

async fn page(State(relay): State<Relay>, Path((p, m)): Path<(String, String)>) -> Response {
    let Some(channel) = shell::channel(&relay, &p, &m) else {
        return shell::not_found(&relay);
    };
    crate::render(Page {
        shell: shell::shell(&relay, channel, "integration"),
        provider: channel.provider().label(),
        endpoints: endpoints(&relay, channel),
        relay_headers: &RELAY_HEADERS,
        provider_headers: provider_headers(channel.provider()),
    })
}

pub(crate) fn routes() -> Router<Relay> {
    Router::new().route("/c/{provider}/{mode}/integration", get(page))
}
