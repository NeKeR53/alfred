//! Mémoire d’Alfred : ce que fait l’utilisateur dans l’application, gardé dans un dossier de fichiers Markdown, à la
//! demande. Désactivée par défaut ; activée partout, par module, ou partout sauf certains modules (`settings.rs`).
//!
//! - Capture (`record`) : un événement publié par un module (`frame.events.publish`), une note d’un module
//!   (`frame.memory.note`), de l’agent (outil `memory_note`) ou de l’utilisateur (`memory.note`). Un seul point de
//!   contrôle : la règle de résolution est appliquée ici, et rien n’est écrit pour un module qui n’est pas actif.
//! - Fichiers (`files.rs`) : journal du jour et dossier d’événement ; ils font foi.
//! - Index (`index.rs`) : manifeste JSON, `_index.md` par dossier, Tantivy et vecteurs, dans `.index/`.
//! - Consolidation (`consolidate.rs`) : synthèses, fiches, `MEMOIRE.md`, par un modèle propre à la mémoire
//!   (`ai_providers::memory_writer`), ou sans rédaction s’il n’y en a pas.
//!
//! Une boucle de fond met l’index à jour après chaque écriture, et rattrape la consolidation au démarrage, puis toutes
//! les heures, ou à la demande (`memory.consolidate`). Rien ne bloque l’interface : disque et modèles hors du fil
//! principal.

pub mod consolidate;
pub mod files;
pub mod index;
pub mod settings;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Local;
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::Subject;
use crate::state::AppState;
use files::Entry;
use settings::Settings;

/// Source des notes de l’agent (pas un module de l’espace).
pub const AGENT_SOURCE: &str = "agent";
/// Délai avant le premier rattrapage après le démarrage : l’ouverture d’Alfred passe d’abord.
const FIRST_CATCH_UP: Duration = Duration::from_secs(45);
/// Rattrapage pendant qu’Alfred reste ouvert.
const CATCH_UP_EVERY: Duration = Duration::from_secs(3_600);
/// Contenu d’une note, au plus.
const MAX_NOTE: usize = 200 * 1024;

pub const CHANGED: &str = "memory:changed";

/// Ce que fait la boucle de fond, pour la page Mémoire.
#[derive(Debug, Clone, Default)]
struct Status {
    indexing: bool,
    consolidating: bool,
    indexed_at: Option<String>,
    consolidated_at: Option<String>,
    files: usize,
    error: Option<String>,
    semantic_error: Option<String>,
    writer_error: Option<String>,
}

struct Loop {
    wake: tokio::sync::Notify,
    /// Consolidation demandée (bouton, ou réglage changé).
    consolidate: AtomicBool,
    status: Mutex<Status>,
}

fn background() -> &'static Loop {
    static LOOP: OnceLock<Loop> = OnceLock::new();
    LOOP.get_or_init(|| Loop { wake: tokio::sync::Notify::new(), consolidate: AtomicBool::new(false), status: Mutex::new(Status::default()) })
}

fn status() -> Status {
    background().status.lock().map(|status| status.clone()).unwrap_or_default()
}

fn set_status(change: impl FnOnce(&mut Status)) {
    if let Ok(mut status) = background().status.lock() {
        change(&mut status);
    }
}

/// Des fichiers ont pu changer depuis la dernière mise à jour de l’index (vrai au démarrage : l’utilisateur a pu
/// modifier le dossier pendant qu’Alfred était fermé).
static DIRTY: AtomicBool = AtomicBool::new(true);

/// Réveille la boucle de fond : l’index se met à jour.
pub fn kick() {
    DIRTY.store(true, Ordering::SeqCst);
    background().wake.notify_one();
}

fn folder_of(state: &AppState) -> AppResult<(Settings, PathBuf)> {
    let settings = settings::load(state)?;
    let folder = settings::folder(state, &settings);
    Ok((settings, folder))
}

// ---------------------------------------------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------------------------------------------

/// Mémorise `entry` si la mémoire est active pour sa source. Rend le fichier écrit, ou `None` (rien d’écrit).
pub fn record(state: &AppState, entry: &Entry) -> AppResult<Option<PathBuf>> {
    let (settings, folder) = folder_of(state)?;
    if !settings.active(&entry.module) {
        return Ok(None);
    }
    let written = files::write_entry(&folder, entry)?;
    kick();
    state.emit(CHANGED, Value::Null);
    Ok(Some(written))
}

