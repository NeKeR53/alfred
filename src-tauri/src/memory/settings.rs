//! Réglages de la mémoire : un interrupteur global, un réglage par module (hérite, toujours, jamais), une pause qui
//! coupe tout, le dossier et la durée de conservation des textes bruts. Rangés dans la base d’Alfred (`memory.settings`),
//! comme les autres préférences du poste.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::state::AppState;

const SETTING: &str = "memory.settings";

/// Conservation des textes bruts (transcriptions, textes lus par l’OCR) par défaut, en jours.
pub const DEFAULT_RAW_DAYS: u32 = 90;

/// Réglage d’un module.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ModuleMode {
    /// Suit l’interrupteur global (défaut).
    #[default]
    #[serde(rename = "herite")]
    Inherit,
    /// Mémorisé même quand la mémoire globale est désactivée.
    #[serde(rename = "toujours")]
    Always,
    /// Jamais mémorisé, même quand la mémoire globale est activée.
    #[serde(rename = "jamais")]
    Never,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Interrupteur global. Désactivée par défaut : rien n’est écrit tant que l’utilisateur ne l’a pas demandé.
    pub enabled: bool,
    /// « Pause mémoire » : coupe tout, quels que soient les autres réglages.
    pub paused: bool,
    /// Dossier choisi par l’utilisateur ; absent, le dossier par défaut (`default_folder`).
    pub folder: Option<String>,
    /// Réglage par module ; un module absent hérite.
    pub modules: BTreeMap<String, ModuleMode>,
    /// Modules dont l’utilisateur a activé « Envoyer dans la mémoire » : eux seuls y déposent des fichiers
    /// (`memory.addFile`), et seulement si la mémoire est active pour eux.
    pub files: BTreeSet<String>,
    /// Jours de conservation des textes bruts.
    pub raw_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, paused: false, folder: None, modules: BTreeMap::new(), files: BTreeSet::new(), raw_days: DEFAULT_RAW_DAYS }
    }
}

impl Settings {
    pub fn mode(&self, module: &str) -> ModuleMode {
        self.modules.get(module).copied().unwrap_or_default()
    }

    /// Règle de résolution : la pause coupe tout ; sinon le réglage du module gagne s’il est « toujours » ou
    /// « jamais » ; sinon l’interrupteur global.
    pub fn active(&self, module: &str) -> bool {
        if self.paused {
            return false;
        }
        match self.mode(module) {
            ModuleMode::Always => true,
            ModuleMode::Never => false,
            ModuleMode::Inherit => self.enabled,
        }
    }

    /// La mémoire écrit-elle pour au moins une source ?
    pub fn any_active(&self) -> bool {
        !self.paused && (self.enabled || self.modules.values().any(|mode| *mode == ModuleMode::Always))
    }

    pub fn raw_days(&self) -> u32 {
        if self.raw_days == 0 { DEFAULT_RAW_DAYS } else { self.raw_days }
    }
}

pub fn load(state: &AppState) -> AppResult<Settings> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    Ok(crate::app_db::get_setting(&db, SETTING)?.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default())
}

pub fn save(state: &AppState, settings: &Settings) -> AppResult<()> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    crate::app_db::set_setting(&db, SETTING, &serde_json::to_value(settings)?)
}

/// Dossier par défaut : `Documents/Alfred/Memoire` dans le dossier de l’utilisateur ; à défaut, à côté des données
/// d’Alfred.
pub fn default_folder(state: &AppState) -> PathBuf {
    match crate::dispatch::home_dir() {
        Some(home) if home.is_dir() => home.join("Documents").join("Alfred").join("Memoire"),
        _ => state.data_dir.join("Memoire"),
    }
}

pub fn folder(state: &AppState, settings: &Settings) -> PathBuf {
    settings.folder.as_deref().filter(|path| !path.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| default_folder(state))
}

