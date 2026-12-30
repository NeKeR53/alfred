//! L’appel HTTP local qui déclenche une automatisation.

use super::*;

/// Route HTTP locale des automatisations déclenchées par appel.
pub fn routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new()
        .route("/automations/{id}", get(receive).post(receive))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

pub(super) fn reply(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

pub(super) fn url_of(state: &AppState, id: &str) -> Option<String> {
    state.server().ok().map(|server| format!("http://127.0.0.1:{}/automations/{id}", server.port))
}

pub(super) async fn receive(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    method: Method,
    RawQuery(raw_query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let unknown = || reply(StatusCode::NOT_FOUND, json!({ "error": "Automatisation inconnue." }));
    // Espace fermé, automatisation absente ou lancée autrement : 404, sans distinguer les cas.
    let Some(space) = state.try_space() else { return unknown() };
    if !valid_id(&id) {
        return unknown();
    }
    let key = space.key();
    let Some(automation) = crate::kernel::blocking::run(|| lock_db(&state).ok().and_then(|db| load(&db, &key, &id).ok().flatten())) else {
        return unknown();
    };
    if automation.trigger != Trigger::Webhook {
        return unknown();
    }
    let query: Vec<(String, String)> = raw_query
        .as_deref()
        .map(|raw| url::form_urlencoded::parse(raw.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let functions = state.port::<dyn crate::functions::api::Functions>();
    let received: Vec<(String, Vec<u8>)> = headers.iter().map(|(name, value)| (name.as_str().to_string(), value.as_bytes().to_vec())).collect();
    let proven = automation
        .secret
        .as_deref()
        .is_some_and(|secret| functions.proven(secret, &received, &query, &body));
    if !proven {
        let _ = refuse(&state, &id, &Origin::Http, crate::kernel::i18n::fr("preuve du secret absente ou invalide"));
        return reply(StatusCode::UNAUTHORIZED, json!({ "error": "Non autorisé." }));
    }
    if let Some(reason) = launch::stop_reason(&automation) {
        let _ = refuse(&state, &id, &Origin::Http, reason.trim_end_matches('.'));
        return reply(StatusCode::FORBIDDEN, json!({ "error": reason }));
    }
    if !automation.is_active() {
        let _ = refuse(&state, &id, &Origin::Http, crate::kernel::i18n::fr("elle est en pause"));
        return reply(StatusCode::FORBIDDEN, json!({ "error": "Automatisation inactive." }));
    }
    if is_running(&key, &id) {
        let _ = refuse(&state, &id, &Origin::Http, crate::kernel::i18n::fr("le passage précédent n’est pas fini"));
        return reply(StatusCode::CONFLICT, json!({ "error": "Passage précédent en cours." }));
    }
    let event = functions.incoming_input(method.as_str(), &received, &query, &body);
    // L’action tourne dans sa propre tâche : si l’appelant n’attend plus, elle continue et se journalise seule.
    let task = crate::kernel::blocking::spawn({
        let state = state.clone();
        async move { run(&state, &key, &automation, Origin::Http, Some(event)).await }
    });
    match tokio::time::timeout(SYNC_WAIT, task).await {
        Ok(Ok(Ok(output))) => reply(StatusCode::OK, output),
        Ok(Ok(Err(_))) | Ok(Err(_)) => {
            reply(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "L’action de l’automatisation a échoué." }))
        }
        Err(_) => reply(StatusCode::ACCEPTED, json!({ "accepted": true })),
    }
}
