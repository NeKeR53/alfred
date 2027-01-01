//! Les échanges avec le serveur : ce qu’on lui envoie, ce qu’on lit de ses réponses, et ce que dit une panne.

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

#[cfg(windows)]
use super::enclosure;
use super::generated;
use crate::agents::adapters::opencode_server::Failed;
use crate::kernel::error::{AppError, AppResult};

pub(super) fn typed<T: DeserializeOwned>(value: &str) -> AppResult<T> {
    serde_json::from_value(Value::from(value)).map_err(|_| AppError::new("Identifiant OpenCode invalide."))
}

pub(super) fn body<T: DeserializeOwned>(value: Value) -> AppResult<T> {
    serde_json::from_value(value).map_err(|error| {
        log::warn!("demande OpenCode refusée par les types du protocole : {error}");
        AppError::new("La demande OpenCode est invalide.")
    })
}

fn json_of(value: &impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Réponse réussie, en JSON. Chaque version d’OpenCode ajoute des champs (`time.busy` en 2.4), que les types générés
/// refusent : le corps reçu est alors lu tel quel, au lieu de passer pour un serveur muet. Un corps d’erreur en objet
/// JSON est toujours lu comme une erreur : un objet refusé par les types vient donc d’une réponse réussie. L’erreur
/// du client généré pèse plus de 130 octets : elle est rendue dans une boîte.
pub(super) fn tolerant<T: serde::Serialize, E>(
    result: Result<progenitor_client::ResponseValue<T>, generated::Error<E>>,
) -> Result<Value, Box<generated::Error<E>>> {
    match result {
        Ok(response) => Ok(json_of(&response.into_inner())),
        Err(generated::Error::InvalidResponsePayload(bytes, error)) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) if value.is_object() => {
                log::debug!("réponse OpenCode hors des types du protocole, lue telle quelle : {error}");
                Ok(value)
            }
            _ => Err(Box::new(generated::Error::InvalidResponsePayload(bytes, error))),
        },
        Err(error) => Err(Box::new(error)),
    }
}

/// Erreur d’API rendue lisible sans transmettre le corps brut de la réponse.
pub(super) fn api_error<E>(error: generated::Error<E>) -> AppError {
    match error.status().map(|status| status.as_u16()) {
        Some(404) => AppError::new("La session OpenCode est introuvable."),
        Some(400 | 422) => AppError::new("OpenCode a refusé la demande d’Alfred."),
        _ => unavailable(),
    }
}

/// Réglage de la conversation refusé (modèle, niveau de raisonnement) : une session neuve n’y changerait rien. Le
/// détail `{ "kind": "settings" }` dit à l’interface de ne pas retenter sans la reprise : le message est aussitôt
/// « non envoyé », au lieu d’attendre deux fois le chargement des modèles (22 s).
pub(super) fn unavailable() -> AppError {
    Failed::Silent.into()
}

pub(super) fn settings_error(message: &str) -> AppError {
    AppError { message: message.into(), detail: Some(json!({ "kind": "settings" })) }
}

/// Le serveur n’a pas démarré : ce qui s’est passé, et ce qu’OpenCode en a dit. `code` : `None` s’il tournait encore,
/// `Some(None)` s’il a été tué.
fn not_started(code: Option<Option<i64>>, said: &str) -> AppError {
    let reason = match code {
        None => crate::kernel::i18n::fr("aucune réponse en 30 secondes").to_string(),
        Some(None) => crate::kernel::i18n::fr("arrêté par le système").to_string(),
        // Codes NTSTATUS de Windows : lisibles en hexadécimal.
        Some(Some(code)) => {
            let code = if code > 0xFFFF { format!("0x{code:08X}") } else { code.to_string() };
            crate::kernel::i18n::fr(format!("arrêté avec le code {code}"))
        }
    };
    if said.is_empty() {
        return AppError::new(format!("OpenCode n’a pas démarré son serveur local : {reason}."));
    }
    AppError::new(format!("OpenCode n’a pas démarré son serveur local : {reason}. OpenCode dit : {said}"))
}

impl From<Failed> for AppError {
    fn from(cause: Failed) -> Self {
        let not_launched = |error: String| AppError::new(format!("Impossible de lancer opencode : {error}"));
        match cause {
            Failed::NotLaunched(error) => not_launched(error),
            #[cfg(windows)]
            Failed::Refused(error) => not_launched(enclosure::launch_refused(error)),
            Failed::NoPort => AppError::new("Aucun port local n’est disponible."),
            Failed::Silent => AppError::new("Le serveur OpenCode d’Alfred ne répond pas."),
            Failed::NotStarted { code, said } => not_started(code, &said),
        }
    }
}
