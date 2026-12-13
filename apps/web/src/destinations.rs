//! Purpose: Manage channel destination websites from the dashboard.
//! Caller: Dashboard router and HTMX requests.
//! Dependencies: relay-core, Axum, Askama.
//! Main functions: routes, page, form, save.
//! Side effects: Reads and updates channel destination databases.

use crate::shell::{self, Shell};
use askama::Template;
use axum::{
    Router,
    extract::{Form as AxumForm, Path, State, rejection::FormRejection},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use relay_core::{Channel, Destination, DestinationInput, HeaderInput, Relay, SaveError};

#[derive(Template)]
#[template(path = "destination_page.html")]
struct Page {
    shell: Shell,
    destinations: Vec<Destination>,
}
#[derive(Template)]
#[template(path = "destination_table.html")]
struct Table {
    root: String,
    destinations: Vec<Destination>,
}
#[derive(Default)]
struct Row {
    name: String,
}
#[derive(Template)]
#[template(path = "destination_form.html")]
struct Form {
    root: String,
    id: String,
    name: String,
    url: String,
    active: bool,
    editing: bool,
    rows: Vec<Row>,
    error: String,
}
#[derive(Template)]
#[template(path = "destination_row.html")]
struct EmptyRow {
    root: String,
    row: Row,
}

async fn table(channel: &Channel, root: String) -> Response {
    match channel.store().destinations().await {
        Ok(destinations) => crate::render(Table { root, destinations }),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn page(
    State(relay): State<Relay>,
    Path((p, m)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let Some(channel) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    let shell = shell::shell(&relay, channel, "destinations");
    if headers.contains_key("hx-request") {
        return table(channel, shell.root).await;
    }
    match channel.store().destinations().await {
        Ok(destinations) => crate::render(Page {
            shell,
            destinations,
        }),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn form(
    State(relay): State<Relay>,
    Path((p, m, id)): Path<(String, String, String)>,
) -> Response {
    let Some(channel) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    let root = shell::shell(&relay, channel, "destinations").root;
    let destinations = match channel.store().destinations().await {
        Ok(d) => d,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let Some(d) = destinations.into_iter().find(|d| d.id == id) else {
        return shell::not_found();
    };
    crate::render(Form {
        root,
        id,
        name: d.name,
        url: d.url,
        active: d.active,
        editing: true,
        rows: d
            .header_names
            .into_iter()
            .map(|name| Row { name })
            .collect(),
        error: String::new(),
    })
}
async fn new_form(State(relay): State<Relay>, Path((p, m)): Path<(String, String)>) -> Response {
    let Some(channel) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    crate::render(Form {
        root: shell::shell(&relay, channel, "destinations").root,
        id: String::new(),
        name: String::new(),
        url: String::new(),
        active: true,
        editing: false,
        rows: vec![],
        error: String::new(),
    })
}
async fn row(State(relay): State<Relay>, Path((p, m)): Path<(String, String)>) -> Response {
    let Some(channel) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    crate::render(EmptyRow {
        root: shell::shell(&relay, channel, "destinations").root,
        row: Row::default(),
    })
}
async fn remove_row(State(relay): State<Relay>, Path((p, m)): Path<(String, String)>) -> Response {
    if shell::channel(&relay, &p, &m).is_none() {
        return shell::not_found();
    }
    StatusCode::OK.into_response()
}
async fn save(
    relay: Relay,
    p: String,
    m: String,
    id: Option<String>,
    pairs: Vec<(String, String)>,
) -> Response {
    let Some(channel) = shell::channel(&relay, &p, &m) else {
        return shell::not_found();
    };
    let root = shell::shell(&relay, channel, "destinations").root;
    let mut name = String::new();
    let mut url = String::new();
    let mut active = false;
    let mut bearer = String::new();
    let mut clear = false;
    let mut names = Vec::new();
    let mut values = Vec::new();
    for (k, v) in pairs {
        match k.as_str() {
            "name" => name = v,
            "url" => url = v,
            "active" => active = true,
            "bearer_token" => bearer = v,
            "clear_bearer" => clear = true,
            "header_name" => names.push(v),
            "header_value" => values.push(v),
            _ => {}
        }
    }
    if names.len() != values.len() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let rows: Vec<Row> = names
        .iter()
        .map(|name| Row { name: name.clone() })
        .collect();
    let headers = names
        .into_iter()
        .zip(values)
        .map(|(name, value)| HeaderInput {
            name,
            value: (!value.is_empty()).then_some(value),
        })
        .collect();
    let input = DestinationInput {
        name: name.clone(),
        url: url.clone(),
        active,
        bearer_token: if clear {
            Some(String::new())
        } else {
            (!bearer.is_empty()).then_some(bearer)
        },
        headers: Some(headers),
    };
    match channel.save_destination(id.clone(), input).await {
        Ok(_) => {
            let mut response = table(channel, root).await;
            if response.status().is_success() {
                response.headers_mut().insert("hx-trigger",HeaderValue::from_static(r#"{"closeDialog":true,"relayToast":{"message":"Website tersimpan","variant":"success"}}"#));
            }
            response
        }
        Err(SaveError::Invalid(error)) => {
            let mut r = crate::render(Form {
                root,
                id: id.clone().unwrap_or_default(),
                name,
                url,
                active,
                editing: id.is_some(),
                rows,
                error: error.into(),
            });
            *r.status_mut() = StatusCode::UNPROCESSABLE_ENTITY;
            r.headers_mut()
                .insert("hx-retarget", HeaderValue::from_static("#dialog-root"));
            r.headers_mut()
                .insert("hx-reswap", HeaderValue::from_static("innerHTML"));
            r
        }
        Err(SaveError::Missing) => shell::not_found(),
        Err(SaveError::Storage(_)) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn create(
    State(relay): State<Relay>,
    Path((p, m)): Path<(String, String)>,
    form: Result<AxumForm<Vec<(String, String)>>, FormRejection>,
) -> Response {
    let Ok(AxumForm(pairs)) = form else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    save(relay, p, m, None, pairs).await
}
async fn update(
    State(relay): State<Relay>,
    Path((p, m, id)): Path<(String, String, String)>,
    form: Result<AxumForm<Vec<(String, String)>>, FormRejection>,
) -> Response {
    let Ok(AxumForm(pairs)) = form else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    save(relay, p, m, Some(id), pairs).await
}
pub(crate) fn routes() -> Router<Relay> {
    Router::new()
        .route("/c/{provider}/{mode}/destinations", get(page).post(create))
        .route("/c/{provider}/{mode}/destinations/new", get(new_form))
        .route("/c/{provider}/{mode}/destinations/header", get(row))
        .route(
            "/c/{provider}/{mode}/destinations/header/remove",
            get(remove_row),
        )
        .route("/c/{provider}/{mode}/destinations/{id}/edit", get(form))
        .route(
            "/c/{provider}/{mode}/destinations/{id}",
            post(update).put(update),
        )
}
