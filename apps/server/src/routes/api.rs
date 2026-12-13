//! Purpose: JSON admin API over every channel, guarded by the admin Bearer token.
//! Caller: lib.rs mounts it under /api; scripts and external tools consume it.
//! Dependencies: relay-core (Relay, Channel, Store).
//! Main functions: router, ApiError.
//! Side effects: Reads and writes channel databases.

use axum::{
    Json, Router,
    extract::{
        Path, Query, Request, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use relay_core::{
    Channel, DELIVERY_STATES, Destination, DestinationInput, Event, EventDetail, EventQuery, Mode,
    Provider, Relay, SaveError,
};
use serde_json::{Value, json};

type Scope = (Provider, Mode);

pub fn router(relay: Relay) -> Router<Relay> {
    Router::new()
        .route("/channels", get(channels))
        .route(
            "/{provider}/{mode}/destinations",
            get(destinations).post(create_destination),
        )
        .route(
            "/{provider}/{mode}/destinations/{id}",
            put(update_destination),
        )
        .route(
            "/{provider}/{mode}/events",
            get(events).delete(delete_events),
        )
        .route(
            "/{provider}/{mode}/events/{id}",
            get(event).delete(delete_event),
        )
        .route("/{provider}/{mode}/deliveries/{id}/retry", post(retry))
        .fallback(|| async { ApiError::missing() })
        .layer(middleware::from_fn_with_state(relay, require_admin))
}

async fn require_admin(State(relay): State<Relay>, request: Request, next: Next) -> Response {
    let mut credentials = request.headers().get_all(header::AUTHORIZATION).iter();
    let token = credentials
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if credentials.next().is_some() || !token.is_some_and(|token| relay.is_admin(token)) {
        return ApiError(StatusCode::UNAUTHORIZED, "Token admin tidak valid.").into_response();
    }
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn channel(relay: &Relay, (provider, mode): Scope) -> Result<&Channel, ApiError> {
    relay.channel(provider, mode).ok_or_else(ApiError::missing)
}

async fn channels(State(relay): State<Relay>) -> Json<Value> {
    let channels: Vec<_> = relay
        .channels()
        .map(|channel| {
            let endpoints: Vec<_> = channel
                .endpoints()
                .iter()
                .map(|endpoint| {
                    json!({"label": endpoint.label, "url": relay.webhook_url(&endpoint.path)})
                })
                .collect();
            json!({"provider": channel.provider(), "mode": channel.mode(), "endpoints": endpoints})
        })
        .collect();
    Json(json!(channels))
}

async fn destinations(
    State(relay): State<Relay>,
    scope: Result<Path<Scope>, PathRejection>,
) -> Result<Json<Vec<Destination>>, ApiError> {
    Ok(Json(
        channel(&relay, scope.map_err(|_| ApiError::missing())?.0)?
            .store()
            .destinations()
            .await?,
    ))
}

async fn create_destination(
    State(relay): State<Relay>,
    scope: Result<Path<Scope>, PathRejection>,
    input: Result<Json<DestinationInput>, JsonRejection>,
) -> Result<(StatusCode, Json<Destination>), ApiError> {
    let Json(input) = input.map_err(ApiError::invalid_destination)?;
    let destination = channel(&relay, scope.map_err(|_| ApiError::missing())?.0)?
        .save_destination(None, input)
        .await?;
    Ok((StatusCode::CREATED, Json(destination)))
}

async fn update_destination(
    State(relay): State<Relay>,
    scope: Result<Path<(Provider, Mode, String)>, PathRejection>,
    input: Result<Json<DestinationInput>, JsonRejection>,
) -> Result<Json<Destination>, ApiError> {
    let Path((provider, mode, id)) = scope.map_err(|_| ApiError::missing())?;
    let Json(input) = input.map_err(ApiError::invalid_destination)?;
    Ok(Json(
        channel(&relay, (provider, mode))?
            .save_destination(Some(id), input)
            .await?,
    ))
}

async fn events(
    State(relay): State<Relay>,
    scope: Result<Path<Scope>, PathRejection>,
    Query(query): Query<EventQuery>,
) -> Result<Json<Vec<Event>>, ApiError> {
    if query
        .status
        .as_deref()
        .is_some_and(|status| !DELIVERY_STATES.contains(&status))
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Status pengiriman tidak dikenal.",
        ));
    }
    Ok(Json(
        channel(&relay, scope.map_err(|_| ApiError::missing())?.0)?
            .store()
            .events(&query)
            .await?,
    ))
}

async fn event(
    State(relay): State<Relay>,
    scope: Result<Path<(Provider, Mode, String)>, PathRejection>,
) -> Result<Json<EventDetail>, ApiError> {
    let Path((provider, mode, id)) = scope.map_err(|_| ApiError::missing())?;
    channel(&relay, (provider, mode))?
        .store()
        .event(&id)
        .await?
        .map(Json)
        .ok_or_else(ApiError::missing)
}

async fn delete_event(
    State(relay): State<Relay>,
    scope: Result<Path<(Provider, Mode, String)>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path((provider, mode, id)) = scope.map_err(|_| ApiError::missing())?;
    if !channel(&relay, (provider, mode))?
        .store()
        .delete_event(&id)
        .await?
    {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Notifikasi tidak ditemukan atau masih memiliki pengiriman yang berjalan.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_events(
    State(relay): State<Relay>,
    scope: Result<Path<Scope>, PathRejection>,
) -> Result<Json<Value>, ApiError> {
    let deleted = channel(&relay, scope.map_err(|_| ApiError::missing())?.0)?
        .store()
        .delete_events()
        .await?;
    Ok(Json(json!({ "deleted": deleted })))
}

async fn retry(
    State(relay): State<Relay>,
    scope: Result<Path<(Provider, Mode, String)>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path((provider, mode, id)) = scope.map_err(|_| ApiError::missing())?;
    if !channel(&relay, (provider, mode))?
        .store()
        .retry(&id)
        .await?
    {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Pengiriman ini sudah berubah atau tidak tersedia untuk dikirim ulang.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// A status with a message safe to show to the caller.
pub struct ApiError(pub StatusCode, pub &'static str);

impl ApiError {
    fn invalid_destination(error: JsonRejection) -> Self {
        Self(error.status(), "Format pengaturan website tidak valid.")
    }

    pub fn missing() -> Self {
        Self(StatusCode::NOT_FOUND, "Data atau channel tidak ditemukan.")
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(_: anyhow::Error) -> Self {
        tracing::error!("Relay data operation failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Operasi penyimpanan gagal.",
        )
    }
}

impl From<SaveError> for ApiError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Invalid(message) => Self(StatusCode::BAD_REQUEST, message),
            SaveError::Missing => Self::missing(),
            SaveError::Storage(error) => error.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
