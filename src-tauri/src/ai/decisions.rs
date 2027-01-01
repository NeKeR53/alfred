//! Décisions locales : un modèle de décision (Laya multilingue, de Convai Innovations, Apache-2.0) lit un texte et
//! répond à des questions typées — un choix parmi des options, un niveau sur une échelle, un oui ou un non — avec la
//! probabilité de chaque réponse. Il ne génère pas de texte : une seule passe, sur cet ordinateur, sans service ni
//! Python. Les pages et les fonctions l’appellent par `ai.decide`.
//!
//! Le modèle (`convaiinnovations/laya-multilingual`, encodeur mmBERT-base et tête de décision, 647 Mo) se
//! télécharge une fois, quand l’utilisateur l’accepte dans Réglages › Modèles, dans le cache Hugging Face (voir
//! `model_files`).
//! Il tourne en Rust par candle et reproduit le paquet Python `laya` 0.4.35 : même gabarit d’entrée
//! (`[CLS] <type> question: … [SEP] [MASK] option … [SEP] texte [SEP]`), mêmes budgets de jetons, même décodage
//! (température, probabilités, confiance). `decisions_golden.json` garde ses réponses sur douze cas.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::ai::adapters::compute_process::Stopped;
use crate::ai::adapters::decision_files;
use crate::kernel::error::{opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

mod answers;
mod engine;
mod laya;
mod model_state;
mod questions;
mod service;
mod spec;
#[cfg(test)]
mod tests;

use engine::{fall_back, Engine};
pub use engine::WORKER_FLAG;
pub use engine::worker_main;
pub(in crate::ai) use laya::{AgentConfig, EncoderConfig, Network, NetworkFailure};
use model_state::{installed, lock, model_state};
pub use model_state::{download, model_status};
use questions::parse_request;
use service::{decide_with_service, provider};

/// Le tour du modèle : un seul chargement et une seule décision à la fois. Les appels simultanés attendent leur tour,
/// chacun dans son thread bloquant (jamais celui de la fenêtre ni le moteur asynchrone), au lieu de charger chacun
/// 647 Mo ou de se disputer le calcul.
fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn missing_model() -> AppError {
    AppError::new("Les décisions locales ne sont pas encore installées : l’utilisateur télécharge leur modèle dans Réglages › Modèles › Voir, entendre, chercher.")
}

/// Le modèle chargé ; une erreur claire s’il manque ou s’il est abîmé.
fn model(state: &AppState) -> AppResult<Arc<Engine>> {
    if let Some(loaded) = lock()?.loaded.clone() {
        return Ok(loaded);
    }
    let Some(installed) = installed(state) else {
        return Err(missing_model());
    };
    match Engine::start(&installed) {
        Ok(model) => {
            let model = Arc::new(model);
            let mut current = lock()?;
            current.damaged = None;
            current.loaded = Some(model.clone());
            Ok(model)
        }
        Err(error) => {
            lock()?.damaged = Some(error.message.clone());
            state.emit("decisions:changed", Value::Null);
            Err(error)
        }
    }
}

/// Le code du module demande-t-il des décisions (`ai.decide` dans une page, une fonction ou une librairie) ?
fn uses_decisions(dir: &Path) -> bool {
    const CODE: [&str; 8] = ["ts", "tsx", "js", "jsx", "mjs", "py", "sh", "ps1"];
    decision_files::some_code_mentions(dir, 4, &CODE, "node_modules", 1024 * 1024, "decide")
}

/// Quand s’ouvre une page d’un module qui demande des décisions : le modèle se charge en arrière-plan et fait une
/// décision à blanc (le calcul sur Metal y prépare ses programmes), si bien que la première vraie décision n’attend
/// pas. Sans effet si le modèle n’est pas installé ou déjà chargé ; jamais sur le thread de l’appelant.
pub fn warm_for_module(state: &Arc<AppState>, module_dir: PathBuf) {
    static WARMING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering;
    let ready = model_state().lock().is_ok_and(|current| current.loaded.is_some() || current.damaged.is_some() || current.downloading.is_some());
    if ready || installed(state).is_none() || WARMING.swap(true, Ordering::AcqRel) {
        return;
    }
    let state = state.clone();
    let spawned = std::thread::Builder::new().name("decisions-warm".into()).spawn(move || {
        if uses_decisions(&module_dir) {
            let _turn = turn();
            if let Ok(model) = model(&state) {
                if let Ok(request) = parse_request(&json!({ "text": "Bonjour", "type": "yesno", "question": "Est-ce une salutation ?" })) {
                    let _ = model.decide(&json!({ "text": "Bonjour", "type": "yesno", "question": "Est-ce une salutation ?" }), &request);
                }
            }
        }
        WARMING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        WARMING.store(false, Ordering::Release);
    }
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "decisions.model" => Some(Ok(model_status(state))),
        "decisions.download" => Some(download(state.clone()).map(|()| model_status(state))),
        "frame.ai.decide" => {
            let state = state.clone();
            let args = args.clone();
            let result = tokio::task::spawn_blocking(move || -> AppResult<Value> {
                // Le sujet (page ou fonction) est vérifié par le pont ; la décision ne lit rien de l’espace.
                let subject: Option<crate::accounts::api::Subject> = opt_arg(&args, "subject")?;
                // Une décision apprise (AP-91) : le même service que les agents et la pastille, jamais un second chemin.
                if args.get("decision").is_some_and(|decision| !decision.is_null()) {
                    return crate::ai::learned::decide_command(&state, &args);
                }
                let request = parse_request(&args)?;
                // Un service (le sien, celui d’Alfred, celui du module) décide à la place du modèle local.
                if let Some(remote) = provider(&state, subject.as_ref().map(|subject| subject.module.as_str()))? {
                    return decide_with_service(&remote, &request);
                }
                let _turn = turn();
                let model = model(&state)?;
                match model.decide(&args, &request) {
                    // Le processus de calcul est tombé : la décision est refaite au cran suivant.
                    Err(Stopped::Crashed(reason)) => {
                        fall_back(&reason);
                        lock()?.loaded = None;
                        self::model(&state)?.decide(&args, &request).map_err(Stopped::into_error)
                    }
                    other => other.map_err(Stopped::into_error),
                }
            })
            .await
            .unwrap_or_else(|_| Err(AppError::new("La décision a échoué.")));
            Some(result)
        }
        _ => None,
    }
}