fn text_field(payload: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| payload.get(*key).and_then(Value::as_str)).map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
}

fn names(payload: &Value, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .filter_map(|key| payload.get(*key).and_then(Value::as_array))
        .flatten()
        .filter_map(|item| match item {
            Value::String(name) => Some(name.trim().to_string()),
            Value::Object(_) => text_field(item, &["nom", "name", "displayName", "email"]),
            _ => None,
        })
        .filter(|name| !name.is_empty())
        .take(30)
        .collect()
}

const TITLE_KEYS: [&str; 6] = ["titre", "title", "nom", "name", "sujet", "subject"];
const BODY_KEYS: [&str; 8] = ["compteRendu", "compte_rendu", "resume", "résumé", "summary", "texte", "text", "description"];
const RAW_KEYS: [&str; 5] = ["transcription", "transcript", "brut", "raw", "ocr"];
const PEOPLE_KEYS: [&str; 4] = ["personnes", "participants", "people", "attendees"];

/// L’entrée tirée d’un événement publié par un module : titre, corps et personnes lus dans les champs usuels du
/// contenu ; les autres valeurs simples en liste.
pub fn entry_from_event(module: &str, event: &str, description: &str, payload: &Value) -> Entry {
    let title = text_field(payload, &TITLE_KEYS).unwrap_or_else(|| if description.is_empty() { event.to_string() } else { description.to_string() });
    let mut body = text_field(payload, &BODY_KEYS).unwrap_or_default();
    let mut extra = String::new();
    if let Some(object) = payload.as_object() {
        let used: Vec<&str> = TITLE_KEYS.iter().chain(&BODY_KEYS).chain(&RAW_KEYS).chain(&PEOPLE_KEYS).chain(&["projet", "project"]).copied().collect();
        for (key, value) in object.iter().filter(|(key, _)| !used.contains(&key.as_str())).take(20) {
            let shown = match value {
                Value::String(text) if !text.trim().is_empty() => files::shorten(text.trim(), 300),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => if *flag { "oui".into() } else { "non".into() },
                _ => continue,
            };
            extra.push_str(&format!("- {key} : {shown}\n"));
        }
    }
    if !extra.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&extra);
    }
    Entry {
        module: module.to_string(),
        kind: event.to_string(),
        title,
        at: Local::now(),
        people: names(payload, &PEOPLE_KEYS),
        project: text_field(payload, &["projet", "project"]),
        body,
        raw: text_field(payload, &RAW_KEYS),
        source: "evenement".into(),
    }
}

/// Un module vient de publier un événement : il est mémorisé si la mémoire est active pour ce module. Une panne de
/// la mémoire ne fait jamais échouer la publication.
pub fn capture_event(state: &AppState, module: &str, event: &str, payload: &Value) {
    let Ok(settings) = settings::load(state) else { return };
    if !settings.active(module) {
        return;
    }
    let description = state
        .try_space()
        .and_then(|space| space.module(module).ok())
        .and_then(|manifest| manifest.events.publishes.into_iter().find(|declared| declared.id == event))
        .map(|declared| declared.description)
        .unwrap_or_default();
    if let Err(error) = record(state, &entry_from_event(module, event, &description, payload)) {
        log::error!("mémoire : événement {module}/{event} non noté : {}", error.message);
    }
}

