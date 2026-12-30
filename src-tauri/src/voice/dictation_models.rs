//! Modèles de dictée téléchargés par Alfred depuis Hugging Face : ceux convertis pour transcribe.cpp (GGUF, dépôts
//! `handy-computer/*`) et les niveaux de Whisper (ggml, dépôt `ggerganov/whisper.cpp`), que le même moteur lit. Ils
//! passent par la source des modèles (Hugging Face ou le miroir de l’entreprise) et le même code que les autres
//! modèles locaux (`model_files`) : liste des fichiers, GET simple, empreinte annoncée, cache Hugging Face partagé.
//!
//! Le dépôt de Whisper range tous les niveaux : chacun est un modèle à part, reconnu dans n’importe quelle révision
//! du cache (télécharger un niveau avance `refs/main`, ceux déjà là restent dans la leur).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::ai::api::{hub_cache, short_revision, Installed, LocalModels, ModelSpec};
use crate::kernel::state::AppState;

const WHISPER: &str = "ggerganov/whisper.cpp";
/// Événement poussé à l’interface quand un niveau change (téléchargement, choix).
pub const EVENT: &str = "voice:whisper";

pub struct Level {
    pub id: &'static str,
    /// Nom affiché.
    pub label: &'static str,
    pub spec: ModelSpec,
    /// Taille du fichier, annoncée avant le téléchargement.
    pub bytes: u64,
    /// Ce qu’il apporte, en une ligne.
    pub summary: &'static str,
}

const fn level(
    id: &'static str,
    label: &'static str,
    repo: &'static str,
    file: &'static [&'static str],
    bytes: u64,
    summary: &'static str,
) -> Level {
    Level { id, label, spec: ModelSpec { repo, legacy_dir: "", legacy_revision: "", files: file }, bytes, summary }
}

/// Les modèles proposés, tous capables de français. Les identifiants sont enregistrés dans les réglages.
pub const LEVELS: [Level; 9] = [
    level(
        "parakeet-ultra",
        "Parakeet Ultra",
        "handy-computer/parakeet-ultra-gguf",
        &["parakeet-ultra-Q8_0.gguf"],
        740_363_168,
        crate::kernel::i18n::fr("Le plus rapide, précis en français ; 25 langues d’Europe."),
    ),
    level(
        "parakeet-v3",
        "Parakeet V3",
        "handy-computer/parakeet-tdt-0.6b-v3-gguf",
        &["parakeet-tdt-0.6b-v3-Q8_0.gguf"],
        739_508_576,
        crate::kernel::i18n::fr("L’original de NVIDIA, dont Parakeet Ultra est tiré ; 25 langues d’Europe."),
    ),
    level(
        "qwen3-asr-0.6b",
        "Qwen3-ASR 0.6B",
        "handy-computer/Qwen3-ASR-0.6B-gguf",
        &["Qwen3-ASR-0.6B-Q8_0.gguf"],
        850_423_456,
        crate::kernel::i18n::fr("30 langues."),
    ),
    level("tiny", "Whisper tiny", WHISPER, &["ggml-tiny.bin"], 77_691_713, crate::kernel::i18n::fr("Très léger, mais beaucoup de fautes : pour essayer.")),
    level("base", "Whisper base", WHISPER, &["ggml-base.bin"], 147_951_465, crate::kernel::i18n::fr("Léger, encore des fautes fréquentes en français.")),
    level("small", "Whisper small", WHISPER, &["ggml-small.bin"], 487_601_967, crate::kernel::i18n::fr("Correct en français : pour un ordinateur modeste.")),
    level("medium", "Whisper medium", WHISPER, &["ggml-medium.bin"], 1_533_763_059, crate::kernel::i18n::fr("Plus lent que large-v3-turbo, pour une taille proche.")),
    level(
        "large-v3-turbo",
        "Whisper large-v3-turbo",
        WHISPER,
        &["ggml-large-v3-turbo.bin"],
        1_624_555_275,
        crate::kernel::i18n::fr("Presque aussi précis que large-v3, plusieurs fois plus rapide ; 99 langues."),
    ),
    level("large-v3", "Whisper large-v3", WHISPER, &["ggml-large-v3.bin"], 3_095_033_483, crate::kernel::i18n::fr("Lent et gourmand en mémoire ; 99 langues.")),
];

pub fn find(id: &str) -> Option<&'static Level> {
    LEVELS.iter().find(|level| level.id == id)
}

impl Level {
    pub fn file(&self) -> &'static str {
        self.spec.files[0]
    }

    fn installed_in(&self, hub_cache: &std::path::Path) -> Option<Installed> {
        self.spec.installed_in_any_snapshot(hub_cache)
    }

    pub fn installed(&self) -> Option<Installed> {
        self.installed_in(&hub_cache())
    }

    /// Le fichier ggml du niveau, s’il est téléchargé.
    pub fn path(&self) -> Option<PathBuf> {
        self.installed().map(|installed| installed.dir.join(self.file()))
    }
}

/// Le modèle conseillé : Parakeet Ultra, rapide et léger (moins d’1 Go) sur tous les ordinateurs.
pub const RECOMMENDED: &str = "parakeet-ultra";
const RECOMMENDED_REASON: &str = crate::kernel::i18n::fr("Conseillé pour dicter en français.");

// ---------------------------------------------------------------------------------------------------------------
// Téléchargement
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Download {
    /// Niveau en cours, reçu, total.
    current: Option<(&'static str, u64, u64)>,
    /// Dernier échec : niveau et message.
    error: Option<(&'static str, String)>,
}

fn download_state() -> &'static Mutex<Download> {
    static STATE: OnceLock<Mutex<Download>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(Download::default()))
}

