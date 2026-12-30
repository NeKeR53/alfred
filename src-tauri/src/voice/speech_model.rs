//! Le modèle de la voix d’Alfred : Qwen3-TTS 0.6B en 8 bits et son codec, convertis pour qwentts.cpp. Téléchargés par la
//! source des modèles et le même code que les autres (`model_files`), en arrière-plan.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::ai::api::{hub_cache, LocalModels, ModelSpec};
use crate::kernel::state::AppState;

/// Événement poussé à l’interface quand le téléchargement avance ou finit.
const EVENT: &str = "voice:qwen";
const SPEC: ModelSpec = ModelSpec {
    repo: "Serveurperso/Qwen3-TTS-GGUF",
    legacy_dir: "",
    legacy_revision: "",
    files: &["qwen-talker-0.6b-base-Q8_0.gguf", "qwen-tokenizer-12hz-Q8_0.gguf"],
};
pub const BYTES: u64 = 992_615_488 + 291_150_624;

/// Le modèle et son codec, s’ils sont téléchargés.
pub fn paths() -> Option<(PathBuf, PathBuf)> {
    let installed = SPEC.installed_in_any_snapshot(&hub_cache())?;
    Some((installed.dir.join(SPEC.files[0]), installed.dir.join(SPEC.files[1])))
}

#[derive(Default)]
struct Download {
    current: Option<(u64, u64)>,
    error: Option<String>,
}

fn state() -> &'static Mutex<Download> {
    static STATE: OnceLock<Mutex<Download>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(Download::default()))
}

/// Le téléchargement en cours ou son dernier échec, pour Réglages ; nul sinon.
pub fn progress() -> Value {
    let Ok(download) = state().lock() else { return Value::Null };
    match (&download.current, &download.error) {
        (Some((received, total)), _) => json!({ "received": received, "total": total }),
        (None, Some(message)) => json!({ "error": message }),
        _ => Value::Null,
    }
}

/// Télécharge en arrière-plan ; `done` est appelé une fois les fichiers en place. Sans effet si c’est déjà en cours.
pub fn download<F, Fut>(app: Arc<AppState>, done: F) -> AppResult<()>
where
    F: FnOnce(Arc<AppState>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    {
        let mut download = state().lock().map_err(|_| AppError::new("Téléchargement indisponible."))?;
        if download.current.is_some() {
            return Ok(());
        }
        *download = Download { current: Some((0, BYTES)), error: None };
    }
    crate::kernel::blocking::spawn(async move {
        let notifier = app.clone();
        let notified = AtomicU64::new(0);
        let result = app.port::<dyn LocalModels>().fetch(&SPEC, &app, BYTES, &AppError::new, Box::new(move |received, total| {
            if let Ok(mut download) = state().lock() {
                download.current = Some((received, total));
            }
            if received >= notified.load(Ordering::Relaxed) + 8 * 1024 * 1024 {
                notified.store(received, Ordering::Relaxed);
                notifier.emit(EVENT, Value::Null);
            }
        }))
        .await;
        if let Ok(mut download) = state().lock() {
            *download = Download { current: None, error: result.as_ref().err().map(|error| error.message.clone()) };
        }
        if result.is_ok() {
            done(app.clone()).await;
        }
        app.emit(EVENT, Value::Null);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les fichiers existent chez Hugging Face, à la taille annoncée (réseau ; ignoré par défaut).
    #[tokio::test]
    #[ignore]
    async fn the_voice_is_on_hugging_face() {
        let url = format!("https://huggingface.co/api/models/{}/tree/main", SPEC.repo);
        let files: Value = reqwest::get(url).await.unwrap().json().await.unwrap();
        let size = |name: &str| files.as_array().unwrap().iter().find(|file| file["path"] == name).and_then(|file| file["size"].as_u64());
        assert_eq!(SPEC.files.iter().filter_map(|name| size(name)).sum::<u64>(), BYTES);
    }
}
