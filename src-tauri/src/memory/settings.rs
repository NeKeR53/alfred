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
    /// Valeur d’un module sans réglage à lui, installé plus tard compris. Désactivée par défaut : rien n’est écrit tant
    /// que l’utilisateur ne l’a pas demandé. Sans `general`, c’est aussi l’interrupteur global.
    pub enabled: bool,
    /// Interrupteur général, séparé de `enabled` : éteint, il coupe aussi les modules en « toujours ». Absent (version
    /// d’avant, écran d’avant) : la mémoire marche dès qu’un module au moins est noté.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub general: Option<bool>,
    /// « Pause mémoire » : coupe tout, quels que soient les autres réglages.
    pub paused: bool,
    /// Dossier choisi par l’utilisateur ; absent, le dossier par défaut (`default_folder`).
    pub folder: Option<String>,
    /// Réglage par module ; un module absent hérite.
    pub modules: BTreeMap<String, ModuleMode>,
    /// Modules « jamais » dont le passé reste : l’interrupteur « noté » éteint, qui n’efface rien. Un « jamais » d’avant
    /// n’y est pas : ses notes passées restent hors des synthèses.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub kept: BTreeSet<String>,
    /// Modules dont l’utilisateur a activé « Envoyer dans la mémoire » : eux seuls y déposent des fichiers
    /// (`memory.addFile`), et seulement si la mémoire est active pour eux.
    pub files: BTreeSet<String>,
    /// Jours de conservation des textes bruts.
    pub raw_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, general: None, paused: false, folder: None, modules: BTreeMap::new(), kept: BTreeSet::new(), files: BTreeSet::new(), raw_days: DEFAULT_RAW_DAYS }
    }
}

impl Settings {
    pub fn mode(&self, module: &str) -> ModuleMode {
        self.modules.get(module).copied().unwrap_or_default()
    }

    /// La mémoire marche-t-elle, la pause mise à part ?
    pub fn general(&self) -> bool {
        self.general.unwrap_or_else(|| self.notes_something())
    }

    fn notes_something(&self) -> bool {
        self.enabled || self.modules.values().any(|mode| *mode == ModuleMode::Always)
    }

    /// Règle de résolution : la pause et l’interrupteur général coupent tout ; sinon le module est noté ou pas.
    pub fn active(&self, module: &str) -> bool {
        !self.paused && self.general() && self.noted(module)
    }

    /// Ce module est-il noté quand la mémoire marche ? Son réglage gagne s’il est « toujours » ou « jamais » ; sinon la
    /// valeur commune.
    pub fn noted(&self, module: &str) -> bool {
        match self.mode(module) {
            ModuleMode::Always => true,
            ModuleMode::Never => false,
            ModuleMode::Inherit => self.enabled,
        }
    }

    /// Ce que ce module a déjà noté reste-t-il hors des synthèses ? Seulement un « jamais » d’avant l’interrupteur
    /// « noté ».
    pub fn past_excluded(&self, module: &str) -> bool {
        self.mode(module) == ModuleMode::Never && !self.kept.contains(module)
    }

    /// Interrupteur d’un module : noté ou pas à partir de maintenant. Éteint, ce qui est déjà noté reste ; seul
    /// « Oublier » efface. Un « jamais » d’avant garde son état.
    fn set_noted(&mut self, module: &str, noted: bool) {
        if noted {
            self.kept.remove(module);
            if self.enabled {
                self.modules.remove(module);
            } else {
                self.modules.insert(module.to_string(), ModuleMode::Always);
            }
        } else if self.modules.insert(module.to_string(), ModuleMode::Never) != Some(ModuleMode::Never) {
            self.kept.insert(module.to_string());
        }
    }

