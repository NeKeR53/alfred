//! Mémoire d’Alfred : ce que fait l’utilisateur dans l’application, gardé dans un dossier de fichiers Markdown.
//! Activée d’office, partout (AP-131) ; l’utilisateur la coupe, la met en pause, ou choisit ses modules (`settings.rs`).
//!
//! - Capture (`record`) : un événement publié par un module (`frame.events.publish`), une note d’un module
//!   (`frame.memory.note`), de l’agent (outil `memory_note`) ou de l’utilisateur (`memory.note`). Un seul point de
//!   contrôle : la règle de résolution est appliquée ici, et rien n’est écrit pour un module qui n’est pas actif, ni
//!   jamais pour un module aux données secrètes.
//! - Envoi (`add_file`) : un fichier texte d’un module (`frame.memory.addFile`), si le module le déclare (`memory` de
//!   `module.json`) et si l’utilisateur a activé « Envoyer dans la mémoire » dans ses réglages.
//! - Faits durables sur l’utilisateur (`facts.rs`) : `vous.md`, retenus par les agents au fil des conversations.
//! - Fichiers (`files.rs`) : journal du jour et dossier d’événement ; ils font foi.
//! - Index (`index.rs`) : manifeste JSON, `_index.md` par dossier, Tantivy et vecteurs, dans `.index/`.
//! - Consolidation (`consolidate.rs`) : synthèses, fiches, `MEMOIRE.md`, par un modèle propre à la mémoire
//!   (`ai_providers::memory_writer`), ou sans rédaction s’il n’y en a pas.
//!
//! Une boucle de fond met l’index à jour après chaque écriture, et rattrape la consolidation au démarrage, puis toutes
//! les heures, ou à la demande (`memory.consolidate`). Rien ne bloque l’interface : disque et modèles hors du fil
//! principal.

pub mod api;
pub mod provide;

pub mod consolidate;
pub mod facts;
pub mod files;
pub mod index;
pub mod settings;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Local;
use serde_json::{json, Value};

use crate::agents::api::Roster;
use crate::functions::api::{Embedder, Embeddings, ModuleData};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::accounts::api::Subject;
use crate::ai::api::{Engines, Inference, Secrecy};
use crate::kernel::state::AppState;
use files::Entry;
use settings::Settings;

pub use api::AGENT_SOURCE;
/// Délai avant le premier rattrapage après le démarrage : l’ouverture d’Alfred passe d’abord.
const FIRST_CATCH_UP: Duration = Duration::from_secs(45);
/// Rattrapage pendant qu’Alfred reste ouvert.
const CATCH_UP_EVERY: Duration = Duration::from_secs(3_600);
/// Contenu d’une note, au plus.
const MAX_NOTE: usize = 200 * 1024;
/// Un fichier envoyé par un module, au plus.
const MAX_FILE: usize = 2 * 1024 * 1024;
/// Ce que rend une lecture, en caractères.
const READ_PART: usize = 60_000;

pub const CHANGED: &str = "memory:changed";
/// La mémoire note, et l’utilisateur ne le sait pas encore : la coquille le lui dit, puis répond `announced`.
const ANNOUNCE: &str = "memory:announce";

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
    // La mémoire se lit par tout agent, modèles publics compris : les données d’un module secret n’y vont pas.
    if !settings.active(&entry.module) || state.port::<dyn Secrecy>().module_secret(state, &entry.module) {
        return Ok(None);
    }
    let written = files::write_entry(&folder, entry)?;
    kick();
    state.emit(CHANGED, Value::Null);
    Ok(Some(written))
}

/// Comme [`record`] ; rend le fichier relatif au dossier de la mémoire, pour le remplacer ou l’oublier plus tard.
pub fn remember(state: &AppState, entry: &Entry) -> AppResult<Option<String>> {
    let Some(written) = record(state, entry)? else { return Ok(None) };
    Ok(Some(files::relative(&folder_of(state)?.1, &written)))
}

/// Oublie une entrée écrite par [`remember`] ; déjà retirée, rien à faire.
pub fn forget_entry(state: &AppState, relative: &str) -> AppResult<()> {
    let folder = folder_of(state)?.1;
    // Seulement le dossier d’un événement : un journal entier ne s’efface pas par ici.
    if !relative.starts_with(&format!("{}/", files::EVENTS_DIR)) || !files::inside(&folder, relative)?.is_file() {
        return Ok(());
    }
    forget(&folder, &json!({ "path": relative }))?;
    kick();
    state.emit(CHANGED, Value::Null);
    Ok(())
}

/// La mémoire garde-t-elle ce qui vient de cette source ?
pub fn notes(state: &AppState, source: &str) -> AppResult<bool> {
    Ok(settings::load(state)?.active(source))
}

pub fn has_file(state: &AppState, relative: &str) -> AppResult<bool> {
    Ok(files::inside(&folder_of(state)?.1, relative)?.is_file())
}

/// Garde les anciens échanges d’un agent (AP-122) : la recherche les trouve, l’agent les lit.
pub fn keep_exchanges(state: &AppState, source: &str, relative: &str, title: &str, month: &str, body: &str) -> AppResult<()> {
    files::write_exchanges(&folder_of(state)?.1, relative, source, title, month, body)?;
    kick();
    state.emit(CHANGED, Value::Null);
    Ok(())
}

