//! La route HTTP locale des automatisations : elle lit la requête, la passe au métier et écrit sa réponse.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, RawQuery, State};
use axum::http::{HeaderMap, Method};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;

use crate::automations::incoming::{self, BODY_LIMIT};
use crate::kernel::state::AppState;

/// Route HTTP locale des automatisations déclenchées par appel.
pub fn routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new()
        .route("/automations/{id}", get(receive).post(receive))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

async fn receive(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    method: Method,
    RawQuery(raw_query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let query: Vec<(String, String)> = raw_query
        .as_deref()
        .map(|raw| url::form_urlencoded::parse(raw.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let headers: Vec<(String, Vec<u8>)> = headers.iter().map(|(name, value)| (name.as_str().to_string(), value.as_bytes().to_vec())).collect();
    let call = incoming::Call { method: method.as_str().to_string(), query, headers, body: body.to_vec() };
    let (status, reply) = incoming::receive(state, &id, call).await;
    (status, Json(reply)).into_response()
}
