//! Modèles locaux des fonctionnalités d’IA, sous une seule forme : pour chaque fonctionnalité, les modèles proposés
//! (taille, téléchargé ou non), celui qui sert, celui qui est choisi mais manque, et le téléchargement en cours.
//! Réglages › Modèles n’en montre qu’un sélecteur par fonctionnalité.
//!
//! Rien n’est dupliqué : chaque commande passe par celles de la fonctionnalité (`semantic.*`, `ocr.*`,
//! `decisions.*`, `vision.*`, `voice.whisper.*`, `voice.qwen.install`, `meetings.diarization.*`).
//!
//! | Commande | Rôle |
//! | --- | --- |
//! | `ai.localModels` | Toutes les fonctionnalités, en un appel, hors du fil principal. |
//! | `ai.useLocalModel` | `{ capability, model, path? }` : sert le modèle s’il est là ; sinon, il est retenu (`wanted`). |
//! | `ai.downloadLocalModel` | `{ capability, model }` : le télécharge ; une fois là, il sert. |
//! | `ai.removeLocalModel` | `{ capability, model }` : efface un modèle téléchargé (dictée, images, et un modèle d’avant de la recherche par le sens). |
//!
//! Pendant un téléchargement lancé ici, le cœur annonce l’avancement par `ai:local` (`{ capability, downloading }`)
//! chaque seconde, puis une dernière fois à la fin : l’interface n’a pas de minuterie à elle.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::ai::ai_providers::{local_engine, Capability};
use crate::ai::api::LocalEngine;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

const MB: u64 = 1024 * 1024;

fn wanted_setting(capability: Capability) -> String {
    format!("ai.local.wanted.{}", capability.id())
}

pub(crate) fn read_wanted(state: &AppState, capability: Capability) -> Option<String> {
    let db = state.app_db.lock().ok()?;
    crate::kernel::app_db::get_setting(&db, &wanted_setting(capability)).ok().flatten().and_then(|value| value.as_str().map(str::to_string))
}

pub(crate) fn write_wanted(state: &AppState, capability: Capability, model: Option<&str>) -> AppResult<()> {
    let db = state.app_db()?;
    crate::kernel::app_db::set_setting(&db, &wanted_setting(capability), &model.map_or(Value::Null, |model| json!(model)))
}

/// Un modèle unique (recherche par le sens, OCR, décisions, locuteurs), d’après son `model_status`.
fn single(capability: Capability, status: &Value, label: &str) -> Value {
    let id = status["model"].as_str().unwrap_or_default().to_string();
    let ready = status["status"] == "ready";
    let downloading = (status["status"] == "downloading").then(|| {
        json!({ "model": id, "received": status["received"].as_u64().unwrap_or(0), "total": status["total"].as_u64().unwrap_or(0) })
    });
    let bytes = status["sizeMb"].as_u64().unwrap_or(0) * MB;
    json!({
        "capability": capability.id(),
        "available": true,
        "options": [{ "id": id, "label": label, "bytes": bytes, "installed": ready, "recommended": true, "summary": id }],
        "current": id,
        "wanted": Value::Null,
        "downloading": downloading,
        "error": status["error"].as_str().map(|message| json!({ "model": id, "message": message })),
        "damaged": if status["status"] == "damaged" { status["damaged"].clone() } else { Value::Null },
        // Recherche par le sens : un modèle plus ancien sert en attendant le nouveau.
        "serving": status.get("current").cloned().unwrap_or(Value::Null),
        "removable": false,
        // Modèles d’avant, qui ne servent plus : à libérer, jamais à choisir.
        "former": status.get("former").cloned().unwrap_or_else(|| json!([])),
    })
}

