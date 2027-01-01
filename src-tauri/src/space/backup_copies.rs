//! Les copies de l’espace : la base et les fichiers des modules. Ce qu’elles contiennent, comment elles se font, se
//! gardent et s’effacent. Les remettre en place est plus haut (`backups.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::adapters::backups_files as disk;
use super::adapters::backups_store as store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::{owned_tables, table_prefix, FILES_DIR};
use crate::kernel::state::AppState;
use crate::space::{Space, LOCAL_DIR};

const BACKUPS_DIR: &str = "backups";
const META_FILE: &str = "backup.json";
pub(super) const SETTINGS_FILE: &str = "backups.json";
const DEFAULT_KEEP: usize = 14;
/// Copies automatiques autres que quotidiennes (avant migration, restauration, import) gardées.
const KEEP_OTHERS: usize = 10;
/// Deux migrations à moins de ce délai partagent la même copie : la base n’a guère changé entre-temps.
const MIGRATION_GRACE: Duration = Duration::from_secs(60);


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Quotidienne,
    Migration,
    Manuelle,
    Restauration,
    Import,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Reason::Quotidienne => "quotidienne",
            Reason::Migration => "migration",
            Reason::Manuelle => "manuelle",
            Reason::Restauration => "restauration",
            Reason::Import => "import",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleSummary {
    pub id: String,
    pub tables: usize,
    pub rows: i64,
    pub files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    /// Nom du dossier de la copie.
    pub id: String,
    pub created_at: String,
    pub reason: Reason,
    /// Précision : le module dont la migration a déclenché la copie, par exemple.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub size: u64,
    pub modules: Vec<ModuleSummary>,
    /// Échec de la copie vers le dossier choisi par l’utilisateur (la copie locale, elle, existe).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Copies quotidiennes gardées.
    pub keep: usize,
    /// Dossier où chaque copie est aussi recopiée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy_dir: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { keep: DEFAULT_KEEP, copy_dir: None }
    }
}

pub(super) fn local(space: &Space) -> PathBuf {
    space.root.join(LOCAL_DIR)
}

pub(super) fn backups_dir(space: &Space) -> PathBuf {
    local(space).join(BACKUPS_DIR)
}

/// Réglages des sauvegardes : absents, ceux par défaut. Abîmés : une erreur, car les réglages par défaut feraient
/// élaguer des sauvegardes que l’utilisateur garde, puis écraseraient les siens.
pub fn read_settings(space: &Space) -> AppResult<Settings> {
    let path = local(space).join(SETTINGS_FILE);
    match disk::text_if_present(&path)? {
        None => Ok(Settings::default()),
        Some(text) => serde_json::from_str(&text)
            .map_err(|error| AppError::new(format!("Les réglages des sauvegardes sont abîmés ({}) : {error}", path.display()))),
    }
}

pub fn write_settings(space: &Space, settings: &Settings) -> AppResult<()> {
    if settings.keep == 0 || settings.keep > 365 {
        return Err(AppError::new("Le nombre de sauvegardes gardées va de 1 à 365."));
    }
    if let Some(dir) = &settings.copy_dir {
        if !disk::is_folder(Path::new(dir)) {
            return Err(AppError::new(format!("Le dossier « {dir} » n’existe pas.")));
        }
    }
    disk::store_settings(&local(space), SETTINGS_FILE, &serde_json::to_string_pretty(settings)?)?;
    Ok(())
}

/// Ce que contient la base pour chaque module de l’espace : nombre de tables, de lignes et de fichiers.
fn summarize(db: &store::Db, space: &Space, schema: &str, files: &Path) -> AppResult<Vec<ModuleSummary>> {
    let mut summaries = Vec::new();
    for module in space.module_ids() {
        let tables = tables_in(db, space, &module, schema)?;
        let mut rows = 0;
        for table in &tables {
            rows += store::count_rows(db, schema, table).unwrap_or_default();
        }
        let file_count = disk::count_folders(&files.join(&module));
        if !tables.is_empty() || file_count > 0 {
            summaries.push(ModuleSummary { id: module, tables: tables.len(), rows, files: file_count });
        }
    }
    Ok(summaries)
}