/// Retire un fichier de la mémoire ; déjà absent, rien à faire.
pub fn drop_file(state: &AppState, relative: &str) -> AppResult<()> {
    crate::kernel::adapters::best_effort::missing_ok(std::fs::remove_file(files::inside(&folder_of(state)?.1, relative)?))?;
    kick();
    state.emit(CHANGED, Value::Null);
    Ok(())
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
                Value::String(text) if !text.trim().is_empty() => crate::kernel::text::shorten(text.trim(), 300),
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
        // Le dossier refuse l’écriture : la page Mémoire le dit, l’utilisateur ne croit pas que tout est noté.
        set_status(|status| status.error = Some(error.message));
        state.emit(CHANGED, Value::Null);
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
    let title = title.filter(|title| !title.trim().is_empty()).unwrap_or_else(|| crate::kernel::text::shorten(text.lines().next().unwrap_or_default().trim(), 80));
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

/// Un fichier texte produit par un module (une transcription, un rapport), gardé dans `fichiers/<module>/`. `text`, ou
/// `file` : l’identifiant d’un fichier du module. Rien n’est écrit tant que l’utilisateur n’a pas activé l’envoi pour ce
/// module et la mémoire : `status` dit pourquoi, sans erreur.
pub fn add_file(state: &AppState, subject: &Subject, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let module = subject.module.as_str();
    if space.module(module)?.memory.is_none() {
        return Err(AppError::new("Ce module n’envoie rien dans la mémoire : déclarez `memory` dans son `module.json`."));
    }
    let (settings, folder) = folder_of(state)?;
    let refused = |status: &str, reason: String| Ok(json!({ "saved": false, "status": status, "reason": reason }));
    if subject.examples {
        return refused("examples", crate::kernel::i18n::tr("Les données d’exemple ne vont pas dans la mémoire."));
    }
    // La mémoire se lit par tout agent, modèles publics compris : les données d’un module secret n’y vont pas.
    if state.port::<dyn Secrecy>().module_secret(state, module) {
        return refused("secret", crate::kernel::i18n::tr("Les données de ce module sont secrètes : elles ne vont pas dans la mémoire."));
    }
    if !settings.files.contains(module) {
        return refused("module-off", crate::kernel::i18n::tr("L’envoi dans la mémoire n’est pas activé dans les réglages de ce module."));
    }
    if settings.paused {
        return refused("paused", crate::kernel::i18n::tr("La mémoire est en pause."));
    }
    if !settings.active(module) {
        return refused("memory-off", crate::kernel::i18n::tr("La mémoire n’est pas activée pour ce module."));
    }

    let given: Option<String> = opt_arg(args, "name")?;
    let (stored_name, text) = match opt_arg::<String>(args, "file")? {
        Some(id) => {
            let (info, bytes) = state.port::<dyn ModuleData>().read(&space, module, &id)?;
            let text = String::from_utf8(bytes)
                .map_err(|_| AppError::new(format!("« {} » n’est pas un fichier texte : donnez son texte dans `text`.", info.name)))?;
            (Some(info.name), text)
        }
        None => (None, opt_arg::<String>(args, "text")?.unwrap_or_default()),
    };
    let name = given.or(stored_name).map(|name| name.trim().to_string()).unwrap_or_default();
    if name.is_empty() || name.chars().count() > 200 || name.chars().any(char::is_control) {
        return Err(AppError::new("Un fichier envoyé dans la mémoire a besoin d’un nom (200 caractères au plus)."));
    }
    if text.trim().is_empty() {
        return Err(AppError::new(format!("Le fichier « {name} » est vide.")));
    }
    if text.len() > MAX_FILE {
        return Err(AppError::new(format!("Le fichier « {name} » est trop long pour la mémoire (2 Mo au plus).")));
    }
    let entry = Entry {
        module: module.to_string(),
        kind: "fichier".into(),
        title: opt_arg::<String>(args, "title")?.filter(|title| !title.trim().is_empty()).unwrap_or_else(|| name.clone()),
        at: Local::now(),
        people: opt_arg(args, "people")?.unwrap_or_default(),
        project: opt_arg(args, "project")?,
        body: text,
        raw: None,
        source: "module".into(),
    };
    let (path, written) = files::write_module_file(&folder, &entry, &name)?;
    if written {
        kick();
        state.emit(CHANGED, Value::Null);
    }
    Ok(json!({ "saved": true, "status": if written { "saved" } else { "unchanged" }, "path": files::relative(&folder, &path) }))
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
            // Un fichier envoyé par un module : ses lignes du journal partent avec lui.
            if relative.starts_with(&format!("{}/", files::FILES_DIR)) {
                for journal in files::markdown_files(folder).into_iter().filter(|file| file.starts_with(&format!("{}/", files::JOURNAL_DIR))) {
                    let journal = folder.join(journal);
                    if files::rewrite_journal(folder, &journal, |line| line.detail.as_deref() == Some(relative.as_str()))? > 0 {
                        days.extend(journal.file_stem().map(|stem| stem.to_string_lossy().to_string()));
                    }
                }
            }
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
                // Un fichier envoyé ce jour-là, s’il n’a pas été remplacé depuis.
                let sent = folder.join(&detail);
                if detail.starts_with(&format!("{}/", files::FILES_DIR)) {
                    // Déjà retiré ou remplacé : rien à oublier. Illisible : l’oubli ne passe pas pour fait.
                    let content = match std::fs::read_to_string(&sent) {
                        Ok(content) => content,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(error) => return Err(error.into()),
                    };
                    if files::parse(&content).0.get("debut").and_then(files::Field::text).is_some_and(|start| start.starts_with(&day)) {
                        std::fs::remove_file(&sent)?;
                        removed += 1;
                    }
                } else if let Some(dir) = sent.parent().filter(|dir| dir.starts_with(folder.join(files::EVENTS_DIR))) {
                    // Un oubli compté sans être fait serait un mensonge : l’échec remonte.
                    crate::kernel::adapters::best_effort::missing_ok(std::fs::remove_dir_all(dir))?;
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
                let content = std::fs::read_to_string(&path)?;
                let (fields, _) = files::parse(&content);
                if fields.get("module").and_then(files::Field::text) == Some(module.as_str()) {
                    if let Some(dir) = path.parent() {
                        std::fs::remove_dir_all(dir)?;
                        removed += 1;
                    }
                }
            } else if relative.starts_with(&format!("{}/", files::FILES_DIR)) {
                let content = std::fs::read_to_string(&path)?;
                if files::parse(&content).0.get("module").and_then(files::Field::text) == Some(module.as_str()) {
                    std::fs::remove_file(&path)?;
                    removed += 1;
                }
            }
        }
    }
    for day in days {
        consolidate::reset_day(folder, &day)?;
        // La synthèse du jour sera réécrite sans ce qui a été oublié.
        crate::kernel::adapters::best_effort::missing_ok(std::fs::remove_file(folder.join(files::SYNTHESES_DIR).join("jours").join(format!("{day}.md"))))?;
    }
    Ok(removed)
}

