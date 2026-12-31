//! Les portes HTTP locales : réception des webhooks et pont des scripts. Elles lisent la requête et écrivent la réponse.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::functions::{script_sdk, webhooks};
use crate::kernel::state::AppState;

fn reply((status, body): (StatusCode, Value)) -> Response {
    (status, Json(body)).into_response()
}

/// Routes HTTP locales des webhooks.
pub fn webhook_routes() -> Router<Arc<AppState>> {
    Router::new()
        // GET est accepté pour les services qui vérifient l’adresse avant d’y envoyer leurs événements.
        .route("/hooks/{module}/{id}", get(hook).post(hook))
        .layer(DefaultBodyLimit::max(webhooks::BODY_LIMIT))
}

async fn hook(
    State(state): State<Arc<AppState>>,
    Path((module, id)): Path<(String, String)>,
    method: Method,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    reply(webhooks::receive(&state, module, id, &method, &headers, query.as_deref(), &body).await)
}

/// Routes du pont des scripts.
pub fn sdk_routes() -> Router<Arc<AppState>> {
    Router::new().route("/sdk/{method}", post(sdk))
}

async fn sdk(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(method): Path<String>, body: Option<Json<Value>>) -> Response {
    reply(script_sdk::answer(&state, &headers, &method, body.map(|Json(value)| value)).await)
}