/// Tables d’un module dans la base `schema` (« main », ou une copie attachée).
pub(super) fn tables_in(db: &store::Db, space: &Space, module: &str, schema: &str) -> AppResult<Vec<String>> {
    if schema == "main" {
        return owned_tables(db, space, module);
    }
    let own = table_prefix(module);
    let longer: Vec<String> =
        space.module_ids().iter().map(|id| table_prefix(id)).filter(|prefix| prefix.len() > own.len()).collect();
    let tables = store::tables_of(db, schema)?;
    Ok(tables
        .into_iter()
        .filter(|table| {
            table.starts_with(&own) && !longer.iter().any(|other| other.starts_with(&own) && table.starts_with(other.as_str()))
        })
        .collect())
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// Fait une copie de la base et des fichiers des modules.
pub fn create(space: &Space, reason: Reason, note: Option<&str>) -> AppResult<BackupInfo> {
    let root = backups_dir(space);
    disk::make_folder(&root)?;
    let base = format!("{}-{}", stamp(), reason.as_str());
    let mut id = base.clone();
    let mut suffix = 2;
    while disk::taken(&root.join(&id)) {
        id = format!("{base}-{suffix}");
        suffix += 1;
    }
    let dir = root.join(&id);
    disk::make_folder(&dir)?;
    let result: AppResult<BackupInfo> = (|| {
        let db = space.open_database()?;
        // `VACUUM INTO` écrit une copie cohérente, même pendant que d’autres connexions écrivent.
        store::vacuum_into(&db, &dir.join("data.sqlite"))?;
        let files = space.files_root();
        if disk::is_folder(&files) {
            disk::copy_folder(&files, &dir.join(FILES_DIR))?;
        }
        let modules = summarize(&db, space, "main", &files)?;
        let mut info = BackupInfo {
            id: id.clone(),
            created_at: crate::kernel::app_db::now(),
            reason,
            note: note.map(str::to_string),
            size: disk::size_of(&dir),
            modules,
            copy_error: None,
        };
        disk::write_manifest_of_copy(&dir, META_FILE, &serde_json::to_string_pretty(&info)?)?;
        let settings = read_settings(space)?;
        prune(&root, &settings);
        if let Some(target) = &settings.copy_dir {
            if let Err(error) = copy_out(space, &dir, &id, target, &settings) {
                info.copy_error = Some(error.message);
            }
        }
        Ok(info)
    })();
    if result.is_err() {
        disk::discard_folder(&dir);
    }
    result
}

/// Recopie une sauvegarde dans le dossier choisi par l’utilisateur, sous un dossier au nom de l’espace.
fn copy_out(space: &Space, dir: &Path, id: &str, target: &str, settings: &Settings) -> AppResult<()> {
    let target = Path::new(target);
    if !disk::is_folder(target) {
        return Err(AppError::new(format!("Le dossier de copie « {} » est introuvable.", target.display())));
    }
    let name = space.manifest().map(|manifest| manifest.name).unwrap_or_else(|_| "Espace".into());
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let folder = target.join(format!("Alfred - {}", safe.trim()));
    disk::copy_folder(dir, &folder.join(id)).map_err(|error| AppError::new(format!("Copie vers {} impossible : {error}", folder.display())))?;
    prune(&folder, settings);
    Ok(())
}

pub fn list_in(root: &Path) -> Vec<BackupInfo> {
    let mut backups: Vec<BackupInfo> = disk::copy_manifests(root, META_FILE).iter().filter_map(|text| serde_json::from_str(text).ok()).collect();
    backups.sort_by(|a, b| b.id.cmp(&a.id));
    backups
}

pub fn list(space: &Space) -> Vec<BackupInfo> {
    list_in(&backups_dir(space))
}

/// Garde les `keep` dernières copies quotidiennes et les dix dernières de chaque autre raison automatique ; les
/// copies manuelles restent jusqu’à ce que l’utilisateur les supprime.
fn prune(root: &Path, settings: &Settings) {
    for id in expired(&list_in(root), settings) {
        disk::discard_folder(&root.join(id));
    }
}

/// Les copies à effacer, parmi `backups` rangées de la plus récente à la plus ancienne.
pub(super) fn expired<'a>(backups: &'a [BackupInfo], settings: &Settings) -> Vec<&'a str> {
    let mut old = Vec::new();
    for reason in [Reason::Quotidienne, Reason::Migration, Reason::Restauration, Reason::Import] {
        let keep = if reason == Reason::Quotidienne { settings.keep } else { KEEP_OTHERS };
        old.extend(backups.iter().filter(|backup| backup.reason == reason).skip(keep).map(|backup| backup.id.as_str()));
    }
    old
}