/// Plusieurs niveaux (dictée, images) : `levels`, `current`, `recommended`, `downloading { level }`, `error { level }`.
fn levels(state: &AppState, capability: Capability, status: &Value, available: bool) -> Value {
    let options: Vec<Value> = status["levels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|level| {
            json!({
                "id": level["id"],
                "label": level["label"],
                "bytes": level["bytes"],
                "installed": level["installed"],
                "recommended": status["recommended"] == level["id"],
                "summary": level["summary"],
                "nonCommercial": level["nonCommercial"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    let current = status["current"].as_str().map(str::to_string);
    let wanted = read_wanted(state, capability).filter(|wanted| Some(wanted) != current.as_ref());
    let downloading = status["downloading"].as_object().map(|download| {
        json!({ "model": download.get("level"), "received": download.get("received"), "total": download.get("total") })
    });
    let error = status["error"].as_object().map(|error| json!({ "model": error.get("level"), "message": error.get("message") }));
    let damaged = status["damaged"].as_object().and_then(|damaged| damaged.get("message").cloned()).unwrap_or(Value::Null);
    json!({
        "capability": capability.id(),
        "available": available,
        "options": options,
        "current": current,
        "wanted": wanted,
        "downloading": downloading,
        "error": error,
        "damaged": damaged,
        "serving": Value::Null,
        "removable": true,
    })
}

fn engine_of(state: &AppState, capability: Capability) -> AppResult<Arc<dyn LocalEngine>> {
    local_engine(state, capability).ok_or_else(|| AppError::new("Pas de modèle local pour cette fonctionnalité."))
}

/// La dictée : les niveaux téléchargés par Alfred, et le fichier indiqué à la main s’il y en a un.
async fn transcription(state: &Arc<AppState>) -> AppResult<Value> {
    let status = engine_of(state, Capability::Transcription)?.offer(state, Capability::Transcription).await?;
    let mut shape = levels(state, Capability::Transcription, &status, true);
    if let Some(custom) = status["custom"].as_str().filter(|custom| !custom.is_empty()) {
        let name = std::path::Path::new(custom).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| custom.to_string());
        if let Some(options) = shape["options"].as_array_mut() {
            options.push(json!({ "id": "file", "label": crate::kernel::i18n::fr(format!("Fichier : {name}")), "bytes": 0, "installed": true, "recommended": false, "summary": custom }));
        }
        if status["current"].is_null() {
            shape["current"] = json!("file");
        }
    }
    Ok(shape)
}

/// La voix d’Alfred : sa voix (Qwen3-TTS, téléchargée), la voix du système, ou Kokoro (fichiers indiqués).
async fn speech(state: &Arc<AppState>) -> AppResult<Value> {
    let offer = engine_of(state, Capability::Speech)?.offer(state, Capability::Speech).await?;
    let fits = offer["fits"].as_bool().unwrap_or(false);
    let kokoro = &offer["kokoro"];
    let kokoro_ready = !kokoro["model"].is_null() && !kokoro["voices"].is_null() && !kokoro["python"].is_null();
    let download = &offer["download"];
    Ok(json!({
        "capability": Capability::Speech.id(),
        "available": true,
        "options": [
            { "id": "qwen", "label": crate::kernel::i18n::fr("Voix d’Alfred (Qwen3-TTS)"), "bytes": offer["bytes"], "installed": offer["installed"], "recommended": fits, "summary": crate::kernel::i18n::fr("Un majordome à la voix grave, calculée sur cet ordinateur.") },
            { "id": "system", "label": crate::kernel::i18n::fr("Voix du système"), "bytes": 0, "installed": true, "recommended": !fits, "summary": crate::kernel::i18n::fr("Les voix fournies avec l’ordinateur.") },
            { "id": "kokoro", "label": "Kokoro", "bytes": 0, "installed": kokoro_ready, "recommended": false, "summary": crate::kernel::i18n::fr("kokoro-onnx, avec ses fichiers indiqués à la main.") },
        ],
        "current": offer["backend"],
        "wanted": Value::Null,
        "downloading": download.get("total").map(|_| json!({ "model": "qwen", "received": download["received"], "total": download["total"] })),
        "error": download.get("error").map(|message| json!({ "model": "qwen", "message": message })),
        "damaged": Value::Null,
        "serving": Value::Null,
        "removable": false,
        "kokoro": kokoro,
    }))
}

/// L’état local d’une fonctionnalité ; `None` : Alfred n’a pas de modèle local pour elle.
async fn one(state: &Arc<AppState>, capability: Capability) -> AppResult<Option<Value>> {
    let offer = || async { engine_of(state, capability)?.offer(state, capability).await };
    Ok(Some(match capability {
        Capability::Embeddings => single(capability, &offer().await?, crate::kernel::i18n::fr("EmbeddingGemma (multilingue)")),
        Capability::Ocr => single(capability, &offer().await?, crate::kernel::i18n::fr("PP-OCR (50 langues)")),
        Capability::Decisions => {
            let state = state.clone();
            let status = tokio::task::spawn_blocking(move || crate::ai::decisions::model_status(&state)).await.map_err(|_| AppError::new("L’état du modèle n’a pas pu être lu."))?;
            single(capability, &status, crate::kernel::i18n::fr("Laya multilingue"))
        }
        Capability::Diarization => single(capability, &offer().await?, crate::kernel::i18n::fr("Nemotron (séparation des voix)")),
        Capability::Vision => {
            let status = offer().await?;
            let available = status["available"].as_bool().unwrap_or(false);
            levels(state, capability, &status, available)
        }
        Capability::Transcription => transcription(state).await?,
        Capability::Speech => speech(state).await?,
        Capability::Llm => return Ok(None),
    }))
}

/// Toutes les fonctionnalités qui ont un modèle local, en un appel. Une lecture en échec le dit à sa place, sans
/// retenir les autres.
async fn all(state: &Arc<AppState>) -> AppResult<Value> {
    let mut list = Vec::new();
    for capability in Capability::ALL {
        match one(state, capability).await {
            Ok(Some(value)) => list.push(value),
            Ok(None) => {}
            Err(error) => list.push(json!({ "capability": capability.id(), "available": true, "options": [], "readError": error.message })),
        }
    }
    Ok(json!({ "models": list }))
}

fn capability_of(args: &Value) -> AppResult<Capability> {
    Capability::parse(&arg::<String>(args, "capability")?)
}

fn known(shape: &Value, model: &str) -> AppResult<bool> {
    let option = shape["options"].as_array().into_iter().flatten().find(|option| option["id"] == model);
    option.map(|option| option["installed"].as_bool().unwrap_or(false)).ok_or_else(|| AppError::new(format!("Modèle « {model} » inconnu.")))
}

/// Sert un modèle local : tout de suite s’il est là, sinon il est retenu et la ligne propose de le télécharger.
async fn use_model(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let capability = capability_of(args)?;
    let model: String = arg(args, "model")?;
    let shape = one(state, capability).await?.ok_or_else(|| AppError::new("Pas de modèle local pour cette fonctionnalité."))?;
    match capability {
        Capability::Speech => {
            known(&shape, &model)?;
            engine_of(state, capability)?.serve(state, capability, &model).await?;
        }
        Capability::Transcription if model == "file" => {
            let path: String = opt_arg(args, "path")?.ok_or_else(|| AppError::new("Indiquez le fichier du modèle."))?;
            engine_of(state, capability)?.serve_file(state, capability, &path).await?;
            write_wanted(state, capability, None)?;
        }
        Capability::Transcription | Capability::Vision => {
            if known(&shape, &model)? {
                engine_of(state, capability)?.serve(state, capability, &model).await?;
                write_wanted(state, capability, None)?;
            } else {
                write_wanted(state, capability, Some(&model))?;
            }
        }
        // Un seul modèle : rien à choisir.
        _ => {
            known(&shape, &model)?;
        }
    }
    state.emit("ai:local", json!({ "capability": capability.id() }));
    Ok(one(state, capability).await?.unwrap_or(Value::Null))
}

/// Télécharge un modèle local par la commande de sa fonctionnalité ; une fois là, il sert.
async fn download(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let capability = capability_of(args)?;
    let model: String = arg(args, "model")?;
    let started = match capability {
        Capability::Decisions => crate::ai::decisions::handle(state, "decisions.download", &Value::Null).await,
        Capability::Llm => None,
        _ => {
            if matches!(capability, Capability::Vision | Capability::Transcription) {
                write_wanted(state, capability, Some(&model))?;
            }
            engine_of(state, capability)?.download(state, capability, &model).await
        }
    };
    started.unwrap_or_else(|| Err(AppError::new("Pas de modèle local à télécharger pour cette fonctionnalité.")))?;
    state.emit("ai:local", json!({ "capability": capability.id() }));
    watch_download(state, capability);
    Ok(one(state, capability).await?.unwrap_or(Value::Null))
}

/// Les fonctionnalités dont un téléchargement est suivi : un seul suivi par fonctionnalité.
static WATCHED: Mutex<Option<HashSet<Capability>>> = Mutex::new(None);

/// Annonce l’avancement d’un téléchargement par `ai:local`, chaque seconde, jusqu’à sa fin (ou son échec).
fn watch_download(state: &Arc<AppState>, capability: Capability) {
    {
        let mut watched = WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !watched.get_or_insert_with(HashSet::new).insert(capability) {
            return;
        }
    }
    let state = state.clone();
    // Le suivi relit l’état des modèles sur le disque : il cède les fils d’exécution.
    crate::kernel::blocking::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let downloading = match one(&state, capability).await {
                Ok(Some(shape)) => shape["downloading"].clone(),
                _ => Value::Null,
            };
            state.emit("ai:local", json!({ "capability": capability.id(), "downloading": downloading }));
            if downloading.is_null() {
                break;
            }
        }
        let mut watched = WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        watched.get_or_insert_with(HashSet::new).remove(&capability);
    });
}