/// Une note demandée (module, agent ou utilisateur).
fn note_entry(module: &str, source: &str, args: &Value) -> AppResult<Entry> {
    let text: String = opt_arg::<String>(args, "text")?.unwrap_or_default();
    let title: Option<String> = opt_arg(args, "title")?;
    let raw: Option<String> = opt_arg(args, "raw")?;
    if text.trim().is_empty() && title.as_deref().is_none_or(|title| title.trim().is_empty()) {
        return Err(AppError::new("Une note a besoin d’un titre ou d’un texte."));
    }
    if text.len() + raw.as_deref().map(str::len).unwrap_or(0) > MAX_NOTE {
        return Err(AppError::new("Note trop longue (200 Ko au plus)."));
    }
    let title = title.filter(|title| !title.trim().is_empty()).unwrap_or_else(|| files::shorten(text.lines().next().unwrap_or_default().trim(), 80));
    Ok(Entry {
        module: module.to_string(),
        kind: opt_arg::<String>(args, "kind")?.filter(|kind| !kind.trim().is_empty()).unwrap_or_else(|| "note".into()),
        title,
        at: Local::now(),
        people: opt_arg(args, "people")?.unwrap_or_default(),
        project: opt_arg(args, "project")?,
        body: text,
        raw,
        source: source.to_string(),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Oubli et conservation
// ---------------------------------------------------------------------------------------------------------------

/// Oublie un fichier (un événement entier pour sa note), un jour, ou tout ce qu’a écrit un module. Les journées
/// touchées seront consolidées à nouveau.
pub fn forget(folder: &Path, args: &Value) -> AppResult<usize> {
    let mut removed = 0;
    let mut days: Vec<String> = Vec::new();
    if let Some(relative) = opt_arg::<String>(args, "path")? {
        let path = files::inside(folder, &relative)?;
        let relative = files::relative(folder, &path);
        let event_dir = relative.starts_with(&format!("{}/", files::EVENTS_DIR)) && relative.split('/').count() >= 5;
        if event_dir {
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(|| path.clone());
            let prefix = files::relative(folder, &dir);
            for journal in files::markdown_files(folder).into_iter().filter(|file| file.starts_with(&format!("{}/", files::JOURNAL_DIR))) {
                let journal = folder.join(journal);
                if files::rewrite_journal(folder, &journal, |line| line.detail.as_deref().is_some_and(|detail| detail.starts_with(&format!("{prefix}/"))))? > 0 {
                    days.extend(journal.file_stem().map(|stem| stem.to_string_lossy().to_string()));
                }
            }
            if dir.is_dir() {
                std::fs::remove_dir_all(&dir)?;
                removed += 1;
            }
        } else if path.is_file() {
            std::fs::remove_file(&path)?;
            removed += 1;
        } else {
            return Err(AppError::new(format!("« {relative} » n’existe pas dans la mémoire.")));
        }
    }
    if let Some(day) = opt_arg::<String>(args, "day")? {
        let date = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d").map_err(|_| AppError::new("Jour attendu au format AAAA-MM-JJ."))?;
        for line in files::journal_lines(folder, date) {
            if let Some(detail) = line.detail {
                if let Some(dir) = folder.join(&detail).parent().filter(|dir| dir.starts_with(folder.join(files::EVENTS_DIR))) {
                    let _ = std::fs::remove_dir_all(dir);
                    removed += 1;
                }
            }
        }
        for path in [files::journal_path(folder, date), folder.join(files::SYNTHESES_DIR).join("jours").join(format!("{day}.md"))] {
            if path.is_file() {
                std::fs::remove_file(path)?;
                removed += 1;
            }
        }
        days.push(day);
    }
    if let Some(module) = opt_arg::<String>(args, "module")? {
        for relative in files::markdown_files(folder) {
            let path = folder.join(&relative);
            if relative.starts_with(&format!("{}/", files::JOURNAL_DIR)) {
                if files::rewrite_journal(folder, &path, |line| line.module == module)? > 0 {
                    days.extend(path.file_stem().map(|stem| stem.to_string_lossy().to_string()));
                }
            } else if relative.starts_with(&format!("{}/", files::EVENTS_DIR)) && relative.ends_with("/note.md") {
                let content = std::fs::read_to_string(&path).unwrap_or_default();
                let (fields, _) = files::parse(&content);
                if fields.get("module").and_then(files::Field::text) == Some(module.as_str()) {
                    if let Some(dir) = path.parent() {
                        std::fs::remove_dir_all(dir)?;
                        removed += 1;
                    }
                }
            }
        }
    }
    for day in days {
        consolidate::reset_day(folder, &day)?;
        // La synthèse du jour sera réécrite sans ce qui a été oublié.
        let _ = std::fs::remove_file(folder.join(files::SYNTHESES_DIR).join("jours").join(format!("{day}.md")));
    }
    Ok(removed)
}

/// Efface les textes bruts plus vieux que la durée de conservation ; la note de l’événement le signale.
pub fn purge_raw(folder: &Path, days: u32, today: chrono::NaiveDate) -> AppResult<usize> {
    let limit = today - chrono::Duration::days(days as i64);
    let mut purged = 0;
    for relative in files::markdown_files(folder).into_iter().filter(|file| file.ends_with("/brut.md")) {
        let path = folder.join(&relative);
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        let (fields, _) = files::parse(&content);
        let Some(start) = fields.get("debut").and_then(files::Field::text).and_then(|text| chrono::NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()) else {
            continue;
        };
        if start >= limit {
            continue;
        }
        std::fs::remove_file(&path)?;
        let note = path.with_file_name("note.md");
        if let Ok(text) = std::fs::read_to_string(&note) {
            let text = text.replacen("brut: brut.md\n", "", 1);
            files::write_atomic(&note, &format!("{}\n_Texte brut effacé le {} (conservation : {days} jours)._\n", text.trim_end(), files::day_id(today)))?;
        }
        purged += 1;
    }
    Ok(purged)
}

// ---------------------------------------------------------------------------------------------------------------
// Boucle de fond
// ---------------------------------------------------------------------------------------------------------------

fn embedder(state: &AppState) -> Option<Arc<dyn crate::module_semantic::Embedder>> {
    match crate::module_semantic::embedder(state) {
        Ok(found) => found,
        Err(error) => {
            set_status(|status| status.semantic_error = Some(error.message));
            None
        }
    }
}

/// Met l’index à jour (toujours, s’il y a un dossier), puis consolide si c’est l’heure ou si c’est demandé.
fn tick(state: &AppState, catch_up: bool) {
    let dirty = DIRTY.swap(false, Ordering::SeqCst);
    if !dirty && !catch_up && !background().consolidate.load(Ordering::SeqCst) {
        return;
    }
    let Ok((settings, folder)) = folder_of(state) else { return };
    if !folder.is_dir() {
        background().consolidate.store(false, Ordering::SeqCst);
        return;
    }
    set_status(|status| status.indexing = true);
    let model = embedder(state);
    let indexed = index::update(&folder, model.as_deref());
    set_status(|status| {
        status.indexing = false;
        match &indexed {
            Ok(report) => {
                status.files = report.files;
                status.indexed_at = Some(crate::app_db::now());
                status.error = None;
                status.semantic_error = report.semantic_error.clone();
            }
            Err(error) => status.error = Some(error.message.clone()),
        }
    });
    let forced = background().consolidate.swap(false, Ordering::SeqCst);
    if (catch_up && settings.any_active()) || forced {
        set_status(|status| status.consolidating = true);
        state.emit(CHANGED, Value::Null);
        let writer = crate::ai_providers::memory_writer(state).ok().flatten().map(consolidate::RemoteWriter);
        let today = Local::now().date_naive();
        // Une consolidation demandée pendant le travail le fait reprendre au calme, sans rien perdre.
        let result = consolidate::run(&folder, &settings, writer.as_ref().map(|writer| writer as &dyn consolidate::Writer), today, &|| false);
        if let Err(error) = purge_raw(&folder, settings.raw_days(), today) {
            log::error!("mémoire : purge des textes bruts : {}", error.message);
        }
        // Les synthèses écrites entrent dans l’index.
        let _ = index::update(&folder, model.as_deref());
        set_status(|status| {
            status.consolidating = false;
            match &result {
                Ok(report) => {
                    status.consolidated_at = Some(crate::app_db::now());
                    status.writer_error = report.writer_error.clone();
                }
                Err(error) => status.error = Some(error.message.clone()),
            }
        });
    }
    state.emit(CHANGED, Value::Null);
}

pub fn start(state: Arc<AppState>) {
    crate::blocking::spawn(async move {
        let started = Instant::now();
        let mut last_catch_up: Option<Instant> = None;
        loop {
            // Réveillée par une écriture, sinon à l’heure du prochain rattrapage (cinq minutes au plus).
            let wait = match last_catch_up {
                None => FIRST_CATCH_UP.saturating_sub(started.elapsed()),
                Some(last) => CATCH_UP_EVERY.saturating_sub(last.elapsed()),
            };
            let _ = tokio::time::timeout(wait.clamp(Duration::from_secs(1), Duration::from_secs(300)), background().wake.notified()).await;
            let due = match last_catch_up {
                None => started.elapsed() >= FIRST_CATCH_UP,
                Some(last) => last.elapsed() >= CATCH_UP_EVERY,
            };
            if due {
                last_catch_up = Some(Instant::now());
            }
            let worker = state.clone();
            let _ = tokio::task::spawn_blocking(move || tick(&worker, due)).await;
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// Les sources réglables : les modules de l’espace, puis l’agent.
fn sources(state: &AppState, settings: &Settings) -> Vec<Value> {
    let mut list = Vec::new();
    if let Some(space) = state.try_space() {
        for id in space.module_ids() {
            let name = space.module(&id).map(|manifest| manifest.name).ok().filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone());
            list.push(json!({ "id": id, "name": name, "mode": settings.mode(&id), "active": settings.active(&id) }));
        }
    }
    list.push(json!({ "id": AGENT_SOURCE, "name": "Notes de l’agent", "mode": settings.mode(AGENT_SOURCE), "active": settings.active(AGENT_SOURCE) }));
    list
}

fn overview(state: &AppState) -> AppResult<Value> {
    let (settings, folder) = folder_of(state)?;
    let status = status();
    let consolidated = consolidate::load_state(&folder).consolidated_at;
    Ok(json!({
        "settings": settings,
        "folder": folder.to_string_lossy(),
        "defaultFolder": settings::default_folder(state).to_string_lossy(),
        "folderExists": folder.is_dir(),
        "sources": sources(state, &settings),
        "status": {
            "indexing": status.indexing,
            "consolidating": status.consolidating,
            "files": if status.indexed_at.is_some() { status.files } else { index::load_manifest(&folder).files.len() },
            "indexedAt": status.indexed_at.or_else(|| Some(index::load_manifest(&folder).indexed_at).filter(|at| !at.is_empty())),
            "consolidatedAt": status.consolidated_at.or_else(|| Some(consolidated).filter(|at| !at.is_empty())),
            "error": status.error,
            "semanticError": status.semantic_error,
            "writerError": status.writer_error,
        },
    }))
}

/// Recherche, lecture et note : aussi les outils de l’agent (`agent_tools.rs`).
pub fn search(state: &AppState, args: &Value) -> AppResult<Value> {
    let (_, folder) = folder_of(state)?;
    let query: String = opt_arg::<String>(args, "query")?.unwrap_or_default();
    let filters: index::Filters = serde_json::from_value(args.clone()).unwrap_or_default();
    let limit: usize = opt_arg(args, "limit")?.unwrap_or(20);
    if !folder.is_dir() {
        return Ok(json!({ "hits": [], "semanticError": null }));
    }
    let model = if query.trim().is_empty() { None } else { embedder(state) };
    index::search(&folder, &query, &filters, limit, model.as_deref())
}

pub fn read(state: &AppState, args: &Value) -> AppResult<Value> {
    let (_, folder) = folder_of(state)?;
    let relative: String = opt_arg::<String>(args, "path")?.unwrap_or_else(|| files::ROOT_INDEX.to_string());
    let path = files::inside(&folder, &relative)?;
    let content = std::fs::read_to_string(&path).map_err(|_| AppError::new(format!("« {relative} » n’existe pas dans la mémoire.")))?;
    Ok(json!({ "path": files::relative(&folder, &path), "content": files::shorten(&content, 60_000) }))
}

pub fn note(state: &AppState, module: &str, source: &str, args: &Value) -> AppResult<Value> {
    let entry = note_entry(module, source, args)?;
    let (settings, folder) = folder_of(state)?;
    match record(state, &entry)? {
        Some(path) => Ok(json!({ "saved": true, "path": files::relative(&folder, &path) })),
        None => Ok(json!({
            "saved": false,
            "reason": if settings.paused { "La mémoire est en pause." } else { "La mémoire n’est pas activée pour cette source." },
        })),
    }
}

const COMMANDS: [&str; 10] = [
    "memory.overview",
    "memory.update",
    "memory.model",
    "memory.setModel",
    "memory.consolidate",
    "memory.search",
    "memory.read",
    "memory.note",
    "frame.memory.note",
    "memory.forget",
];

/// Toutes les commandes touchent la base, le disque ou le trousseau : elles passent hors des fils d’exécution.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let (worker, command, args) = (state.clone(), command.to_string(), args.clone());
    Some(crate::vault::blocking(move || run(&worker, &command, &args)).await)
}

fn run(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "memory.overview" => overview(state),
        "memory.update" => (|| {
            let mut current = settings::load(state)?;
            let before = current.clone();
            settings::apply(&mut current, args)?;
            settings::save(state, &current)?;
            // Un module exclu, ou la mémoire qui s’active : les synthèses suivent au prochain passage.
            if current.modules != before.modules || (current.any_active() && !before.any_active()) || current.folder != before.folder {
                background().consolidate.store(current.any_active(), Ordering::SeqCst);
            }
            if current.any_active() {
                std::fs::create_dir_all(settings::folder(state, &current))?;
            }
            kick();
            state.emit(CHANGED, Value::Null);
            overview(state)
        })(),
        "memory.model" => crate::ai_providers::memory_model(state),
        "memory.setModel" => crate::ai_providers::set_memory_model(state, args),
        "memory.consolidate" => {
            background().consolidate.store(true, Ordering::SeqCst);
            kick();
            Ok(json!({ "started": true }))
        }
        "memory.search" => search(state, args),
        "memory.read" => read(state, args),
        "memory.note" => (|| {
            let module = opt_arg::<String>(args, "module")?.unwrap_or_else(|| AGENT_SOURCE.to_string());
            note(state, &module, "note", args)
        })(),
        // Une page ou une fonction d’un module : la note est rangée sous ce module, quoi qu’il indique.
        "frame.memory.note" => (|| {
            let subject: Subject = arg(args, "subject")?;
            note(state, &subject.module, "module", args)
        })(),
        "memory.forget" => (|| {
            let (_, folder) = folder_of(state)?;
            let removed = forget(&folder, args)?;
            kick();
            state.emit(CHANGED, Value::Null);
            Ok(json!({ "removed": removed }))
        })(),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    fn use_folder(state: &AppState, folder: &Path, patch: Value) {
        let mut current = Settings { folder: Some(folder.to_string_lossy().to_string()), ..Default::default() };
        settings::apply(&mut current, &patch).unwrap();
        settings::save(state, &current).unwrap();
    }

    #[tokio::test]
    async fn nothing_is_written_until_memory_is_turned_on() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        use_folder(&state, &folder, json!({}));
        capture_event(&state, "reunions", "terminee", &json!({ "titre": "Point budget" }));
        let saved = handle(&state, "memory.note", &json!({ "text": "Retiens ceci" })).await.unwrap().unwrap();
        assert_eq!(saved["saved"], false);
        assert!(!folder.exists());

        use_folder(&state, &folder, json!({ "enabled": true, "module": "finances", "mode": "jamais" }));
        capture_event(&state, "reunions", "terminee", &json!({ "titre": "Point budget", "resume": "Budget validé.", "participants": ["Marie"], "salle": "B12" }));
        capture_event(&state, "finances", "virement", &json!({ "titre": "Virement" }));
        let saved = handle(&state, "memory.note", &json!({ "text": "Retiens ceci" })).await.unwrap().unwrap();
        assert_eq!(saved["saved"], true, "{saved}");
        let lines = files::journal_lines(&folder, Local::now().date_naive());
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines.iter().all(|line| line.module != "finances"));
        let note = std::fs::read_to_string(folder.join(lines[0].detail.as_ref().unwrap())).unwrap();
        assert!(note.contains("Budget validé.") && note.contains("- salle : B12") && note.contains("personnes: [Marie]"), "{note}");
    }

    #[tokio::test]
    async fn a_module_note_is_filed_under_the_module_of_its_subject() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        use_folder(&state, &folder, json!({ "module": "tickets", "mode": "toujours" }));
        let subject = crate::clients::testing::page_subject("tickets");
        let saved = handle(&state, "frame.memory.note", &json!({ "subject": subject, "title": "Ticket fermé", "text": "Le 42", "module": "autre" }))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved["saved"], true);
        assert_eq!(files::journal_lines(&folder, Local::now().date_naive())[0].module, "tickets");
        // L’agent n’est pas actif : sa note n’est pas gardée.
        let refused = handle(&state, "memory.note", &json!({ "text": "x" })).await.unwrap().unwrap();
        assert_eq!(refused["saved"], false);
    }

    #[tokio::test]
    async fn search_read_and_forget_go_through_the_commands() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        use_folder(&state, &folder, json!({ "enabled": true }));
        let saved = handle(&state, "memory.note", &json!({ "title": "Éoliennes", "text": "Le parc éolien ouvre en mars.", "people": ["Marie"] })).await.unwrap().unwrap();
        index::update(&folder, None).unwrap();
        let found = handle(&state, "memory.search", &json!({ "query": "eolien" })).await.unwrap().unwrap();
        assert_eq!(found["hits"][0]["title"], "Éoliennes", "{found:#}");
        let path = saved["path"].as_str().unwrap();
        let read = handle(&state, "memory.read", &json!({ "path": path })).await.unwrap().unwrap();
        assert!(read["content"].as_str().unwrap().contains("parc éolien"));
        assert!(handle(&state, "memory.read", &json!({ "path": "../../etc/passwd" })).await.unwrap().is_err());

        let forgotten = handle(&state, "memory.forget", &json!({ "path": path })).await.unwrap().unwrap();
        assert_eq!(forgotten["removed"], 1);
        assert!(files::journal_lines(&folder, Local::now().date_naive()).is_empty());
        index::update(&folder, None).unwrap();
        let found = handle(&state, "memory.search", &json!({ "query": "eolien" })).await.unwrap().unwrap();
        assert!(found["hits"].as_array().unwrap().iter().all(|hit| hit["title"] != "Éoliennes"), "{found:#}");
    }

    #[tokio::test]
    async fn the_overview_lists_sources_with_their_resolved_state() {
        let (state, dir) = test_state();
        use_folder(&state, &dir.path().join("memoire"), json!({}));
        let view = handle(&state, "memory.update", &json!({ "enabled": true, "module": "agent", "mode": "jamais" })).await.unwrap().unwrap();
        assert_eq!(view["settings"]["enabled"], true);
        let agent = view["sources"].as_array().unwrap().iter().find(|source| source["id"] == AGENT_SOURCE).unwrap();
        assert_eq!((agent["mode"].as_str(), agent["active"].as_bool()), (Some("jamais"), Some(false)));
        assert_eq!(view["folderExists"], true);
    }

    #[test]
    fn forgetting_a_module_removes_its_events_and_journal_lines() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let at = Local::now();
        files::write_entry(folder, &Entry { at, ..entry_from_event("finances", "virement", "", &json!({ "titre": "Virement", "texte": "1 000 €" })) }).unwrap();
        files::write_entry(folder, &Entry { at, ..entry_from_event("reunions", "fin", "", &json!({ "titre": "Point", "texte": "ok" })) }).unwrap();
        assert_eq!(forget(folder, &json!({ "module": "finances" })).unwrap(), 1);
        let lines = files::journal_lines(folder, at.date_naive());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].module, "reunions");
        assert!(files::markdown_files(folder).iter().all(|file| !file.contains("virement")));
        // Oublier un jour : tout ce qui est daté de ce jour.
        assert!(forget(folder, &json!({ "day": files::day_id(at.date_naive()) })).unwrap() >= 2);
        assert!(files::journal_lines(folder, at.date_naive()).is_empty());
    }

    #[test]
    fn raw_text_is_purged_after_the_retention_period() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let entry = Entry { raw: Some("bla bla".into()), ..entry_from_event("reunions", "fin", "", &json!({ "titre": "Réunion", "texte": "Résumé" })) };
        let note = files::write_entry(folder, &entry).unwrap();
        let today = entry.at.date_naive();
        assert_eq!(purge_raw(folder, 90, today).unwrap(), 0);
        assert_eq!(purge_raw(folder, 90, today + chrono::Duration::days(91)).unwrap(), 1);
        assert!(!note.with_file_name("brut.md").exists());
        let text = std::fs::read_to_string(&note).unwrap();
        assert!(text.contains("Texte brut effacé") && text.contains("Résumé") && !text.contains("brut: brut.md"), "{text}");
    }
}