/// Applique les champs présents de `patch` (`enabled`, `paused`, `folder`, `rawDays`, `module` + `mode` ou `files`).
pub fn apply(settings: &mut Settings, patch: &Value) -> AppResult<()> {
    if let Some(enabled) = patch.get("enabled").and_then(Value::as_bool) {
        settings.enabled = enabled;
    }
    if let Some(paused) = patch.get("paused").and_then(Value::as_bool) {
        settings.paused = paused;
    }
    if let Some(folder) = patch.get("folder") {
        settings.folder = folder.as_str().map(str::trim).filter(|path| !path.is_empty()).map(str::to_string);
        if let Some(path) = &settings.folder {
            if !std::path::Path::new(path).is_absolute() {
                return Err(AppError::new("Choisissez un dossier complet pour la mémoire."));
            }
        }
    }
    if let Some(days) = patch.get("rawDays").and_then(Value::as_u64) {
        if !(1..=3650).contains(&days) {
            return Err(AppError::new("La conservation des textes bruts va de 1 à 3 650 jours."));
        }
        settings.raw_days = days as u32;
    }
    let module = patch.get("module").and_then(Value::as_str);
    let files = patch.get("files").and_then(Value::as_bool);
    if let (Some(module), Some(files)) = (module, files) {
        if files {
            settings.files.insert(module.to_string());
        } else {
            settings.files.remove(module);
        }
    }
    if let Some(module) = module.filter(|_| files.is_none() || patch.get("mode").is_some()) {
        let mode: ModuleMode = serde_json::from_value(patch.get("mode").cloned().unwrap_or(Value::Null))
            .map_err(|_| AppError::new("Réglage de module inconnu : « herite », « toujours » ou « jamais »."))?;
        if mode == ModuleMode::Inherit {
            settings.modules.remove(module);
        } else {
            settings.modules.insert(module.to_string(), mode);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn with(enabled: bool, modules: &[(&str, ModuleMode)]) -> Settings {
        Settings {
            enabled,
            modules: modules.iter().map(|(id, mode)| (id.to_string(), *mode)).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_four_scenarios_of_the_plan() {
        // Pas de mémoire du tout.
        let none = with(false, &[]);
        assert!(!none.active("reunions") && !none.any_active());
        // Mémoire partout.
        let all = with(true, &[]);
        assert!(all.active("reunions") && all.active("ocr"));
        // Quelques modules seulement.
        let some = with(false, &[("reunions", ModuleMode::Always)]);
        assert!(some.active("reunions") && !some.active("ocr") && some.any_active());
        // Partout sauf un module.
        let except = with(true, &[("finances", ModuleMode::Never)]);
        assert!(except.active("reunions") && !except.active("finances"));
    }

    #[test]
    fn pause_wins_over_everything() {
        let mut settings = with(true, &[("reunions", ModuleMode::Always)]);
        settings.paused = true;
        assert!(!settings.active("reunions") && !settings.active("ocr") && !settings.any_active());
    }

    #[test]
    fn a_patch_sets_and_resets_a_module() {
        let mut settings = Settings::default();
        apply(&mut settings, &json!({ "enabled": true, "module": "finances", "mode": "jamais" })).unwrap();
        assert!(settings.enabled);
        assert_eq!(settings.mode("finances"), ModuleMode::Never);
        apply(&mut settings, &json!({ "module": "finances", "mode": "herite" })).unwrap();
        assert!(settings.modules.is_empty());
        assert!(apply(&mut settings, &json!({ "module": "x", "mode": "peut-etre" })).is_err());
        assert!(apply(&mut settings, &json!({ "folder": "relatif/dossier" })).is_err());
        assert!(apply(&mut settings, &json!({ "rawDays": 0 })).is_err());
        assert_eq!(settings.raw_days(), DEFAULT_RAW_DAYS);
    }

    #[test]
    fn sending_files_is_off_until_the_user_turns_it_on_for_a_module() {
        // Des réglages d’avant ce champ se lisent : aucun module n’envoie rien.
        let mut settings: Settings = serde_json::from_value(json!({ "enabled": true, "modules": { "vocal": "toujours" } })).unwrap();
        assert!(settings.files.is_empty());
        apply(&mut settings, &json!({ "module": "vocal", "files": true })).unwrap();
        assert!(settings.files.contains("vocal") && !settings.files.contains("reunions"));
        // Le réglage « toujours / jamais » du module ne bouge pas.
        assert_eq!(settings.mode("vocal"), ModuleMode::Always);
        apply(&mut settings, &json!({ "module": "vocal", "files": false })).unwrap();
        assert!(settings.files.is_empty());
    }
}