pub(super) fn backup_dir(space: &Space, id: &str) -> AppResult<PathBuf> {
    let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let dir = backups_dir(space).join(id);
    if !valid || !disk::is_file(&dir.join("data.sqlite")) {
        return Err(AppError::new("Cette sauvegarde est introuvable."));
    }
    Ok(dir)
}

pub fn delete(space: &Space, id: &str) -> AppResult<()> {
    disk::remove_folder(&backup_dir(space, id)?)?;
    Ok(())
}

/// Copie quotidienne, si la dernière a plus d’un jour.
pub fn ensure_daily(space: &Space) -> AppResult<Option<BackupInfo>> {
    // Une copie du jour à la fois : l’ouverture de l’espace et la boucle horaire peuvent la demander ensemble.
    static DAILY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = DAILY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let last = list(space).into_iter().find(|backup| backup.reason == Reason::Quotidienne);
    let due = last.is_none_or(|backup| age(&backup.created_at).is_none_or(|age| age >= Duration::from_secs(86_400)));
    if !due || !has_data(space) {
        return Ok(None);
    }
    create(space, Reason::Quotidienne, None).map(Some)
}

/// Copie quotidienne sans faire attendre l’ouverture de l’espace ; l’écran des sauvegardes est prévenu s’il y en a une.
pub fn daily_in_background(state: &Arc<AppState>, space: &Space) {
    let (state, space) = (Arc::downgrade(state), space.clone());
    std::thread::spawn(move || match ensure_daily(&space) {
        Ok(Some(_)) => {
            if let Some(state) = state.upgrade() {
                state.emit("backups:changed", Value::Null);
            }
        }
        Ok(None) => {}
        Err(error) => log::error!("sauvegarde quotidienne impossible : {}", error.message),
    });
}

/// Rien à sauvegarder dans un espace sans aucune donnée de module.
fn has_data(space: &Space) -> bool {
    if disk::holds_something(&space.files_root()) {
        return true;
    }
    let Ok(db) = space.open_database() else { return false };
    space.module_ids().iter().any(|module| owned_tables(&db, space, module).is_ok_and(|tables| !tables.is_empty()))
}

fn age(created_at: &str) -> Option<Duration> {
    let created = chrono::DateTime::parse_from_rfc3339(created_at).ok()?;
    let elapsed = chrono::Utc::now().signed_duration_since(created);
    elapsed.to_std().ok()
}

/// Copie faite juste avant d’appliquer une migration d’un module qui a déjà des tables. Un échec est noté mais
/// n’empêche pas la migration : un disque plein ne doit pas bloquer tous les modules.
pub fn before_migration(space: &Space, module: &str, file: &str) {
    let has_tables = space.open_database()
        .ok()
        .is_some_and(|db| owned_tables(&db, space, module).is_ok_and(|tables| !tables.is_empty()));
    if !has_tables {
        return;
    }
    let recent = list(space)
        .into_iter()
        .find(|backup| backup.reason == Reason::Migration)
        .and_then(|backup| age(&backup.created_at))
        .is_some_and(|age| age < MIGRATION_GRACE);
    if recent {
        return;
    }
    if let Err(error) = create(space, Reason::Migration, Some(&format!("{module} : {file}"))) {
        log::error!("sauvegarde avant migration impossible : {}", error.message);
    }
}