/// Efface les textes bruts plus vieux que la durée de conservation ; la note de l’événement le signale.
pub fn purge_raw(folder: &Path, days: u32, today: chrono::NaiveDate) -> AppResult<usize> {
    let limit = today - chrono::Duration::days(days as i64);
    let mut purged = 0;
    for relative in files::markdown_files(folder).into_iter().filter(|file| file.ends_with("/brut.md")) {
        let path = folder.join(&relative);
        // Un texte brut illisible ne passe pas pour « à garder » : la durée de conservation doit s’appliquer.
        let content = std::fs::read_to_string(&path)?;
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

/// Le modèle des vecteurs : celui d’Alfred, service en ligne compris si l’utilisateur l’a permis à la mémoire ; sinon
/// seulement un modèle déjà installé sur cet ordinateur. Aucun téléchargement.
fn embedder(state: &AppState, settings: &Settings) -> Option<Arc<dyn Embedder>> {
    let embeddings = state.port::<dyn Embeddings>();
    let found = if settings.online { embeddings.embedder(state) } else { embeddings.local(state) };
    match found {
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
    let model = embedder(state, &settings);
    let indexed = index::update(&folder, model.as_deref());
    set_status(|status| {
        status.indexing = false;
        match &indexed {
            Ok(report) => {
                status.files = report.files;
                status.indexed_at = Some(crate::kernel::app_db::now());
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
        let writer = state.port::<dyn Engines>().memory_writer(state).ok().flatten().map(|remote| consolidate::RemoteWriter(state.port::<dyn Inference>(), remote));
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
                    status.consolidated_at = Some(crate::kernel::app_db::now());
                    status.writer_error = report.writer_error.clone();
                }
                Err(error) => status.error = Some(error.message.clone()),
            }
        });
    }
    state.emit(CHANGED, Value::Null);
}

/// Dit une fois à l’utilisateur que la mémoire est activée. Redit à chaque passage de la boucle, tant qu’aucune fenêtre
/// ne l’a montré (Alfred caché au démarrage, accueil en cours).
fn announce(state: &AppState) {
    if state.try_space().is_none() {
        return;
    }
    let Ok((settings, folder)) = folder_of(state) else { return };
    if !settings.announced && settings.any_active() {
        state.emit(ANNOUNCE, json!({ "folder": folder.to_string_lossy() }));
    }
}

/// Une recherche dans la mémoire a-t-elle des vecteurs à lire ? Sinon, le modèle ne se prépare pas pour elle.
pub fn has_vectors(state: &AppState) -> bool {
    folder_of(state).is_ok_and(|(settings, folder)| settings.any_active() && index::vector_model(&folder).is_ok_and(|model| model.is_some()))
}

pub fn start(state: Arc<AppState>) {
    crate::kernel::blocking::spawn(async move {
        let worker = state.clone();
        if let Ok(Err(error)) = tokio::task::spawn_blocking(move || settings::upgrade(&worker)).await {
            log::warn!("réglages de la mémoire non repris : {}", error.message);
        }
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
            let _ = tokio::task::spawn_blocking(move || {
                announce(&worker);
                tick(&worker, due);
            })
            .await;
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// Les sources réglables : les modules de l’espace, puis l’agent.
fn sources(state: &AppState, settings: &Settings) -> Vec<Value> {
    let mut list = Vec::new();
    let secret = state.port::<dyn Secrecy>().secret_modules(state);
    if let Some(space) = state.try_space() {
        for id in space.module_ids() {
            let name = space.module(&id).map(|manifest| manifest.name).ok().filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone());
            let secret = secret.contains(&id);
            list.push(json!({ "id": id, "name": name, "mode": settings.mode(&id), "noted": settings.noted(&id) && !secret, "active": settings.active(&id) && !secret, "secret": secret }));
        }
    }
    list.push(json!({ "id": AGENT_SOURCE, "name": "Notes de l’agent", "mode": settings.mode(AGENT_SOURCE), "noted": settings.noted(AGENT_SOURCE), "active": settings.active(AGENT_SOURCE) }));
    // Chaque agent est une source réglable (AP-9) : ses notes sont signées `agent:<id>`.
    for (id, name) in state.port::<dyn Roster>().memory_sources(state) {
        list.push(json!({ "id": id, "name": format!("Notes de l’agent {name}"), "mode": settings.mode(&id), "noted": settings.noted(&id), "active": settings.active(&id), "agent": true }));
    }
    list
}

fn overview(state: &AppState) -> AppResult<Value> {
    let (settings, folder) = folder_of(state)?;
    let status = status();
    // Un état abîmé n’est pas « jamais consolidé » : son erreur s’affiche tant qu’aucune autre n’est en cours.
    let (consolidated, state_error) = match consolidate::load_state(&folder) {
        Ok(state) => (state.consolidated_at, None),
        Err(error) => (String::new(), Some(error.message)),
    };
    Ok(json!({
        "settings": settings,
        // L’interrupteur général tel qu’il agit, même quand personne ne l’a écrit.
        "general": settings.general(),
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
            "error": status.error.or(state_error),
            "semanticError": status.semantic_error,
            "writerError": status.writer_error,
        },
    }))
}

/// Le modèle des vecteurs qui répondent dans la mémoire, s’il y en a.
pub fn vector_model(state: &AppState) -> AppResult<Option<String>> {
    index::vector_model(&folder_of(state)?.1)
}

/// Recherche, lecture et note : aussi les outils de l’agent (`agent_tools.rs`).
pub fn search(state: &AppState, args: &Value) -> AppResult<Value> {
    let (settings, folder) = folder_of(state)?;
    let query: String = opt_arg::<String>(args, "query")?.unwrap_or_default();
    let filters: index::Filters = serde_json::from_value(args.clone()).unwrap_or_default();
    let limit: usize = opt_arg(args, "limit")?.unwrap_or(20);
    if !folder.is_dir() {
        return Ok(json!({ "hits": [], "semanticError": null }));
    }
    let model = if query.trim().is_empty() { None } else { embedder(state, &settings) };
    index::search(&folder, &query, &filters, limit, model.as_deref())
}

pub fn read(state: &AppState, args: &Value) -> AppResult<Value> {
    let (_, folder) = folder_of(state)?;
    let relative: String = opt_arg::<String>(args, "path")?.unwrap_or_else(|| files::ROOT_INDEX.to_string());
    let path = files::inside(&folder, &relative)?;
    let content = std::fs::read_to_string(&path).map_err(|_| AppError::new(format!("« {relative} » n’existe pas dans la mémoire.")))?;
    // Un long fichier (une transcription) se lit par parties : `next` donne l’`offset` de la suite.
    let offset: usize = opt_arg(args, "offset")?.unwrap_or(0);
    let total = content.chars().count();
    let part: String = content.chars().skip(offset).take(READ_PART).collect();
    let next = Some(offset.saturating_add(READ_PART)).filter(|next| *next < total);
    Ok(json!({ "path": files::relative(&folder, &path), "content": part, "next": next }))
}

pub fn note(state: &AppState, module: &str, source: &str, args: &Value) -> AppResult<Value> {
    let entry = note_entry(module, source, args)?;
    let (settings, folder) = folder_of(state)?;
    match record(state, &entry)? {
        Some(path) => Ok(json!({ "saved": true, "path": files::relative(&folder, &path) })),
        None if state.port::<dyn Secrecy>().module_secret(state, module) => {
            Ok(json!({ "saved": false, "reason": crate::kernel::i18n::tr("Les données de ce module sont secrètes : elles ne vont pas dans la mémoire.") }))
        }
        None => Ok(not_saved(&settings)),
    }
}

/// Pourquoi une source n’est pas notée.
fn why_not(settings: &Settings) -> &'static str {
    if settings.paused {
        "La mémoire est en pause."
    } else if !settings.general() {
        "La mémoire est coupée."
    } else {
        "La mémoire est coupée pour cette source."
    }
}

/// Où l’utilisateur la rallume.
fn where_to_turn_on(settings: &Settings) -> &'static str {
    if settings.paused { "Réglages › Mémoire, « Reprendre »" } else { "Réglages › Mémoire" }
}

/// Rien n’est noté : la réponse dit pourquoi, et à l’agent quoi dire. Jamais une erreur.
fn not_saved(settings: &Settings) -> Value {
    json!({
        "saved": false,
        "reason": why_not(settings),
        "hint": format!("Rien n’est noté. Dis-le à l’utilisateur en une phrase, et où l’activer : {}. Ne lui dis pas que c’est noté.", where_to_turn_on(settings)),
    })
}

const COMMANDS: [&str; 15] = [
    "memory.overview",
    "memory.weeks",
    "memory.update",
    "memory.model",
    "memory.setModel",
    "memory.consolidate",
    "memory.search",
    "memory.read",
    "memory.note",
    "frame.memory.note",
    "frame.memory.addFile",
    "memory.forget",
    "memory.facts",
    "memory.facts.forget",
    "memory.facts.restore",
];

/// Note, ou non, ce que dit une source (un module, un agent), comme son interrupteur des Réglages (AP-165).
pub(crate) fn set_noted(state: &AppState, source: &str, noted: bool) -> AppResult<()> {
    settings::change(state, |settings| {
        settings.set_noted(source, noted);
        Ok(())
    })?;
    kick();
    state.emit(CHANGED, Value::Null);
    Ok(())
}

/// Toutes les commandes touchent la base, le disque ou le trousseau : elles passent hors des fils d’exécution.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let (worker, command, args) = (state.clone(), command.to_string(), args.clone());
    Some(crate::kernel::blocking::blocking(move || run(&worker, &command, &args)).await)
}