    /// La mémoire écrit-elle pour au moins une source ?
    pub fn any_active(&self) -> bool {
        !self.paused && self.general() && self.notes_something()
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

/// Reprise des réglages d’avant : mémoire coupée, mais un module en « toujours » — l’interrupteur général s’écrit
/// allumé, et les autres modules restent non notés (`enabled` faux). Rien d’autre à écrire : chaque module garde son
/// comportement. Les autres ne passent pas en « jamais » : ce réglage efface aussi leurs synthèses passées. Sans effet
/// une seconde fois.
pub fn upgrade(state: &AppState) -> AppResult<bool> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    let Some(mut settings) = crate::app_db::get_setting(&db, SETTING)?.and_then(|value| serde_json::from_value::<Settings>(value).ok()) else {
        return Ok(false);
    };
    if settings.general.is_some() || settings.enabled || !settings.general() {
        return Ok(false);
    }
    settings.general = Some(true);
    crate::app_db::set_setting(&db, SETTING, &serde_json::to_value(settings)?)?;
    Ok(true)
}

/// Dossier par défaut : `Documents/Alfred/Memoire` dans le dossier de l’utilisateur ; à défaut, à côté des données
/// d’Alfred.
pub fn default_folder(state: &AppState) -> PathBuf {
    // Un test ne lit jamais la vraie mémoire du poste.
    match crate::dispatch::home_dir().filter(|_| !cfg!(test)) {
        Some(home) if home.is_dir() => home.join("Documents").join("Alfred").join("Memoire"),
        _ => state.data_dir.join("Memoire"),
    }
}

pub fn folder(state: &AppState, settings: &Settings) -> PathBuf {
    settings.folder.as_deref().filter(|path| !path.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| default_folder(state))
}

/// Applique les champs présents de `patch` (`general`, `enabled`, `paused`, `folder`, `rawDays`, `module` + `noted`,
/// `mode` ou `files`). `enabled` seul est l’interrupteur unique d’avant : il redevient aussi l’interrupteur général.
pub fn apply(settings: &mut Settings, patch: &Value) -> AppResult<()> {
    if let Some(enabled) = patch.get("enabled").and_then(Value::as_bool) {
        settings.enabled = enabled;
        settings.general = None;
    }
    if let Some(general) = patch.get("general").and_then(Value::as_bool) {
        // Allumée pour la première fois : tous les modules sont notés, sinon rien ne le serait.
        if general && settings.general.is_none() && !settings.notes_something() {
            settings.enabled = true;
        }
        settings.general = Some(general);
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
    let noted = patch.get("noted").and_then(Value::as_bool);
    if let (Some(module), Some(noted)) = (module, noted) {
        settings.set_noted(module, noted);
    }
    if let Some(module) = module.filter(|_| (files.is_none() && noted.is_none()) || patch.get("mode").is_some()) {
        let mode: ModuleMode = serde_json::from_value(patch.get("mode").cloned().unwrap_or(Value::Null))
            .map_err(|_| AppError::new("Réglage de module inconnu : « herite », « toujours » ou « jamais »."))?;
        settings.kept.remove(module);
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

    /// Reprise : chaque combinaison garde le comportement de chaque module, présent ou installé plus tard, et deux
    /// démarrages valent un seul.
    #[test]
    fn the_upgrade_keeps_the_behaviour_of_every_module() {
        let mut general_on = 0;
        for enabled in [false, true] {
            for paused in [false, true] {
                for modules in [&[][..], &[("a", ModuleMode::Always)], &[("b", ModuleMode::Never)], &[("a", ModuleMode::Always), ("b", ModuleMode::Never)]] {
                    let (state, _dir) = crate::clients::testing::test_state();
                    let before = Settings { paused, ..with(enabled, modules) };
                    save(&state, &before).unwrap();
                    let expected = |module: &str| {
                        !paused && match before.mode(module) {
                            ModuleMode::Always => true,
                            ModuleMode::Never => false,
                            ModuleMode::Inherit => enabled,
                        }
                    };
                    let written = upgrade(&state).unwrap();
                    general_on += u32::from(written);
                    assert_eq!(written, !enabled && before.modules.values().any(|mode| *mode == ModuleMode::Always));
                    let after = load(&state).unwrap();
                    for module in ["a", "b", "installe-apres"] {
                        assert_eq!(after.active(module), expected(module), "{before:?} : {module}");
                    }
                    // Le réglage d’un module ne change pas : aucune synthèse passée n’est effacée.
                    assert_eq!((&after.modules, after.enabled), (&before.modules, before.enabled));
                    assert!(!upgrade(&state).unwrap());
                    assert_eq!(load(&state).unwrap(), after);
                }
            }
        }
        assert_eq!(general_on, 4);
    }

    #[test]
    fn the_general_switch_cuts_every_module_and_gives_them_back() {
        let mut settings = with(false, &[("reunions", ModuleMode::Always)]);
        apply(&mut settings, &json!({ "general": false })).unwrap();
        assert!(!settings.active("reunions") && !settings.any_active() && settings.noted("reunions"));
        apply(&mut settings, &json!({ "general": true })).unwrap();
        assert!(settings.active("reunions") && !settings.active("ocr"));
        // L’interrupteur de l’écran d’aujourd’hui garde son sens.
        apply(&mut settings, &json!({ "general": false })).unwrap();
        apply(&mut settings, &json!({ "enabled": true })).unwrap();
        assert!(settings.active("ocr") && settings.general.is_none());
        // Première mise en marche : tout est noté.
        let mut fresh = Settings::default();
        apply(&mut fresh, &json!({ "general": true })).unwrap();
        assert!(fresh.active("ocr"));
    }

    /// « Noté » par module : éteint, le passé reste ; un « jamais » d’avant garde son état ; rallumé, le module note.
    #[test]
    fn the_switch_of_a_module_never_excludes_its_past() {
        for enabled in [false, true] {
            let mut settings = Settings { general: Some(true), ..with(enabled, &[("ancien", ModuleMode::Never)]) };
            for module in ["reunions", "ancien"] {
                apply(&mut settings, &json!({ "module": module, "noted": false })).unwrap();
                assert!(!settings.active(module));
            }
            assert!(!settings.past_excluded("reunions") && settings.past_excluded("ancien"));
            for module in ["reunions", "ancien"] {
                apply(&mut settings, &json!({ "module": module, "noted": true })).unwrap();
                assert!(settings.active(module) && !settings.past_excluded(module));
                apply(&mut settings, &json!({ "module": module, "noted": false })).unwrap();
                assert!(!settings.active(module) && !settings.past_excluded(module));
            }
            assert_eq!(settings.noted("installe-apres"), enabled);
        }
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
