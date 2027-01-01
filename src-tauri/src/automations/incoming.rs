//! L’appel HTTP local qui déclenche une automatisation : ce qu’il faut pour le prouver, et ce qu’on lui répond.

use crate::kernel::space::valid_id;
use super::execution::run;
use super::execution::refuse;
use super::adapters::store::lock_db;
use super::adapters::store::load;
use super::slot::is_running;
use serde_json::Value;
use super::definition::Trigger;
use super::origin::Origin;
use std::sync::Arc;
use serde_json::json;
use super::definition::stop_reason;
use crate::kernel::state::AppState;
use std::time::Duration;
use axum::http::StatusCode;

/// Taille maximale du corps d’un appel HTTP.
pub(super) const BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Au-delà, l’appelant HTTP reçoit 202 et la fonction continue (comme les webhooks des modules).
pub(super) const SYNC_WAIT: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(25) };

/// Un appel reçu, en données simples.
pub(super) struct Call {
    pub(super) method: String,
    pub(super) query: Vec<(String, String)>,
    pub(super) headers: Vec<(String, Vec<u8>)>,
    pub(super) body: Vec<u8>,
}

pub(super) fn url_of(state: &AppState, id: &str) -> Option<String> {
    state.server().ok().map(|server| format!("http://127.0.0.1:{}/automations/{id}", server.port))
}

/// Rend le statut et le corps de la réponse.
pub(super) async fn receive(state: Arc<AppState>, id: &str, call: Call) -> (StatusCode, Value) {
    let unknown = || (StatusCode::NOT_FOUND, json!({ "error": "Automatisation inconnue." }));
    // Espace fermé, automatisation absente ou lancée autrement : 404, sans distinguer les cas.
    let Some(space) = state.try_space() else { return unknown() };
    if !valid_id(id) {
        return unknown();
    }
    let key = space.key();
    let Some(automation) = crate::kernel::blocking::run(|| lock_db(&state).ok().and_then(|db| load(&db, &key, id).ok().flatten())) else {
        return unknown();
    };
    if automation.trigger != Trigger::Webhook {
        return unknown();
    }
    let functions = state.port::<dyn crate::functions::api::Functions>();
    let proven = automation
        .secret
        .as_deref()
        .is_some_and(|secret| functions.proven(secret, &call.headers, &call.query, &call.body));
    if !proven {
        let _ = refuse(&state, id, &Origin::Http, crate::kernel::i18n::fr("preuve du secret absente ou invalide"));
        return (StatusCode::UNAUTHORIZED, json!({ "error": "Non autorisé." }));
    }
    if let Some(reason) = stop_reason(&automation) {
        let _ = refuse(&state, id, &Origin::Http, reason.trim_end_matches('.'));
        return (StatusCode::FORBIDDEN, json!({ "error": reason }));
    }
    if !automation.is_active() {
        let _ = refuse(&state, id, &Origin::Http, crate::kernel::i18n::fr("elle est en pause"));
        return (StatusCode::FORBIDDEN, json!({ "error": "Automatisation inactive." }));
    }
    if is_running(&key, id) {
        let _ = refuse(&state, id, &Origin::Http, crate::kernel::i18n::fr("le passage précédent n’est pas fini"));
        return (StatusCode::CONFLICT, json!({ "error": "Passage précédent en cours." }));
    }
    let event = functions.incoming_input(&call.method, &call.headers, &call.query, &call.body);
    // L’action tourne dans sa propre tâche : si l’appelant n’attend plus, elle continue et se journalise seule.
    let task = crate::kernel::blocking::spawn({
        let state = state.clone();
        async move { run(&state, &key, &automation, Origin::Http, Some(event)).await }
    });
    match tokio::time::timeout(SYNC_WAIT, task).await {
        Ok(Ok(Ok(output))) => (StatusCode::OK, output),
        Ok(Ok(Err(_))) | Ok(Err(_)) => {
            (StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "L’action de l’automatisation a échoué." }))
        }
        Err(_) => (StatusCode::ACCEPTED, json!({ "accepted": true })),
    }
}
