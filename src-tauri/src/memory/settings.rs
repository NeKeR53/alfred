//! Réglages de la mémoire : un interrupteur global, un réglage par module (hérite, toujours, jamais), une pause qui
//! coupe tout, le dossier et la durée de conservation des textes bruts. Rangés dans la base d’Alfred (`memory.settings`),
//! comme les autres préférences du poste. Rien de rangé : la mémoire est activée partout (AP-131).

use super::adapters::documents;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

const SETTING: &str = "memory.settings";
/// Version des réglages. 1 : la mémoire est activée d’office (AP-131). Des réglages plus anciens se reprennent une fois.
const REVISION: u32 = 1;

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
    /// Valeur d’un module sans réglage à lui, installé plus tard compris. Activée d’office (AP-131). Sans `general`,
    /// c’est aussi l’interrupteur global.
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
    /// Les services d’IA en ligne réglés dans Alfred servent-ils à la mémoire ? Faux d’office : la mémoire activée sans
    /// l’avoir demandé n’appelle aucun service payant. Vrai dès que l’utilisateur choisit le modèle qui range.
    pub online: bool,
    /// L’utilisateur sait que la mémoire est activée : le message est passé, ou il l’a réglée lui-même.
    pub announced: bool,
    /// Absente des réglages d’avant AP-131 : 0, et pas la valeur d’office.
    #[serde(default)]
    pub revision: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            general: None,
            paused: false,
            folder: None,
            modules: BTreeMap::new(),
            kept: BTreeSet::new(),
            files: BTreeSet::new(),
            raw_days: DEFAULT_RAW_DAYS,
            online: false,
            announced: false,
            revision: REVISION,
        }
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
    pub(super) fn set_noted(&mut self, module: &str, noted: bool) {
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

/// Reprise des réglages d’avant AP-131 : la valeur commune passe à « noté ». La mémoire qui marchait marche toujours, et
/// un module sans choix à lui la suit. Celle qui ne notait rien reste coupée : rien ne distingue une coupure d’un autre
/// réglage (dossier, durée). La pause et les « jamais » ne bougent pas.
fn upgraded(old: Settings) -> Settings {
    if old.revision >= REVISION {
        return old;
    }
    let general = old.general();
    let noting = general && old.notes_something();
    Settings {
        // Coupée, ou déjà notée partout : rien de neuf à dire.
        announced: !general || old.enabled,
        // Le modèle qui rangeait déjà continue.
        online: noting,
        general: Some(general),
        enabled: true,
        revision: REVISION,
        ..old
    }
}

/// Réglages illisibles : la mémoire reste coupée, car l’utilisateur l’avait peut-être coupée.
fn closed() -> Settings {
    Settings { general: Some(false), announced: true, ..Default::default() }
}

fn stored(db: &crate::kernel::Base) -> AppResult<Settings> {
    // Lus, les réglages d’avant passent par la reprise ([`upgraded`]).
    let kept = crate::kernel::app_db::get_typed_or(db, SETTING, || Some(closed()))?;
    Ok(kept.map(upgraded).unwrap_or_default())
}

pub fn load(state: &AppState) -> AppResult<Settings> {
    let db = state.app_db()?;
    stored(&db)
}

pub(super) fn folder_of(state: &AppState) -> AppResult<(Settings, PathBuf)> {
    let settings = load(state)?;
    let folder = self::folder(state, &settings);
    Ok((settings, folder))
}

/// Pourquoi une source n’est pas notée.
pub(super) fn why_not(settings: &Settings) -> &'static str {
    if settings.paused {
        "La mémoire est en pause."
    } else if !settings.general() {
        "La mémoire est coupée."
    } else {
        "La mémoire est coupée pour cette source."
    }
}

/// Où l’utilisateur la rallume.
pub(super) fn where_to_turn_on(settings: &Settings) -> &'static str {
    if settings.paused { "Réglages › Mémoire, « Reprendre »" } else { "Réglages › Mémoire" }
}

/// Rien n’est noté : la réponse dit pourquoi, et à l’agent quoi dire. Jamais une erreur.
pub(super) fn not_saved(settings: &Settings) -> Value {
    json!({
        "saved": false,
        "reason": why_not(settings),
        "hint": format!("Rien n’est noté. Dis-le à l’utilisateur en une phrase, et où l’activer : {}. Ne lui dis pas que c’est noté.", where_to_turn_on(settings)),
    })
}

#[cfg(test)]
pub fn save(state: &AppState, settings: &Settings) -> AppResult<()> {
    let db = state.app_db()?;
    crate::kernel::app_db::set_setting(&db, SETTING, &serde_json::to_value(settings)?)
}