/// Efface un modèle téléchargé (dictée, images, ancien modèle de la recherche par le sens) pour libérer la place.
async fn remove(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let capability = capability_of(args)?;
    let model: String = arg(args, "model")?;
    let removed = match local_engine(state, capability) {
        Some(engine) => engine.remove(state, capability, &model).await,
        None => None,
    };
    removed.unwrap_or_else(|| Err(AppError::new("Ce modèle ne se supprime pas d’ici.")))?;
    state.emit("ai:local", json!({ "capability": capability.id() }));
    Ok(one(state, capability).await?.unwrap_or(Value::Null))
}

/// Choisit le modèle local de transcription (la page Réunions comme Réglages) : il sert s’il est là, sinon il est
/// retenu jusqu’à son téléchargement.
pub(crate) async fn choose_transcription(state: &Arc<AppState>, model: &str) -> AppResult<Value> {
    use_model(state, &json!({ "capability": "transcription", "model": model })).await
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let result = match command {
        "ai.localModels" => all(state).await,
        "ai.useLocalModel" => use_model(state, args).await,
        "ai.downloadLocalModel" => download(state, args).await,
        "ai.removeLocalModel" => remove(state, args).await,
        _ => return None,
    };
    // Libellés, résumés et erreurs des modèles sont écrits en français : ils partent dans la langue de l’utilisateur.
    Some(result.map(|mut value| {
        crate::kernel::i18n::translate_fields(&mut value, &["label", "summary", "message", "damaged", "readError", "recommendedReason"]);
        value
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_feature_with_a_local_model_has_one_selector_shape() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let all = crate::accounts::clients::testing::invoke(&state, "ai.localModels", Value::Null).await.unwrap();
        let models = all["models"].as_array().unwrap();
        let ids: Vec<&str> = models.iter().filter_map(|model| model["capability"].as_str()).collect();
        assert_eq!(ids, ["embeddings", "transcription", "speech", "diarization", "ocr", "vision", "decisions"]);
        for model in models {
            assert!(model.get("readError").is_none(), "{model}");
            assert!(!model["options"].as_array().unwrap().is_empty() || model["available"] == false, "{model}");
        }
        // Un modèle inconnu est refusé, sans rien changer.
        let error = crate::accounts::clients::testing::invoke(&state, "ai.useLocalModel", json!({ "capability": "ocr", "model": "inconnu" })).await.unwrap_err();
        assert!(error.message.contains("inconnu"), "{}", error.message);
    }

    /// La voix demandée reste celle des Réglages, téléchargée ou non, avec ou sans carte graphique.
    #[tokio::test]
    async fn a_chosen_voice_stays_the_current_one() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        for model in ["system", "qwen", "system"] {
            let chosen = crate::accounts::clients::testing::invoke(&state, "ai.useLocalModel", json!({ "capability": "speech", "model": model })).await.unwrap();
            assert_eq!(chosen["current"], model);
            let settings = crate::accounts::clients::testing::invoke(&state, "voice.settings.get", json!({})).await.unwrap();
            assert_eq!(settings["ttsBackend"], model);
        }
        let shape = one(&state, Capability::Speech).await.unwrap().unwrap();
        let recommended: Vec<&Value> = shape["options"].as_array().unwrap().iter().filter(|option| option["recommended"] == true).collect();
        assert_eq!(recommended.len(), 1);
        assert_eq!(recommended[0]["id"] == "qwen", crate::voice::fits_alfred_voice());
    }

    #[tokio::test]
    async fn a_missing_dictation_level_is_kept_as_wanted_until_downloaded() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let all = crate::accounts::clients::testing::invoke(&state, "ai.localModels", Value::Null).await.unwrap();
        let transcription = all["models"].as_array().unwrap().iter().find(|model| model["capability"] == "transcription").unwrap().clone();
        let Some(missing) = transcription["options"].as_array().unwrap().iter().find(|option| option["installed"] == false) else { return };
        let id = missing["id"].as_str().unwrap();
        let chosen = crate::accounts::clients::testing::invoke(&state, "ai.useLocalModel", json!({ "capability": "transcription", "model": id })).await.unwrap();
        assert_eq!(chosen["wanted"], id);
        assert_ne!(chosen["current"], id);
    }
}
