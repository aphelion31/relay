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

/// One forwarded header with its explanation for the OpenAPI spec.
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
        meaning: "Payment provider: doku or midtrans.",
    },
    HeaderRow {
        name: "X-Relay-Environment",
        meaning: "Channel mode: sandbox or production.",
    },
    HeaderRow {
        name: "X-Relay-Event-Id",
        meaning: "ID of the notification as Relay recorded it.",
    },
    HeaderRow {
        name: "X-Relay-Delivery-Id",
        meaning: "ID of this delivery: one notification to one website. Identical on every retry.",
    },
    HeaderRow {
        name: "X-Relay-Timestamp",
        meaning: "Time of this delivery attempt, RFC 3339.",
    },
];

const DOKU_HEADERS: [HeaderRow; 7] = [
    HeaderRow {
        name: "X-TIMESTAMP",
        meaning: "Time the SNAP signature was made.",
    },
    HeaderRow {
        name: "X-PARTNER-ID",
        meaning: "DOKU merchant partner ID.",
    },
    HeaderRow {
        name: "X-CLIENT-KEY",
        meaning: "Merchant client key, same as the partner ID.",
    },
    HeaderRow {
        name: "X-EXTERNAL-ID",
        meaning: "External ID of the DOKU notification.",
    },
    HeaderRow {
        name: "X-SIGNATURE",
        meaning: "SNAP signature for the destination path, recomputed with this mode's secret.",
    },
    HeaderRow {
        name: "X-DOKU-External-Id",
        meaning: "DOKU external ID, same as X-EXTERNAL-ID.",
    },
    HeaderRow {
        name: "X-DOKU-Profile",
        meaning: "Notification type: virtual-account, debit or qris.",
    },
];

const MIDTRANS_HEADERS: [HeaderRow; 2] = [
    HeaderRow {
        name: "X-Forwarded-By",
        meaning: "Marks where the notification came from: midtrans-forwarder.",
    },
    HeaderRow {
        name: "X-Midtrans-Order-Id",
        meaning: "Order ID of the Midtrans notification.",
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
    })).chain([json!({"name":"Authorization", "in":"header", "required":false, "description":"The destination's bearer token, when one is set. Custom headers set on the destination are sent too.", "schema":{"type":"string"}})]).collect();
    let body = match channel.provider() {
        Provider::Midtrans => {
            json!({"type":"object", "additionalProperties":true, "description":"The original Midtrans HTTP notification body, unchanged.", "properties": {
                "order_id":{"type":"string","description":"Your order ID."}, "status_code":{"type":"string","description":"200, 201, 202 or an error code."},
                "gross_amount":{"type":"string","description":"Amount with two decimals, e.g. 150000.00."}, "signature_key":{"type":"string","description":"SHA-512 of order_id + status_code + gross_amount + your Midtrans Signature Secret Key. Verify it."},
                "transaction_status":{"type":"string","description":"settlement, capture, pending, deny, cancel, expire, refund, partial_refund or failure."}, "transaction_id":{"type":"string","description":"Midtrans transaction ID."},
                "payment_type":{"type":"string","description":"qris, gopay, bank_transfer, echannel, cstore and so on."}, "fraud_status":{"type":"string","description":"accept, deny or challenge."}
            }})
        }
        Provider::Doku => {
            json!({"type":"object", "additionalProperties":true, "description":"The original DOKU SNAP JSON body. Its shape depends on the notification type."})
        }
    };
    let mut paths = serde_json::Map::new();
    for endpoint in channel.endpoints() {
        paths.insert(endpoint.path.clone(), json!({"post": {"summary": endpoint.label, "servers":[{"url":relay.webhook_url("")}], "responses":{"200":{"description":"Notification accepted"}}}}));
    }
    let scope = format!("/api/{p}/{m}");
    let operation = |summary: &str, id: bool| {
        let mut op = json!({"servers":[{"url":relay.settings().public_url}],"summary":summary,"security":[{"bearerAuth":[]}],"responses":{"200":{"description":"OK"},"401":{"description":"Invalid token"}}});
        if id {
            op["parameters"] =
                json!([{"name":"id","in":"path","required":true,"schema":{"type":"string"}}]);
        }
        op
    };
    paths.insert(
        "/api/channels".into(),
        json!({"get":operation("List channels",false)}),
    );
    paths.insert(format!("{scope}/destinations"),json!({"get":operation("List destinations",false),"post":operation("Add a destination",false)}));
    paths.insert(
        format!("{scope}/destinations/{{id}}"),
        json!({"put":operation("Update a destination",true)}),
    );
    paths.insert(format!("{scope}/events"),json!({"get":operation("List notifications",false),"delete":operation("Delete notifications",false)}));
    paths.insert(format!("{scope}/events/{{id}}"),json!({"get":operation("Get a notification",true),"delete":operation("Delete a notification",true)}));
    paths.insert(
        format!("{scope}/deliveries/{{id}}/retry"),
        json!({"post":operation("Retry a delivery",true)}),
    );
    Json(json!({"openapi":"3.1.0", "info":{"title":format!("Relay {} {}", channel.provider().label(), m),"version":"0.1.0", "description":"1. Paste the webhook URL into the provider dashboard as its payment notification URL.\n2. Add the destination websites.\n3. Relay verifies each notification, forwards it to every active destination and shows the result under Activity."},
      "servers":[{"url":relay.webhook_url("")}],
      "paths":paths,
      "components":{"securitySchemes":{"bearerAuth":{"type":"http","scheme":"bearer"}}},
      "webhooks":{"delivery":{"post":{"summary":"Notification to a destination", "description":"POST of the original JSON body. Use X-Relay-Delivery-Id as the deduplication key, it is the same on every attempt. Network errors and HTTP 408, 425, 429 or 5xx are retried after 30 seconds, 2 minutes and 10 minutes, four attempts in total. Any other 4xx is final.", "parameters":parameters, "requestBody":{"required":true,"content":{"application/json":{"schema":body}}},"responses":{"2XX":{"description":"Delivered"},"4XX":{"description":"Final, except 408, 425 and 429, which are retried"},"5XX":{"description":"Retried"}}}}}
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