/// Change les réglages rangés, sans qu’un autre changement se glisse entre la lecture et l’écriture. Rend les réglages
/// d’avant et d’après.
pub fn change(state: &AppState, work: impl FnOnce(&mut Settings) -> AppResult<()>) -> AppResult<(Settings, Settings)> {
    let db = state.app_db()?;
    let before = stored(&db)?;
    let mut after = before.clone();
    work(&mut after)?;
    crate::kernel::app_db::set_setting(&db, SETTING, &serde_json::to_value(&after)?)?;
    Ok((before, after))
}

/// Écrit la reprise au démarrage ([`upgraded`]) : elle vaut dès la première lecture, et une seule fois. `true` : des
/// réglages d’avant ont été repris.
pub fn upgrade(state: &AppState) -> AppResult<bool> {
    let stored = {
        let db = state.app_db()?;
        crate::kernel::app_db::get_setting(&db, SETTING)?
    };
    let old = stored.and_then(|value| serde_json::from_value::<Settings>(value).ok()).is_some_and(|settings| settings.revision < REVISION);
    if old {
        change(state, |_| Ok(()))?;
    }
    Ok(old)
}

/// L’utilisateur a choisi le modèle qui range : les services en ligne réglés dans Alfred servent à la mémoire.
pub fn allow_online(state: &AppState) -> AppResult<()> {
    change(state, |settings| {
        settings.online = true;
        Ok(())
    })?;
    Ok(())
}

/// Dossier par défaut : `Documents/Alfred/Memoire` dans le dossier de l’utilisateur ; à défaut, à côté des données
/// d’Alfred. À côté des données aussi pour un essai ou une copie : la mémoire est activée d’office, et seul le vrai
/// Alfred, reconnu au nom du dossier de ses données, écrit dans les documents de l’utilisateur.
pub fn default_folder(state: &AppState) -> PathBuf {
    let real = !cfg!(test) && is_real_data_dir(&state.data_dir);
    match crate::kernel::layout::home_dir().filter(|_| real) {
        Some(home) if documents::is_folder(&home) => home.join("Documents").join("Alfred").join("Memoire"),
        _ => state.data_dir.join("Memoire"),
    }
}

fn is_real_data_dir(data_dir: &Path) -> bool {
    data_dir.file_name().is_some_and(|name| name == crate::accounts::api::SERVICE)
}

pub fn folder(state: &AppState, settings: &Settings) -> PathBuf {
    settings.folder.as_deref().filter(|path| !path.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| default_folder(state))
}