fn model_error(message: String) -> AppError {
    AppError::new(message)
}

/// État des niveaux pour Réglages. `current` : le niveau choisi (absent : un fichier ggml indiqué à la main).
pub fn status(current: Option<&str>, custom: &std::path::Path) -> Value {
    let download = download_state().lock().ok();
    let downloading = download.as_ref().and_then(|download| download.current);
    let error = download.as_ref().and_then(|download| download.error.clone());
    let levels: Vec<Value> = LEVELS
        .iter()
        .map(|level| {
            let installed = level.installed();
            json!({
                "id": level.id,
                "label": level.label,
                "repo": level.spec.repo,
                "file": level.file(),
                "bytes": level.bytes,
                "summary": level.summary,
                "installed": installed.is_some(),
                "revision": installed.map(|installed| short_revision(&installed.revision)),
            })
        })
        .collect();
    json!({
        "levels": levels,
        "current": current,
        "custom": (!custom.as_os_str().is_empty()).then(|| custom.to_string_lossy().into_owned()),
        "recommended": RECOMMENDED,
        "recommendedReason": RECOMMENDED_REASON,
        "downloading": downloading.map(|(level, received, total)| json!({ "level": level, "received": received, "total": total })),
        "error": error.map(|(level, message)| json!({ "level": level, "message": message })),
    })
}

/// Le niveau en cours de téléchargement, s’il y en a un.
pub fn downloading() -> Option<&'static str> {
    download_state().lock().ok().and_then(|download| download.current.map(|(level, _, _)| level))
}

/// Télécharge un niveau en arrière-plan ; `done` est appelé une fois le fichier en place. Un seul téléchargement à
/// la fois.
pub fn download<F, Fut>(state: Arc<AppState>, id: &str, done: F) -> AppResult<()>
where
    F: FnOnce(Arc<AppState>, &'static str) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    let level = find(id).ok_or_else(|| AppError::new(format!("Modèle de dictée inconnu : {id}.")))?;
    {
        let mut current = download_state().lock().map_err(|_| AppError::new("Téléchargement indisponible."))?;
        if let Some((other, _, _)) = current.current {
            return Err(AppError::new(format!("{other} est déjà en cours de téléchargement.")));
        }
        current.current = Some((level.id, 0, level.bytes));
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let notifier = state.clone();
        let notified = std::sync::atomic::AtomicU64::new(0);
        let result = state.port::<dyn LocalModels>().fetch(&level.spec, &state, level.bytes, &model_error, Box::new(move |received, total| {
            if let Ok(mut current) = download_state().lock() {
                current.current = Some((level.id, received, total));
            }
            if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 8 * 1024 * 1024 {
                notified.store(received, std::sync::atomic::Ordering::Relaxed);
                notifier.emit(EVENT, Value::Null);
            }
        }))
        .await;
        if let Ok(mut current) = download_state().lock() {
            current.current = None;
            current.error = result.as_ref().err().map(|error| (level.id, error.message.clone()));
        }
        if result.is_ok() {
            done(state.clone(), level.id).await;
        }
        state.emit(EVENT, Value::Null);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_model_has_its_own_file_and_the_advised_one_exists() {
        let mut ids: Vec<&str> = LEVELS.iter().map(|level| level.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), LEVELS.len());
        assert!(LEVELS.iter().all(|level| level.spec.files.len() == 1 && level.bytes > 0));
        assert!(find(RECOMMENDED).is_some());
        // Les niveaux de Whisper déjà choisis gardent leur fichier.
        assert_eq!(find("large-v3-turbo").unwrap().spec.repo, "ggerganov/whisper.cpp");
        assert_eq!(find("large-v3-turbo").unwrap().file(), "ggml-large-v3-turbo.bin");
        assert!(find("large-v2").is_none());
    }

    /// Chaque fichier existe chez Hugging Face, à la taille annoncée (réseau ; ignoré par défaut).
    #[tokio::test]
    #[ignore]
    async fn the_files_are_on_hugging_face() {
        for level in &LEVELS {
            let url = format!("https://huggingface.co/api/models/{}/tree/main", level.spec.repo);
            let files: Value = reqwest::get(url).await.unwrap().json().await.unwrap();
            let file = files.as_array().unwrap().iter().find(|file| file["path"] == level.file());
            assert_eq!(file.and_then(|file| file["size"].as_u64()), Some(level.bytes), "{}", level.id);
        }
    }

    /// Un niveau téléchargé à une révision reste reconnu quand un autre avance `refs/main`.
    #[test]
    fn each_level_is_found_in_its_own_revision() {
        let hub = tempfile::tempdir().unwrap();
        let tiny = find("tiny").unwrap();
        let small = find("small").unwrap();
        let put = |level: &Level, revision: &str| {
            let dir = level.spec.snapshot_dir(hub.path(), revision);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(level.file()), "ggml").unwrap();
        };
        assert_eq!(tiny.installed_in(hub.path()), None);
        put(tiny, "ancienne");
        put(small, "nouvelle");
        let refs = tiny.spec.snapshot_dir(hub.path(), "x").parent().unwrap().parent().unwrap().join("refs");
        std::fs::create_dir_all(&refs).unwrap();
        std::fs::write(refs.join("main"), "nouvelle").unwrap();
        assert_eq!(small.installed_in(hub.path()).unwrap().revision, "nouvelle");
        let found = tiny.installed_in(hub.path()).unwrap();
        assert_eq!(found.revision, "ancienne");
        assert!(found.dir.join("ggml-tiny.bin").is_file());
        assert_eq!(find("medium").unwrap().installed_in(hub.path()), None);
        assert!(!Path::new(&found.dir).ends_with("nouvelle"));
    }
}
