use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast::{error::RecvError, Receiver};

/// Événement poussé vers l’interface : fenêtre Tauri et, en développement, navigateur relié par le pont HTTP.
#[derive(Debug, Clone, Serialize)]
pub struct AppEvent {
    pub name: String,
    pub payload: Value,
}

impl AppEvent {
    /// Cette interface a pris trop de retard : `missed` événements, questions comprises, ne lui parviendront jamais.
    /// Elle relit ce qu’elle affiche (`src/shell/coreLag.ts`). Rendu à elle seule, jamais diffusé : les autres
    /// interfaces n’ont rien perdu, et l’annoncer à toutes nourrirait le retard.
    pub fn lagged(missed: u64) -> Self {
        Self { name: "events:lagged".to_string(), payload: json!({ "missed": missed }) }
    }
}

/// Événement suivant d’une interface, ou `events:lagged` si elle en a perdu ; `None` quand le cœur s’arrête.
pub async fn next(events: &mut Receiver<AppEvent>) -> Option<AppEvent> {
    match events.recv().await {
        Ok(event) => Some(event),
        Err(RecvError::Lagged(missed)) => {
            log::warn!("interface en retard : {missed} événements perdus, elle relit ce qu’elle affiche");
            Some(AppEvent::lagged(missed))
        }
        Err(RecvError::Closed) => None,
    }
}
