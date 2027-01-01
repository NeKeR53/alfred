//! La route locale du retour d’une connexion SSO.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{header, HeaderValue};
use axum::response::Response;

use crate::accounts::oauth_return;
use crate::kernel::state::AppState;

pub fn routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new().route("/oauth/callback", axum::routing::get(callback))
}

/// `GET /oauth/callback` : la page HTML que le métier rend, sans cache ni script.
async fn callback(State(state): State<Arc<AppState>>, Query(params): Query<HashMap<String, String>>) -> Response {
    let page = oauth_return::finish(&state, &params).await;
    let mut response = Response::new(page.html.into());
    *response.status_mut() = page.status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Le texte du fournisseur est échappé ; cette politique interdit en plus tout script sur la page.
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'"));
    response
}