fn run(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "memory.overview" => overview(state),
        "memory.weeks" => Ok(serde_json::to_value(index::weeks(&folder_of(state)?.1, Local::now().date_naive()))?),
        "memory.update" => (|| {
            let (before, current) = settings::change(state, |settings| settings::apply(settings, args))?;
            // Un module exclu, ou la mémoire qui s’active : les synthèses suivent au prochain passage.
            if current.modules != before.modules || (current.any_active() && !before.any_active()) || current.folder != before.folder {
                background().consolidate.store(current.any_active(), Ordering::SeqCst);
            }
            if current.any_active() {
                std::fs::create_dir_all(settings::folder(state, &current))?;
            }
            kick();
            state.emit(CHANGED, Value::Null);
            if current.folder != before.folder {
                state.emit(facts::CHANGED, Value::Null);
            }
            overview(state)
        })(),
        "memory.facts" | "memory.facts.forget" | "memory.facts.restore" => facts::command(state, command, args),
        "memory.model" => state.port::<dyn Engines>().memory_model(state),
        "memory.setModel" => state.port::<dyn Engines>().set_memory_model(state, args),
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
            if subject.examples {
                return Ok(json!({ "saved": false, "reason": crate::kernel::i18n::tr("Les données d’exemple ne vont pas dans la mémoire.") }));
            }
            note(state, &subject.module, "module", args)
        })(),
        "frame.memory.addFile" => (|| add_file(state, &arg(args, "subject")?, args))(),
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
    use crate::accounts::clients::testing::test_state;

    /// La mémoire coupée, puis `patch`.
    fn use_folder(state: &AppState, folder: &Path, patch: Value) {
        let mut current = Settings { enabled: false, folder: Some(folder.to_string_lossy().to_string()), ..Default::default() };
        settings::apply(&mut current, &patch).unwrap();
        settings::save(state, &current).unwrap();
    }

    #[tokio::test]
    async fn nothing_is_written_while_memory_is_off() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        use_folder(&state, &folder, json!({}));
        capture_event(&state, "reunions", "terminee", &json!({ "titre": "Point budget" }));
        let saved = handle(&state, "memory.note", &json!({ "text": "Retiens ceci" })).await.unwrap().unwrap();
        assert_eq!((saved["saved"].as_bool(), saved["reason"].as_str()), (Some(false), Some("La mémoire est coupée.")));
        assert!(saved["hint"].as_str().unwrap().contains("Réglages › Mémoire"), "{saved}");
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
        let subject = crate::accounts::clients::testing::page_subject("tickets");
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

    fn stored_settings(state: &AppState) -> Vec<(String, String)> {
        let db = state.app_db.lock().unwrap();
        let mut statement = db.prepare("SELECT key, value FROM settings UNION ALL SELECT 'accord', CAST(count(*) AS TEXT) FROM grants ORDER BY 1").unwrap();
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// Activée d’office (AP-131), sans aucun réglage : elle note, et n’ouvre rien de ce qui est protégé.
    #[tokio::test]
    async fn memory_on_by_default_opens_nothing_private() {
        let (state, _dir) = test_state();
        let folder = settings::default_folder(&state);
        let space = state.space().unwrap();
        for (id, confidentiality) in [("coffre", "secret"), ("prive", ""), ("vocal", "")] {
            let manifest = crate::space::ModuleManifest { id: id.into(), confidentiality: confidentiality.into(), memory: Some(Default::default()), ..Default::default() };
            space.write_module(&manifest).unwrap();
        }
        // Rendu secret par l’utilisateur, chez lui.
        crate::accounts::clients::testing::invoke(&state, "ai.secret.setModule", json!({ "module": "prive", "secret": true })).await.unwrap();
        let before = stored_settings(&state);

        // Module secret : ni événement, ni note, ni fichier, même avec un réglage « toujours ».
        settings::change(&state, |settings| settings::apply(settings, &json!({ "module": "coffre", "mode": "toujours" }))).unwrap();
        for module in ["coffre", "prive"] {
            capture_event(&state, module, "ajout", &json!({ "titre": "Salaire de Léa", "texte": "4 200 €" }));
            let subject = crate::accounts::clients::testing::page_subject(module);
            let noted = handle(&state, "frame.memory.note", &json!({ "subject": subject, "text": "Salaire de Léa" })).await.unwrap().unwrap();
            assert_eq!(noted["saved"], false);
            assert!(noted["reason"].as_str().unwrap().contains("secrètes"), "{noted}");
            assert_eq!(send(&state, module, json!({ "name": "a.txt", "text": "x" })).await.unwrap()["status"], "secret");
        }
        // Une transcription ne part pas seule : « Envoyer dans la mémoire » reste éteint.
        assert_eq!(send(&state, "vocal", json!({ "name": "a.txt", "text": "x" })).await.unwrap()["status"], "module-off");
        // Données d’exemple.
        let examples = Subject { examples: true, ..crate::accounts::clients::testing::page_subject("vocal") };
        assert_eq!(handle(&state, "frame.memory.note", &json!({ "subject": examples, "text": "Faux" })).await.unwrap().unwrap()["saved"], false);
        assert!(!folder.exists(), "rien n’est écrit");
        let shown = overview(&state).unwrap()["sources"].clone();
        for source in shown.as_array().unwrap() {
            let secret = ["coffre", "prive"].contains(&source["id"].as_str().unwrap());
            assert_eq!((source["noted"].as_bool(), source["active"].as_bool()), (Some(!secret), Some(!secret)), "{source}");
        }

        // Un module ouvert est noté ; mots de passe et cartes sont masqués.
        capture_event(&state, "vocal", "fin", &json!({ "titre": "Point", "texte": "Mot de passe : azerty42\nCarte 4111 1111 1111 1111" }));
        let all: String = files::markdown_files(&folder).iter().map(|file| std::fs::read_to_string(folder.join(file)).unwrap()).collect();
        assert!(all.contains("Point") && !all.contains("azerty42") && !all.contains("4111 1111") && !all.contains("Léa"), "{all}");
        // Aucun autre réglage ni accord n’a bougé : réunions, micro, voix.
        let after: Vec<_> = stored_settings(&state).into_iter().filter(|(key, _)| key != "memory.settings").collect();
        assert_eq!(after, before);
    }

    /// Le modèle de langage réglé dans Alfred ne range pas la mémoire tant que l’utilisateur ne l’a pas choisi pour elle.
    #[tokio::test]
    async fn no_online_model_works_for_the_memory_until_the_user_chooses_it() {
        let (state, _dir) = test_state();
        let invoke = |command: &'static str, args: Value| {
            let state = state.clone();
            async move { crate::accounts::clients::testing::invoke(&state, command, args).await.unwrap() }
        };
        let service = |model: &str| json!({ "baseUrl": "https://ia.exemple.invalid/v1", "model": model });
        invoke("ai.setProvider", json!({ "capability": "llm", "mode": "remote", "remote": service("payant") })).await;
        invoke("ai.setProvider", json!({ "capability": "embeddings", "mode": "remote", "remote": service("vecteurs") })).await;
        let at_work = |state: &Arc<AppState>| {
            let state = state.clone();
            crate::kernel::blocking::blocking(move || {
                let settings = settings::load(&state)?;
                let writer = crate::ai::ai_providers::memory_writer(&state)?.map(|remote| remote.model);
                Ok((writer, embedder(&state, &settings).map(|embedder| embedder.model().to_string())))
            })
        };
        // Un modèle déjà installé sur ce poste peut servir ; le service en ligne, non.
        let (writer, vectors) = at_work(&state).await.unwrap();
        assert_eq!(writer, None);
        assert!(vectors.is_none_or(|model| !model.contains("vecteurs")));
        assert_eq!(invoke("memory.model", json!({})).await["ready"], false);
        // « Comme Alfred », choisi pour la mémoire : le sien sert.
        invoke("ai.setModuleProvider", json!({ "module": "_memoire", "capability": "llm", "mode": "auto" })).await;
        let (writer, vectors) = at_work(&state).await.unwrap();
        assert_eq!(writer.as_deref(), Some("payant"));
        assert!(vectors.is_some_and(|model| model.contains("vecteurs")));
        assert_eq!(invoke("memory.model", json!({})).await["ready"], true);
    }

    /// Le message d’activation : tant qu’il n’est pas passé, puis plus jamais.
    #[tokio::test]
    async fn the_user_is_told_once_that_memory_is_on() {
        let (state, _dir) = test_state();
        let mut events = state.events.subscribe();
        let told = |events: &mut tokio::sync::broadcast::Receiver<crate::kernel::events::AppEvent>| {
            let mut found = Vec::new();
            while let Ok(event) = events.try_recv() {
                if event.name == ANNOUNCE {
                    found.push(event.payload["folder"].as_str().unwrap().to_string());
                }
            }
            found
        };
        announce(&state);
        announce(&state);
        let folder = settings::default_folder(&state).to_string_lossy().to_string();
        assert_eq!(told(&mut events), [folder.clone(), folder], "redit tant qu’aucune fenêtre ne l’a montré");
        assert!(!settings::default_folder(&state).exists(), "le dire ne crée rien");
        handle(&state, "memory.update", &json!({ "announced": true })).await.unwrap().unwrap();
        announce(&state);
        assert!(told(&mut events).is_empty());
        assert!(settings::load(&state).unwrap().active("agent"), "le lire ne coupe rien");
    }

    /// Une mémoire vide, activée d’office, ne prépare aucun modèle.
    #[test]
    fn an_empty_memory_loads_no_model() {
        let (state, _dir) = test_state();
        assert!(settings::load(&state).unwrap().any_active() && !has_vectors(&state));
    }

    /// Ce que coûte la mémoire activée d’office, sur des notes inventées.
    /// `ESSAI_NOTES=2000 cargo test --lib memory::tests::what_memory_costs -- --ignored --nocapture --exact`.
    #[test]
    #[ignore = "mesure : écrit deux mille notes inventées dans un dossier temporaire"]
    fn what_memory_costs() {
        let count: usize = std::env::var("ESSAI_NOTES").ok().and_then(|text| text.parse().ok()).unwrap_or(2000);
        let (state, _dir) = test_state();
        let settings = settings::load(&state).unwrap();
        let timed = |what: &str, work: &mut dyn FnMut()| {
            let started = Instant::now();
            work();
            println!("## {what} : {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
        };
        timed("premier passage, mémoire vide", &mut || tick(&state, true));
        let folder = settings::default_folder(&state);
        println!("## dossier créé par ce passage : {}", folder.exists());
        let today = Local::now();
        timed(&format!("écrire {count} notes"), &mut || {
            for n in 0..count {
                let at = today - chrono::Duration::days((n % 90) as i64 + 1);
                let body = format!("Compte rendu inventé numéro {n}. Le lot {} avance, la livraison {} attend une réponse du fournisseur. ", n % 17, n % 31).repeat(8);
                files::write_entry(&folder, &Entry { at, ..entry_from_event("reunions", "fin", "", &json!({ "titre": format!("Point {n}"), "texte": body })) }).unwrap();
            }
        });
        timed("premier index, sans vecteurs", &mut || drop(index::update(&folder, None).unwrap()));
        timed("passage sans rien de nouveau", &mut || drop(index::update(&folder, None).unwrap()));
        timed("synthèses de 90 jours, sans modèle", &mut || drop(consolidate::run(&folder, &settings, None, today.date_naive(), &|| false).unwrap()));
        timed("index après les synthèses", &mut || drop(index::update(&folder, None).unwrap()));
        timed("synthèses, rien de nouveau", &mut || drop(consolidate::run(&folder, &settings, None, today.date_naive(), &|| false).unwrap()));
        files::write_entry(&folder, &Entry { at: today, ..entry_from_event("reunions", "fin", "", &json!({ "titre": "Une de plus", "texte": "ok" })) }).unwrap();
        timed("une note de plus", &mut || drop(index::update(&folder, None).unwrap()));
        timed("une recherche", &mut || drop(index::search(&folder, "fournisseur livraison", &Default::default(), 10, None).unwrap()));
        println!("## consigne d’un agent : {} caractères", facts::context(&state, "agent").unwrap().chars().count());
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

    #[cfg(unix)]
    #[test]
    fn a_forgotten_event_that_cannot_be_removed_is_an_error_not_a_count() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let at = Local::now();
        let note = files::write_entry(folder, &Entry { at, ..entry_from_event("finances", "virement", "", &json!({ "titre": "Virement", "texte": "1 000 €" })) }).unwrap();
        let month = note.parent().unwrap().parent().unwrap().to_path_buf();
        std::fs::set_permissions(&month, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = forget(folder, &json!({ "day": files::day_id(at.date_naive()) }));
        std::fs::set_permissions(&month, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Le dossier de l’événement reste : l’oubli n’est pas compté comme fait.
        assert!(result.is_err(), "{result:?}");
        assert!(note.parent().unwrap().is_dir());
    }

    fn declare_memory(state: &AppState, module: &str) {
        let manifest = crate::space::ModuleManifest { id: module.into(), memory: Some(Default::default()), ..Default::default() };
        state.space().unwrap().write_module(&manifest).unwrap();
    }

    async fn send(state: &Arc<AppState>, module: &str, args: Value) -> AppResult<Value> {
        let mut args = args;
        args["subject"] = json!(crate::accounts::clients::testing::page_subject(module));
        handle(state, "frame.memory.addFile", &args).await.unwrap()
    }

    #[tokio::test]
    async fn a_module_file_waits_for_both_switches() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        declare_memory(&state, "vocal");
        let file = json!({ "name": "note.txt", "text": "Bonjour" });
        for (patch, status) in [
            (json!({ "enabled": true }), "module-off"),
            (json!({ "module": "vocal", "files": true }), "memory-off"),
            (json!({ "enabled": true, "paused": true, "module": "vocal", "files": true }), "paused"),
            (json!({ "enabled": true, "module": "vocal", "files": true, "mode": "jamais" }), "memory-off"),
        ] {
            use_folder(&state, &folder, patch);
            let refused = send(&state, "vocal", file.clone()).await.unwrap();
            assert_eq!((refused["saved"].as_bool(), refused["status"].as_str()), (Some(false), Some(status)), "{refused}");
            assert!(!refused["reason"].as_str().unwrap().is_empty());
        }
        assert!(!folder.exists());

        // Un module qui ne déclare rien n’a pas de réglage à activer : c’est une erreur de son code.
        state.space().unwrap().write_module(&crate::space::ModuleManifest { id: "muet".into(), ..Default::default() }).unwrap();
        assert!(send(&state, "muet", file.clone()).await.unwrap_err().message.contains("module.json"));

        // Un module aux données secrètes : jamais, même avec les deux interrupteurs.
        let secret = crate::space::ModuleManifest { id: "coffre".into(), confidentiality: "secret".into(), memory: Some(Default::default()), ..Default::default() };
        state.space().unwrap().write_module(&secret).unwrap();
        use_folder(&state, &folder, json!({ "enabled": true, "module": "coffre", "files": true }));
        assert_eq!(send(&state, "coffre", file.clone()).await.unwrap()["status"], "secret");

        // Des données d’exemple n’entrent jamais.
        use_folder(&state, &folder, json!({ "enabled": true, "module": "vocal", "files": true }));
        let subject = Subject { examples: true, ..crate::accounts::clients::testing::page_subject("vocal") };
        assert_eq!(add_file(&state, &subject, &file).unwrap()["status"], "examples");
        assert!(!folder.exists());
    }

    /// Voulu par l’utilisateur : mémoire désactivée, réglage du module activé → l’envoi ne fait rien du tout.
    #[tokio::test]
    async fn with_memory_turned_off_a_module_that_sends_files_writes_nothing() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        declare_memory(&state, "vocal");
        use_folder(&state, &folder, json!({ "enabled": true, "module": "vocal", "files": true }));
        assert_eq!(send(&state, "vocal", json!({ "name": "avant.txt", "text": "avant" })).await.unwrap()["saved"], true);
        let before = files::markdown_files(&folder);
        let journal = files::journal_lines(&folder, Local::now().date_naive());

        let view = handle(&state, "memory.update", &json!({ "enabled": false })).await.unwrap().unwrap();
        assert_eq!((view["settings"]["enabled"].as_bool(), &view["settings"]["files"]), (Some(false), &json!(["vocal"])));
        let refused = send(&state, "vocal", json!({ "name": "apres.txt", "text": "après" })).await.unwrap();
        assert_eq!((refused["saved"].as_bool(), refused["status"].as_str()), (Some(false), Some("memory-off")));
        // Un fichier déjà envoyé n’est pas remplacé non plus.
        assert_eq!(send(&state, "vocal", json!({ "name": "avant.txt", "text": "changé" })).await.unwrap()["saved"], false);
        assert_eq!(files::markdown_files(&folder), before);
        assert_eq!(files::journal_lines(&folder, Local::now().date_naive()), journal);
        assert!(std::fs::read_to_string(folder.join("fichiers/vocal/avant-txt.md")).unwrap().contains("avant\n"));
    }

    #[tokio::test]
    async fn a_module_file_is_kept_found_replaced_and_forgotten() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        declare_memory(&state, "vocal");
        use_folder(&state, &folder, json!({ "enabled": true, "module": "vocal", "files": true }));
        let today = Local::now().date_naive();

        let saved = send(&state, "vocal", json!({ "name": "Point éolien.txt", "title": "Point éolien", "text": "Le parc ouvre en mars.", "people": ["Marie"] })).await.unwrap();
        assert_eq!((saved["status"].as_str(), saved["path"].as_str()), (Some("saved"), Some("fichiers/vocal/point-eolien-txt.md")), "{saved}");
        let path = saved["path"].as_str().unwrap().to_string();
        assert_eq!(files::journal_lines(&folder, today)[0].detail.as_deref(), Some(path.as_str()));
        index::update(&folder, None).unwrap();
        let found = handle(&state, "memory.search", &json!({ "query": "parc", "kind": "fichier" })).await.unwrap().unwrap();
        assert_eq!(found["hits"][0]["path"], path, "{found:#}");

        // Le même contenu n’écrit rien ; un contenu nouveau remplace le fichier ; un nom voisin a le sien.
        let same = json!({ "name": "Point éolien.txt", "title": "Point éolien", "text": "Le parc ouvre en mars.", "people": ["Marie"] });
        assert_eq!(send(&state, "vocal", same).await.unwrap()["status"], "unchanged");
        assert_eq!(files::journal_lines(&folder, today).len(), 1);
        let changed = send(&state, "vocal", json!({ "name": "Point éolien.txt", "text": "Le parc ouvre en avril." })).await.unwrap();
        assert_eq!((changed["status"].as_str(), changed["path"].as_str()), (Some("saved"), Some(path.as_str())));
        assert!(std::fs::read_to_string(folder.join(&path)).unwrap().contains("avril"));
        let other = send(&state, "vocal", json!({ "name": "point-eolien.txt", "text": "Autre" })).await.unwrap();
        assert_eq!(other["path"], "fichiers/vocal/point-eolien-txt-2.md");

        // La conservation des textes bruts ne l’efface pas.
        assert_eq!(purge_raw(&folder, 1, today + chrono::Duration::days(400)).unwrap(), 0);

        // Oublier le fichier retire ses lignes du journal ; oublier le module retire le reste.
        assert_eq!(forget(&folder, &json!({ "path": path })).unwrap(), 1);
        assert!(files::journal_lines(&folder, today).iter().all(|line| line.detail.as_deref() != Some(path.as_str())));
        assert_eq!(forget(&folder, &json!({ "module": "vocal" })).unwrap(), 1);
        assert!(files::markdown_files(&folder).is_empty());
        send(&state, "vocal", json!({ "name": "a.txt", "text": "x" })).await.unwrap();
        assert_eq!(forget(&folder, &json!({ "day": files::day_id(today) })).unwrap(), 2);
        assert!(files::markdown_files(&folder).is_empty());
    }

    #[tokio::test]
    async fn a_module_sends_a_stored_text_file_and_a_long_one_is_read_in_parts() {
        let (state, dir) = test_state();
        let folder = dir.path().join("memoire");
        declare_memory(&state, "vocal");
        use_folder(&state, &folder, json!({ "enabled": true, "module": "vocal", "files": true }));
        let space = state.space().unwrap();
        let text = format!("{}fin", "é".repeat(READ_PART));
        let stored = crate::functions::module_files::save(&space, "vocal", "long.txt", None, text.as_bytes()).unwrap();
        let saved = send(&state, "vocal", json!({ "file": stored.id })).await.unwrap();
        let first = read(&state, &json!({ "path": saved["path"] })).unwrap();
        let rest = read(&state, &json!({ "path": saved["path"], "offset": first["next"] })).unwrap();
        assert!(rest["content"].as_str().unwrap().trim_end().ends_with("fin") && rest["next"].is_null(), "{rest}");

        // Ni le fichier d’un autre module, ni un binaire, ni un fichier sans nom, vide ou trop long.
        let foreign = crate::functions::module_files::save(&space, "autre", "a.txt", None, b"a").unwrap();
        assert!(send(&state, "vocal", json!({ "file": foreign.id })).await.is_err());
        let binary = crate::functions::module_files::save(&space, "vocal", "a.wav", None, &[0xff, 0xfe, 0x00]).unwrap();
        assert!(send(&state, "vocal", json!({ "file": binary.id })).await.unwrap_err().message.contains("fichier texte"));
        assert!(send(&state, "vocal", json!({ "text": "x" })).await.is_err());
        assert!(send(&state, "vocal", json!({ "name": "a.txt", "text": " " })).await.is_err());
        assert!(send(&state, "vocal", json!({ "name": "a.txt", "text": "x".repeat(MAX_FILE + 1) })).await.is_err());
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
