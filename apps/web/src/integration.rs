//! Purpose: Integration page: webhook URLs to paste into the provider, forwarded headers, retry schedule.
//! Caller: Dashboard router (routes()), mounted behind the session middleware.
//! Dependencies: Askama, axum, relay-core (Channel::endpoints, Relay::webhook_url), shell.rs.
//! Main functions: routes, page, Endpoint view model.
//! Side effects: None.

use askama::Template;
use axum::{
    Json, Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::get,
};
use relay_core::{Channel, Provider, Relay};
use serde_json::{Value, json};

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
    let mut response = crate::render(Page {
        shell: shell::shell(&relay, channel, "integration"),
        provider: channel.provider().label(),
        endpoints: endpoints(&relay, channel),
    });
    response.headers_mut().insert("content-security-policy", axum::http::HeaderValue::from_static("default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self' https://cdn.jsdelivr.net; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
    response
}

async fn openapi(State(relay): State<Relay>, Path((p, m)): Path<(String, String)>) -> Response {
    let Some(channel) = shell::channel(&relay, &p, &m) else {
        return shell::not_found(&relay);
    };
    let parameters: Vec<Value> = RELAY_HEADERS.iter().chain(provider_headers(channel.provider())).map(|row| json!({
        "name": row.name, "in": "header", "required": false,
        "description": row.meaning, "schema": {"type": "string"}
    })).chain([json!({"name":"Authorization", "in":"header", "required":false, "description":"Bearer token tujuan jika dikonfigurasi. Header khusus tujuan juga diteruskan sesuai konfigurasi.", "schema":{"type":"string"}})]).collect();
    let body = match channel.provider() {
        Provider::Midtrans => json!({"type":"object", "additionalProperties":true, "properties": {
            "order_id":{"type":"string"}, "status_code":{"type":"string"},
            "gross_amount":{"type":"string"}, "signature_key":{"type":"string"},
            "transaction_status":{"type":"string"}, "transaction_id":{"type":"string"},
            "payment_type":{"type":"string"}, "fraud_status":{"type":"string"}
        }}),
        Provider::Doku => {
            json!({"type":"object", "additionalProperties":true, "description":"Body JSON SNAP asli dari DOKU. Struktur bergantung pada jenis notifikasi."})
        }
    };
    let mut paths = serde_json::Map::new();
    for endpoint in channel.endpoints() {
        paths.insert(endpoint.path.clone(), json!({"post": {"summary": endpoint.label, "servers":[{"url":relay.webhook_url("")}], "responses":{"200":{"description":"Notifikasi diterima"}}}}));
    }
    let scope = format!("/api/{p}/{m}");
    let operation = |summary: &str, id: bool| {
        let mut op = json!({"servers":[{"url":relay.settings().public_url}],"summary":summary,"security":[{"bearerAuth":[]}],"responses":{"200":{"description":"Berhasil"},"401":{"description":"Token tidak valid"}}});
        if id {
            op["parameters"] =
                json!([{"name":"id","in":"path","required":true,"schema":{"type":"string"}}]);
        }
        op
    };
    paths.insert(
        "/api/channels".into(),
        json!({"get":operation("Daftar channel",false)}),
    );
    paths.insert(format!("{scope}/destinations"),json!({"get":operation("Daftar website tujuan",false),"post":operation("Tambah website tujuan",false)}));
    paths.insert(
        format!("{scope}/destinations/{{id}}"),
        json!({"put":operation("Ubah website tujuan",true)}),
    );
    paths.insert(format!("{scope}/events"),json!({"get":operation("Daftar notifikasi",false),"delete":operation("Hapus notifikasi",false)}));
    paths.insert(format!("{scope}/events/{{id}}"),json!({"get":operation("Detail notifikasi",true),"delete":operation("Hapus notifikasi",true)}));
    paths.insert(
        format!("{scope}/deliveries/{{id}}/retry"),
        json!({"post":operation("Kirim ulang",true)}),
    );
    Json(json!({"openapi":"3.1.0", "info":{"title":format!("Relay {} {}", channel.provider().label(), m),"version":"0.1.0", "description":"1. Salin URL webhook ke dashboard penyedia.\n2. Tambahkan endpoint website tujuan.\n3. Notifikasi terverifikasi diteruskan ke website aktif dan hasilnya tersedia di Aktivitas."},
      "servers":[{"url":relay.webhook_url("")}],
      "paths":paths,
      "components":{"securitySchemes":{"bearerAuth":{"type":"http","scheme":"bearer"}}},
      "webhooks":{"delivery":{"post":{"summary":"Notifikasi ke website tujuan", "description":"POST body JSON asli. Gunakan X-Relay-Delivery-Id sebagai kunci deduplikasi, nilainya sama pada setiap percobaan. Kesalahan jaringan, HTTP 408, 425, 429, atau 5xx dicoba lagi setelah 30 detik, 2 menit, dan 10 menit, total empat percobaan. HTTP 4xx lainnya final.", "parameters":parameters, "requestBody":{"required":true,"content":{"application/json":{"schema":body}}},"responses":{"2XX":{"description":"Berhasil dikirim"},"4XX":{"description":"Final, kecuali 408, 425, 429 yang dicoba ulang"},"5XX":{"description":"Dicoba ulang"}}}}}
    })).into_response()
}

pub(crate) fn routes() -> Router<Relay> {
    Router::new()
        .route("/c/{provider}/{mode}/integration", get(page))
        .route(
            "/c/{provider}/{mode}/integration/openapi.json",
            get(openapi),
        )
}