/// Applique les champs présents de `patch` (`general`, `enabled`, `paused`, `folder`, `rawDays`, `module` + `noted`,
/// `mode` ou `files`, `announced`). `enabled` seul est l’interrupteur unique d’avant : il redevient aussi l’interrupteur
/// général. Qui règle ce qui est noté sait que la mémoire marche : le message d’activation n’a plus à passer.
pub fn apply(settings: &mut Settings, patch: &Value) -> AppResult<()> {
    settings.announced |= ["announced", "enabled", "general", "paused", "noted", "mode"].iter().any(|key| patch.get(key).is_some());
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
            if !Path::new(path).is_absolute() {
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

    /// Réglages tels qu’une version d’avant AP-131 les a rangés.
    fn store_old(state: &AppState, old: Value) {
        let db = state.app_db.lock().unwrap();
        crate::kernel::app_db::set_setting(&db, SETTING, &old).unwrap();
    }

    #[test]
    fn a_new_installation_notes_everything_later_modules_included() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        assert!(!upgrade(&state).unwrap(), "rien de rangé : rien à reprendre");
        let settings = load(&state).unwrap();
        assert!(settings.active("reunions") && settings.active("agent") && settings.active("agent:cree-demain"));
        assert!(!settings.announced && !settings.online && settings.files.is_empty());
        // Coupée ensuite : elle le reste, démarrage après démarrage.
        for patch in [json!({ "general": false }), json!({ "general": true, "paused": true }), json!({ "paused": false, "enabled": false })] {
            change(&state, |settings| apply(settings, &patch)).unwrap();
            let cut = load(&state).unwrap();
            for _ in 0..2 {
                assert!(!upgrade(&state).unwrap());
                assert_eq!(load(&state).unwrap(), cut);
                assert!(!cut.active("reunions") && !cut.any_active(), "{patch}");
            }
        }
    }

    /// Chaque réglage d’avant : ce qui marchait marche, ce qui était coupé le reste, et le reste suit la valeur commune.
    #[test]
    fn the_upgrade_turns_memory_on_and_respects_every_cut() {
        // (réglages d’avant, « a » noté, « b » noté, module ajouté plus tard noté, message à montrer)
        let cases = [
            // Des sources en « toujours » : la valeur commune suit (13 sources chez Alexandre).
            (json!({ "enabled": false, "modules": { "a": "toujours" } }), true, true, true, true),
            // La première reprise est déjà passée : même suite.
            (json!({ "enabled": false, "general": true, "modules": { "a": "toujours", "b": "jamais" } }), true, false, true, true),
            (json!({ "enabled": false, "general": true, "modules": { "a": "toujours" } }), true, true, true, true),
            // Déjà activée partout : rien ne change, rien à dire.
            (json!({ "enabled": true, "modules": { "b": "jamais" } }), true, false, true, false),
            // Coupée par l’utilisateur.
            (json!({ "enabled": true, "general": false }), false, false, false, false),
            (json!({ "enabled": false, "general": false, "modules": { "a": "toujours" } }), false, false, false, false),
            // Rangée, mais rien n’était noté : ambigu, elle reste coupée.
            (json!({ "enabled": false }), false, false, false, false),
            (json!({ "enabled": false, "folder": "/tmp/x", "rawDays": 30, "files": ["a"] }), false, false, false, false),
            (json!({ "enabled": false, "modules": { "b": "jamais" } }), false, false, false, false),
        ];
        for (old, a, b, later, told) in cases {
            for paused in [false, true] {
                let (state, _dir) = crate::accounts::clients::testing::test_state();
                let mut old = old.clone();
                old["paused"] = json!(paused);
                store_old(&state, old.clone());
                // Avant même l’écriture de la reprise, la première lecture répond juste.
                let first = load(&state).unwrap();
                assert!(upgrade(&state).unwrap(), "{old}");
                let after = load(&state).unwrap();
                assert_eq!(first, after);
                for (module, expected) in [("a", a), ("b", b), ("installe-apres", later)] {
                    assert_eq!(after.active(module), expected && !paused, "{old} : {module}");
                }
                assert_eq!((after.paused, after.enabled, !after.announced), (paused, true, told), "{old}");
                assert_eq!(serde_json::to_value(&after.modules).unwrap(), old.get("modules").cloned().unwrap_or(json!({})), "aucun choix par module ne bouge");
                // Une seule fois : coupée ensuite, elle le reste.
                assert!(!upgrade(&state).unwrap());
                change(&state, |settings| apply(settings, &json!({ "enabled": false }))).unwrap();
                assert!(!upgrade(&state).unwrap() && !load(&state).unwrap().enabled, "{old}");
            }
        }
    }

    /// Le modèle qui rangeait déjà continue ; une mémoire activée d’office n’appelle aucun service en ligne.
    #[test]
    fn online_services_wait_for_the_user_unless_they_already_worked() {
        for (old, online) in [(json!({ "enabled": true }), true), (json!({ "enabled": false, "modules": { "a": "toujours" } }), true), (json!({ "enabled": false }), false)] {
            let (state, _dir) = crate::accounts::clients::testing::test_state();
            store_old(&state, old);
            assert_eq!(load(&state).unwrap().online, online);
            allow_online(&state).unwrap();
            assert!(load(&state).unwrap().online);
        }
    }

    #[test]
    fn unreadable_settings_keep_memory_off_until_the_user_turns_it_on() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        store_old(&state, json!({ "enabled": "peut-être" }));
        assert!(!load(&state).unwrap().any_active() && !upgrade(&state).unwrap());
        change(&state, |settings| apply(settings, &json!({ "general": true }))).unwrap();
        assert!(load(&state).unwrap().active("reunions"));
        let copy = crate::kernel::app_db::get_setting(&state.app_db.lock().unwrap(), &format!("{SETTING}.illisible")).unwrap();
        assert_eq!(copy, Some(json!({ "enabled": "peut-être" })));
    }

    /// Un essai, une copie : leur mémoire reste à côté de leurs données.
    #[test]
    fn only_the_real_alfred_writes_in_the_documents_of_the_user() {
        assert!(is_real_data_dir(Path::new("/Users/lea/Library/Application Support/app.alfred.desktop")));
        assert!(!is_real_data_dir(Path::new("/tmp/essai/data")) && !is_real_data_dir(Path::new("/tmp/app.alfred.desktop-copie")));
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        assert!(default_folder(&state).starts_with(&state.data_dir));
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
        // Rien n’était noté : la remettre en marche note tout.
        let mut fresh = with(false, &[]);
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
