//! Les jetons du pont des scripts : qui appelle, pour combien de temps, et ce qui s’en efface des textes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use axum::http::{header, HeaderMap};

use crate::accounts::api::Subject;
use crate::kernel::state::AppState;

/// Demandeur d’un jeton, et le passage d’écoute qui a lancé son script (A-35).
type Holder = (Subject, Option<Arc<crate::kernel::listening_pass::ListeningPass>>);

fn tokens() -> &'static Mutex<HashMap<String, Holder>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, Holder>>> = OnceLock::new();
    TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Jeton d’un appel de script ; il cesse de valoir quand `Grant` est abandonné (fin du script).
pub struct Grant {
    pub token: String,
}

impl Drop for Grant {
    fn drop(&mut self) {
        if let Ok(mut all) = tokens().lock() {
            all.remove(&self.token);
        }
    }
}

/// Ouvre le pont pour un appel de la fonction `module/fonction` ; `examples` : l’appel montre des données d’exemple,
/// et ce que le script demande par le pont aussi (aucune requête vers un service).
#[cfg(test)]
pub(super) fn grant(module: &str, function: &str, examples: bool) -> Grant {
    grant_subject(Subject {
        kind: "function".into(),
        module: module.to_string(),
        reference: format!("{module}/{function}"),
        instance: None,
        accounts: Default::default(),
        examples,
    })
}

/// Ouvre le pont pour un demandeur : un jeton aléatoire de 48 caractères, valable tant que `Grant` vit.
pub fn grant_subject(subject: Subject) -> Grant {
    use rand::Rng;
    let token: String = rand::rng().sample_iter(rand::distr::Alphanumeric).take(48).map(char::from).collect();
    if let Ok(mut all) = tokens().lock() {
        all.insert(token.clone(), (subject, crate::kernel::listening_pass::current()));
    }
    Grant { token }
}

/// Remplace dans `text` tout jeton du pont encore valable par « [jeton] » : rien de ce qui part au journal ne
/// le porte en clair.
pub fn redact(text: &str) -> String {
    let Ok(all) = tokens().lock() else { return text.to_string() };
    all.keys().fold(text.to_string(), |text, token| if text.contains(token.as_str()) { text.replace(token.as_str(), "[jeton]") } else { text })
}

/// Adresse du pont, à passer au script.
pub fn url(state: &AppState) -> Option<String> {
    state.server().ok().map(|server| format!("http://127.0.0.1:{}/sdk", server.port))
}

pub(super) fn holder_of(headers: &HeaderMap) -> Option<Holder> {
    let token = headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")?.trim();
    tokens().lock().ok()?.get(token).cloned()
}

#[cfg(test)]
pub(super) fn subject_of(headers: &HeaderMap) -> Option<Subject> {
    holder_of(headers).map(|(subject, _)| subject)
}
