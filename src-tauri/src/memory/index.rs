//! Index de la mémoire, sans base : tout est rangé dans `.index/` du dossier et se reconstruit à partir des fichiers.
//!
//! - `manifeste.json` : chemin, empreinte, date de modification et front-matter de chaque fichier. Seuls les fichiers
//!   changés sont relus ; les filtres (date, module, personne, projet) se font à partir de lui.
//! - `plein-texte/` : l’index Tantivy (mots-clés, racinisation française, accents ignorés).
//! - `vecteurs.json` : les vecteurs des passages, par le modèle de la recherche par le sens d’Alfred
//!   (`module_semantic::embedder`), quand il y en a un. Un nouveau modèle prépare les siens dans
//!   `vecteurs-suivants.json` ; les anciens répondent jusqu’à la fin, tant que leur modèle est installé.
//! - `_index.md` dans chaque dossier : une ligne par fichier (date, titre, module, résumé), pour l’utilisateur et
//!   l’agent.
//!
//! Une recherche filtre, puis classe : le sens d’abord, avec un bonus pour les mots exacts et la date (`rank`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{Schema, TextFieldIndexing, TextOptions, Value as _, STORED, STRING};
use tantivy::tokenizer::{AsciiFoldingFilter, Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, Stemmer, TextAnalyzer, TokenStream as _};
use tantivy::{doc, Index, IndexWriter, TantivyDocument, Term};

use super::files::{self, Field, CACHE_DIR, EVENTS_DIR, FOLDER_INDEX};
use crate::kernel::error::{AppError, AppResult};
use crate::functions::api::Embedder;

const MANIFEST: &str = "manifeste.json";
const FULL_TEXT: &str = "plein-texte";
const VECTORS: &str = "vecteurs.json";
/// Les vecteurs du nouveau modèle, tant qu’ils ne sont pas tous là.
const NEXT_VECTORS: &str = "vecteurs-suivants.json";
const TOKENIZER: &str = "fr_memoire";
/// Version du format des caches : une autre version les reconstruit en entier.
const VERSION: u32 = 1;
/// Longueur d’un passage pour les vecteurs.
const CHUNK: usize = 1_500;

/// Un index à la fois par processus : la boucle de fond et une recherche ne s’ouvrent pas l’index en écriture ensemble.
/// Jamais tenu pendant le calcul des vecteurs, qui peut durer des minutes sans carte graphique.
static LOCK: Mutex<()> = Mutex::new(());
/// Une mise à jour à la fois, du début à la fin ; une recherche ne l’attend pas.
static UPDATE: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FileMeta {
    pub hash: String,
    pub mtime: u64,
    pub size: u64,
    pub kind: String,
    pub title: String,
    /// Date (`AAAA-MM-JJ`) : `debut` ou `date` du front-matter, sinon celle du nom du fichier.
    pub date: String,
    pub module: String,
    pub people: Vec<String>,
    pub project: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub version: u32,
    pub files: BTreeMap<String, FileMeta>,
    pub indexed_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Chunk {
    path: String,
    /// Vecteur en f32 petit-boutiste, en base64.
    vector: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Vectors {
    version: u32,
    model: String,
    chunks: Vec<Chunk>,
}

/// Ce qu’une mise à jour a fait.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub files: usize,
    pub changed: usize,
    pub removed: usize,
    pub embedded: usize,
    /// La recherche par le sens n’a pas pu se mettre à jour (le modèle manque ou a échoué).
    pub semantic_error: Option<String>,
}

fn cache(folder: &Path) -> PathBuf {
    folder.join(CACHE_DIR)
}

pub fn load_manifest(folder: &Path) -> Manifest {
    fs::read_to_string(cache(folder).join(MANIFEST))
        .ok()
        .and_then(|text| serde_json::from_str::<Manifest>(&text).ok())
        .filter(|manifest| manifest.version == VERSION)
        .unwrap_or_default()
}

/// Semaines montrées dans les Réglages : un an.
pub const WEEKS: usize = 52;

/// Ce que la mémoire garde, semaine par semaine, de la plus ancienne à celle qui finit aujourd’hui.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Weeks {
    /// Notes, événements et fichiers. Les synthèses n’y sont pas : Alfred les écrit lui-même.
    pub notes: Vec<usize>,
    /// Textes complets encore gardés.
    pub raw: Vec<usize>,
}

/// Compte par le manifeste : aucun fichier de la mémoire n’est relu.
pub fn weeks(folder: &Path, today: chrono::NaiveDate) -> Weeks {
    let mut weeks = Weeks { notes: vec![0; WEEKS], raw: vec![0; WEEKS] };
    for (path, meta) in &load_manifest(folder).files {
        let Ok(date) = chrono::NaiveDate::parse_from_str(&meta.date, "%Y-%m-%d") else { continue };
        let Ok(age) = usize::try_from((today - date).num_days()) else { continue };
        let Some(slot) = (WEEKS - 1).checked_sub(age / 7) else { continue };
        if path.ends_with("/brut.md") {
            weeks.raw[slot] += 1;
        } else if !path.starts_with("syntheses/") {
            weeks.notes[slot] += 1;
        }
    }
    weeks
}

fn remove_file(path: &Path) -> AppResult<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn save_json(path: &Path, value: &impl Serialize) -> AppResult<()> {
    files::write_atomic(path, &serde_json::to_string(value)?)
}

fn hash(content: &[u8]) -> String {
    crate::kernel::hex::encode(&Sha256::digest(content)[..12])
}

fn modified(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|duration| duration.as_millis() as u64).unwrap_or(0)
}

/// Date d’un fichier : son front-matter, sinon un `AAAA-MM-JJ` dans son chemin.
fn date_of(relative: &str, fields: &BTreeMap<String, Field>) -> String {
    for key in ["debut", "date"] {
        if let Some(text) = fields.get(key).and_then(Field::text) {
            if text.len() >= 10 && text.is_char_boundary(10) {
                return text[..10].to_string();
            }
        }
    }
    let bytes = relative.as_bytes();
    (0..bytes.len().saturating_sub(9))
        .find(|&start| {
            // Un nom accentué : `start` peut tomber au milieu d’une lettre.
            let Some(part) = relative.get(start..start + 10) else { return false };
            part.chars().enumerate().all(|(index, character)| if index == 4 || index == 7 { character == '-' } else { character.is_ascii_digit() })
        })
        .map(|start| relative[start..start + 10].to_string())
        .unwrap_or_default()
}

fn meta_of(relative: &str, content: &str, hash: String, file: &fs::Metadata) -> FileMeta {
    let (fields, body) = files::parse(content);
    let text = |key: &str| fields.get(key).and_then(Field::text).unwrap_or_default().to_string();
    let title = fields
        .get("titre")
        .and_then(Field::text)
        .map(str::to_string)
        .or_else(|| files::title_of(body))
        .unwrap_or_else(|| relative.rsplit('/').next().unwrap_or(relative).trim_end_matches(".md").to_string());
    FileMeta {
        hash,
        mtime: modified(file),
        size: file.len(),
        kind: text("type"),
        title,
        date: date_of(relative, &fields),
        module: text("module"),
        people: fields.get("personnes").map(Field::list).unwrap_or_default().iter().map(|name| crate::kernel::space::slug(name)).collect(),
        project: text("projet"),
        summary: files::summary_of(body, 140),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tantivy
// ---------------------------------------------------------------------------------------------------------------

struct FullText {
    index: Index,
    path: tantivy::schema::Field,
    title: tantivy::schema::Field,
    body: tantivy::schema::Field,
}

fn schema() -> Schema {
    let mut builder = Schema::builder();
    let text = TextOptions::default().set_indexing_options(
        TextFieldIndexing::default().set_tokenizer(TOKENIZER).set_index_option(tantivy::schema::IndexRecordOption::WithFreqsAndPositions),
    );
    builder.add_text_field("path", STRING | STORED);
    builder.add_text_field("title", text.clone());
    builder.add_text_field("body", text);
    builder.build()
}

fn analyzer() -> TextAnalyzer {
    TextAnalyzer::builder(SimpleTokenizer::default())
        .filter(RemoveLongFilter::limit(40))
        .filter(LowerCaser)
        .filter(Stemmer::new(Language::French))
        .filter(AsciiFoldingFilter)
        .build()
}

fn tantivy_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Index de la mémoire : {error}"))
}

/// Attente du verrou de l’index. [`LOCK`] garde un seul écrivain ici, mais un programme lancé pendant une écriture hérite
/// du fichier verrouillé et le garde un court instant après elle.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

fn writer(index: &Index) -> AppResult<IndexWriter<TantivyDocument>> {
    let started = std::time::Instant::now();
    loop {
        match index.writer(30_000_000) {
            Err(tantivy::TantivyError::LockFailure(tantivy::directory::error::LockError::LockBusy, _)) if started.elapsed() < LOCK_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            writer => return writer.map_err(tantivy_error),
        }
    }
}

/// Ouvre l’index plein texte ; `fresh` : il vient d’être créé (tout est à indexer).
fn open_full_text(folder: &Path) -> AppResult<(FullText, bool)> {
    let dir = cache(folder).join(FULL_TEXT);
    let opened = if dir.join("meta.json").is_file() { Index::open_in_dir(&dir).ok().filter(|index| index.schema() == schema()) } else { None };
    let (index, fresh) = match opened {
        Some(index) => (index, false),
        None => {
            crate::kernel::adapters::best_effort::missing_ok(fs::remove_dir_all(&dir))?;
            fs::create_dir_all(&dir)?;
            (Index::create_in_dir(&dir, schema()).map_err(tantivy_error)?, true)
        }
    };
    index.tokenizers().register(TOKENIZER, analyzer());
    let schema = index.schema();
    let field = |name: &str| schema.get_field(name).map_err(tantivy_error);
    Ok((FullText { path: field("path")?, title: field("title")?, body: field("body")?, index }, fresh))
}

// ---------------------------------------------------------------------------------------------------------------
// Vecteurs
// ---------------------------------------------------------------------------------------------------------------

fn encode(vector: &[f32]) -> String {
    let bytes: Vec<u8> = vector.iter().flat_map(|value| value.to_le_bytes()).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn decode(text: &str) -> Vec<f32> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

/// Les passages d’un texte : découpé par titres, puis par longueur.
fn chunks_of(title: &str, body: &str) -> Vec<String> {
    let mut sections: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in body.lines() {
        if line.starts_with('#') && !current.trim().is_empty() {
            sections.push(std::mem::take(&mut current));
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        sections.push(current);
    }
    let mut chunks = Vec::new();
    for section in sections {
        let chars: Vec<char> = section.chars().collect();
        for part in chars.chunks(CHUNK) {
            let text: String = part.iter().collect();
            if !text.trim().is_empty() {
                chunks.push(format!("{title}\n{}", text.trim()));
            }
        }
    }
    chunks.truncate(24);
    chunks
}

/// Les vecteurs d’un fichier du cache ; aucun s’il manque, s’il est abîmé ou d’une autre version.
fn load_vectors(folder: &Path, file: &str) -> Vectors {
    fs::read_to_string(cache(folder).join(file))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|vectors: &Vectors| vectors.version == VERSION)
        .unwrap_or_default()
}

/// Le modèle des vecteurs qui répondent, lu dans les premiers octets du cache (il pèse vite plusieurs mégaoctets).
pub fn vector_model(folder: &Path) -> AppResult<Option<String>> {
    use std::io::Read as _;
    let file = match fs::File::open(cache(folder).join(VECTORS)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut head = Vec::new();
    file.take(400).read_to_end(&mut head)?;
    let head = String::from_utf8_lossy(&head);
    let model = head.split_once("\"model\"").and_then(|(_, rest)| rest.split('"').nth(1)).unwrap_or_default();
    Ok(Some(model.to_string()).filter(|model| !model.is_empty()))
}

/// Les vecteurs de notes (chemin, contenu), et l’erreur qui a arrêté le calcul. Une note à moitié calculée passerait
/// pour faite : elle n’est pas rendue et attend le prochain passage.
fn vectors_of(notes: &[(String, String)], manifest: &Manifest, embedder: &dyn Embedder) -> (Vec<Chunk>, Option<String>) {
    let mut passages: Vec<(&String, String)> = Vec::new();
    for (path, content) in notes {
        let (_, body) = files::parse(content);
        let title = manifest.files.get(path).map(|meta| meta.title.as_str()).unwrap_or_default();
        passages.extend(chunks_of(title, body).into_iter().map(|text| (path, text)));
    }
    let mut computed: Vec<Chunk> = Vec::new();
    for batch in passages.chunks(16) {
        let texts: Vec<String> = batch.iter().map(|(_, text)| text.clone()).collect();
        match embedder.embed(&texts, false) {
            Ok(found) => computed.extend(batch.iter().zip(found).map(|((path, _), vector)| Chunk { path: path.to_string(), vector: encode(&vector) })),
            Err(error) => {
                if let Some((unfinished, _)) = passages.get(computed.len()) {
                    computed.retain(|chunk| &chunk.path != *unfinished);
                }
                return (computed, Some(error.message));
            }
        }
    }
    (computed, None)
}

fn cosine(left: &[f32], right: &[f32]) -> f32 {
    if left.len() != right.len() || left.is_empty() {
        return 0.0;
    }
    let dot: f32 = left.iter().zip(right).map(|(a, b)| a * b).sum();
    let norm = |vector: &[f32]| vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    let product = norm(left) * norm(right);
    if product == 0.0 { 0.0 } else { dot / product }
}

// ---------------------------------------------------------------------------------------------------------------
// Mise à jour
// ---------------------------------------------------------------------------------------------------------------

/// Le dossier dont `_index.md` liste ce fichier : le mois pour un événement (`evenements/AAAA/MM`), sinon son dossier.
fn index_dir(relative: &str) -> Option<String> {
    let parts: Vec<&str> = relative.split('/').collect();
    if parts.len() < 2 {
        return None;
    }
    if parts[0] == EVENTS_DIR && parts.len() >= 5 {
        return Some(parts[..3].join("/"));
    }
    Some(parts[..parts.len() - 1].join("/"))
}

/// Réécrit `_index.md` des dossiers touchés.
fn write_folder_indexes(folder: &Path, manifest: &Manifest, dirs: &BTreeSet<String>) -> AppResult<()> {
    for dir in dirs {
        let mut rows: Vec<(&String, &FileMeta)> =
            manifest.files.iter().filter(|(path, meta)| index_dir(path).as_deref() == Some(dir.as_str()) && meta.kind != "brut").collect();
        let path = folder.join(dir).join(FOLDER_INDEX);
        if rows.is_empty() {
            crate::kernel::adapters::best_effort::missing_ok(fs::remove_file(&path))?;
            continue;
        }
        rows.sort_by(|left, right| right.1.date.cmp(&left.1.date).then_with(|| right.0.cmp(left.0)));
        let mut text = format!("# {dir}\n\n_Index tenu par Alfred : il se réécrit tout seul._\n\n");
        for (relative, meta) in rows {
            let link = relative.strip_prefix(&format!("{dir}/")).unwrap_or(relative);
            let mut line = format!("- {}[{}]({link})", if meta.date.is_empty() { String::new() } else { format!("{} · ", meta.date) }, meta.title);
            if !meta.module.is_empty() {
                line.push_str(&format!(" · {}", meta.module));
            }
            if !meta.summary.is_empty() && meta.summary != meta.title {
                line.push_str(&format!(" · {}", meta.summary));
            }
            text.push_str(&line);
            text.push('\n');
        }
        if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            files::write_atomic(&path, &text)?;
        }
    }
    Ok(())
}

/// Met l’index à jour : relit les fichiers changés, retire ceux qui ont disparu. `embedder` : le modèle de la recherche
/// par le sens, s’il y en a un.
pub fn update(folder: &Path, embedder: Option<&dyn Embedder>) -> AppResult<Report> {
    let _update = UPDATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !folder.is_dir() {
        return Ok(Report::default());
    }
    let mut manifest = load_manifest(folder);
    let (full_text, fresh) = open_full_text(folder)?;
    if fresh {
        manifest.files.clear();
    }
    let mut vectors = load_vectors(folder, VECTORS);
    let rebuild_vectors = embedder.is_some_and(|embedder| embedder.model() != vectors.model);
    // Un autre modèle : l’ancien index répond, et suit les changements, jusqu’à la fin du nouveau.
    let mut former = None;
    if let Some(embedder) = embedder.filter(|_| rebuild_vectors) {
        let started = Some(load_vectors(folder, NEXT_VECTORS)).filter(|next| next.model == embedder.model());
        let next = started.unwrap_or_else(|| Vectors { version: VERSION, model: embedder.model().to_string(), chunks: Vec::new() });
        let old = std::mem::replace(&mut vectors, next);
        former = if old.chunks.is_empty() { None } else { embedder.former(&old.model).map(|model| (model, old)) };
    }
    let embedded_paths: BTreeSet<String> = vectors.chunks.iter().map(|chunk| chunk.path.clone()).collect();

    let present = files::markdown_files(folder);
    let mut changed: Vec<(String, String)> = Vec::new();
    let mut report = Report { files: present.len(), ..Default::default() };
    let mut touched_dirs = BTreeSet::new();
    let mut next = BTreeMap::new();
    for relative in &present {
        let path = folder.join(relative);
        let Ok(file) = fs::metadata(&path) else { continue };
        let known = manifest.files.get(relative);
        if let Some(known) = known.filter(|known| known.mtime == modified(&file) && known.size == file.len()) {
            next.insert(relative.clone(), known.clone());
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else { continue };
        let digest = hash(content.as_bytes());
        let meta = meta_of(relative, &content, digest.clone(), &file);
        if known.is_some_and(|known| known.hash == digest) {
            next.insert(relative.clone(), meta);
            continue;
        }
        if let Some(dir) = index_dir(relative) {
            touched_dirs.insert(dir);
        }
        changed.push((relative.clone(), content));
        next.insert(relative.clone(), meta);
    }
    let removed: Vec<String> = manifest.files.keys().filter(|path| !next.contains_key(*path)).cloned().collect();
    for path in &removed {
        if let Some(dir) = index_dir(path) {
            touched_dirs.insert(dir);
        }
    }
    report.changed = changed.len();
    report.removed = removed.len();

    if !changed.is_empty() || !removed.is_empty() {
        let mut writer: IndexWriter<TantivyDocument> = writer(&full_text.index)?;
        for path in removed.iter().chain(changed.iter().map(|(path, _)| path)) {
            writer.delete_term(Term::from_field_text(full_text.path, path));
        }
        for (path, content) in &changed {
            let (_, body) = files::parse(content);
            let title = next.get(path).map(|meta| meta.title.clone()).unwrap_or_default();
            writer
                .add_document(doc!(full_text.path => path.as_str(), full_text.title => title, full_text.body => body))
                .map_err(tantivy_error)?;
        }
        writer.commit().map_err(tantivy_error)?;
    }

    manifest.version = VERSION;
    manifest.files = next;
    manifest.indexed_at = crate::kernel::app_db::now();
    write_folder_indexes(folder, &manifest, &touched_dirs)?;
    // Les `_index.md` réécrits ne sont pas des fichiers de la mémoire : le manifeste ne les compte pas.
    save_json(&cache(folder).join(MANIFEST), &manifest)?;

    if let Some(embedder) = embedder {
        // À calculer : les fichiers changés, et ceux qui n’ont pas encore de vecteur (modèle arrivé après coup).
        let gone: BTreeSet<&String> = removed.iter().chain(changed.iter().map(|(path, _)| path)).collect();
        vectors.chunks.retain(|chunk| !gone.contains(&chunk.path));
        let mut todo: Vec<(String, String)> = changed.iter().filter(|(path, _)| !path.ends_with("brut.md")).cloned().collect();
        for (path, meta) in &manifest.files {
            if meta.kind != "brut" && !todo.iter().any(|(todo, _)| todo == path) && !embedded_paths.contains(path) {
                if let Ok(content) = fs::read_to_string(folder.join(path)) {
                    todo.push((path.clone(), content));
                }
            }
        }
        vectors.version = VERSION;
        vectors.model = embedder.model().to_string();
        let file = if former.is_some() { NEXT_VECTORS } else { VECTORS };
        // Le cache part d’abord sans les notes à calculer : si Alfred s’arrête pendant le calcul, le prochain passage
        // voit qu’il leur manque un vecteur.
        save_json(&cache(folder).join(file), &vectors)?;
        if let Some((_, old)) = &mut former {
            old.chunks.retain(|chunk| !gone.contains(&chunk.path));
            save_json(&cache(folder).join(VECTORS), old)?;
        } else {
            remove_file(&cache(folder).join(NEXT_VECTORS))?;
        }
        // Une recherche passe pendant le calcul : par les mots pour ces notes, par le sens pour toutes les autres.
        drop(guard);
        if let Some((model, old)) = &mut former {
            let notes: Vec<(String, String)> = changed.iter().filter(|(path, _)| !path.ends_with("brut.md")).cloned().collect();
            let (mut computed, error) = vectors_of(&notes, &manifest, model.as_ref());
            if let Some(error) = error {
                log::warn!("mémoire : l’index d’avant ne suit plus les changements ({error})");
            }
            if !computed.is_empty() {
                old.chunks.append(&mut computed);
                let _guard = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                save_json(&cache(folder).join(VECTORS), old)?;
            }
        }
        let (mut computed, error) = vectors_of(&todo, &manifest, embedder);
        report.embedded = computed.len();
        report.semantic_error = error;
        vectors.chunks.append(&mut computed);
        let _guard = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if former.is_some() && report.semantic_error.is_none() {
            // Le nouvel index est complet : il remplace l’ancien.
            save_json(&cache(folder).join(VECTORS), &vectors)?;
            remove_file(&cache(folder).join(NEXT_VECTORS))?;
        } else if report.embedded > 0 {
            save_json(&cache(folder).join(file), &vectors)?;
        }
    }
    Ok(report)
}

// ---------------------------------------------------------------------------------------------------------------
// Recherche
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filters {
    pub module: Option<String>,
    /// Bornes de date incluses, `AAAA-MM-JJ`.
    pub from: Option<String>,
    pub to: Option<String>,
    /// Une personne (nom ou identifiant).
    pub person: Option<String>,
    pub project: Option<String>,
    /// Type de fichier (`reunion`, `journal`, `synthese`…).
    pub kind: Option<String>,
}

impl Filters {
    fn accepts(&self, meta: &FileMeta) -> bool {
        if meta.kind == "brut" {
            return false;
        }
        if self.module.as_deref().is_some_and(|module| module != meta.module) {
            return false;
        }
        if self.kind.as_deref().is_some_and(|kind| kind != meta.kind) {
            return false;
        }
        if self.project.as_deref().is_some_and(|project| crate::kernel::space::slug(project) != crate::kernel::space::slug(&meta.project)) {
            return false;
        }
        if let Some(person) = self.person.as_deref() {
            if !meta.people.contains(&crate::kernel::space::slug(person)) {
                return false;
            }
        }
        let before = self.from.as_deref().is_some_and(|from| meta.date.as_str() < from);
        let after = self.to.as_deref().is_some_and(|to| !meta.date.is_empty() && meta.date.as_str() > to);
        !(before || after)
    }
}

/// Les notes trouvées par les mots, la meilleure d’abord, avec leur score BM25.
fn keyword_scores(folder: &Path, query: &str, limit: usize) -> AppResult<Vec<(String, f32)>> {
    let (full_text, _) = open_full_text(folder)?;
    let reader = full_text.index.reader().map_err(tantivy_error)?;
    let searcher = reader.searcher();
    let mut parser = QueryParser::for_index(&full_text.index, vec![full_text.title, full_text.body]);
    parser.set_field_boost(full_text.title, 2.0);
    let (query, _) = parser.parse_query_lenient(query);
    let top = searcher.search(&query, &TopDocs::with_limit(limit).order_by_score()).map_err(tantivy_error)?;
    let mut found = Vec::new();
    for (score, address) in top {
        let document: TantivyDocument = searcher.doc(address).map_err(tantivy_error)?;
        if let Some(path) = document.get_first(full_text.path).and_then(|value| value.as_str()) {
            found.push((path.to_string(), score));
        }
    }
    Ok(found)
}

/// La similarité de chaque note avec la question : celle de son passage le plus proche.
fn semantic_scores(folder: &Path, query: &str, embedder: &dyn Embedder) -> AppResult<Vec<(String, f32)>> {
    // Pas encore de cache : l’index ne l’a pas encore calculé. Illisible : une erreur, rendue dans `semanticError`, et
    // le prochain index le reconstruit (`update` repart de zéro sur un cache abîmé).
    let path = cache(folder).join(VECTORS);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(AppError::new(format!("Le cache de la recherche par le sens est illisible ({}) : {error}", path.display()))),
    };
    let vectors: Vectors = serde_json::from_str(&text).map_err(|error| {
        AppError::new(format!("Le cache de la recherche par le sens est abîmé ({}) : il sera reconstruit au prochain index. {error}", path.display()))
    })?;
    if vectors.chunks.is_empty() {
        return Ok(Vec::new());
    }
    // Les vecteurs d’un modèle d’avant se lisent avec lui, tant que les nouveaux se calculent.
    let former = if vectors.model == embedder.model() { None } else { Some(embedder.former(&vectors.model)) };
    let embedder = match &former {
        None => embedder,
        Some(Some(former)) => former.as_ref(),
        Some(None) => return Ok(Vec::new()),
    };
    let Some(question) = embedder.embed(&[query.to_string()], true)?.into_iter().next() else { return Ok(Vec::new()) };
    let mut best: HashMap<String, f32> = HashMap::new();
    for chunk in &vectors.chunks {
        let score = cosine(&question, &decode(&chunk.vector));
        let entry = best.entry(chunk.path.clone()).or_insert(f32::MIN);
        if score > *entry {
            *entry = score;
        }
    }
    Ok(best.into_iter().collect())
}

/// Part des mots exacts dans la note d’une réponse, quand le sens la donne (de 0 à 1).
const WORDS_SHARE: f32 = 0.17;
/// Part de la date : à sens proche, la note récente passe devant celle qu’elle remplace.
const RECENT_SHARE: f32 = 0.07;
/// Jours au bout desquels la part de la date diminue de moitié.
const RECENT_HALF_LIFE: f32 = 180.0;

/// Le classement : le sens d’abord, ramené de 0 à 1 (chaque modèle a son échelle), puis un bonus pour les mots exacts et
/// un petit bonus pour la date. Sans le sens, les mots tiennent sa place.
///
/// Mesuré sur `docs/bancs/memoire.json` (81 questions) : la bonne note vient en tête 61 fois. La fusion des rangs
/// (RRF), utilisée avant, 47 fois : une note moyenne dans les deux listes y passait devant la meilleure du sens.
fn rank(words: Vec<(String, f32)>, meaning: Vec<(String, f32)>, manifest: &Manifest) -> Vec<(String, f32)> {
    let highest = |list: &[(String, f32)]| list.iter().map(|(_, score)| *score).fold(f32::MIN, f32::max);
    let lowest = meaning.iter().map(|(_, score)| *score).fold(f32::MAX, f32::min);
    let range = highest(&meaning) - lowest;
    let words_top = highest(&words).max(f32::EPSILON);
    let words_share = if meaning.is_empty() { 1.0 } else { WORDS_SHARE };
    let mut scores: HashMap<String, f32> = HashMap::new();
    for (path, score) in meaning {
        scores.insert(path, if range > 0.0 { (score - lowest) / range } else { 1.0 });
    }
    for (path, score) in words {
        *scores.entry(path).or_default() += words_share * score / words_top;
    }
    let day = |path: &str| manifest.files.get(path).and_then(|meta| chrono::NaiveDate::parse_from_str(&meta.date, "%Y-%m-%d").ok());
    let newest = scores.keys().filter_map(|path| day(path)).max();
    let mut ranked: Vec<(String, f32)> = scores
        .into_iter()
        .map(|(path, score)| {
            let recent = newest.zip(day(&path)).map_or(0.0, |(newest, day)| 0.5f32.powf((newest - day).num_days() as f32 / RECENT_HALF_LIFE));
            (path, score + RECENT_SHARE * recent)
        })
        .collect();
    ranked.sort_by(|left, right| right.1.total_cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    ranked
}

/// Les mots d’un texte comme l’index les voit (racine, sans accent), sans les mots de deux lettres.
fn word_roots(analyzer: &mut TextAnalyzer, text: &str) -> BTreeSet<String> {
    let long: Vec<&str> = text.split(|letter: char| !letter.is_alphanumeric()).filter(|word| word.chars().count() > 2).collect();
    let mut roots = BTreeSet::new();
    analyzer.token_stream(&long.join(" ")).process(&mut |token| {
        roots.insert(token.text.clone());
    });
    roots
}

/// La ligne qui répond le mieux à la question : un mot rare dans la note compte plus qu’un mot présent partout, et un
/// fait actuel passe devant un fait `[ancien]`. `None` si aucun mot de la question n’y est.
///
/// Mesuré sur `docs/bancs/extraits.json` : l’agent reçoit la réponse bien plus souvent qu’avec la première ligne qui
/// contient un mot de la question, même « les » ou « que ».
fn best_line<'a>(body: &'a str, query: &str) -> Option<&'a str> {
    let mut analyzer = analyzer();
    let asked = word_roots(&mut analyzer, query);
    let lines: Vec<(&str, BTreeSet<String>)> = body
        .lines()
        .take(5_000)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| (line, word_roots(&mut analyzer, line)))
        .collect();
    let mut found: HashMap<&String, f32> = HashMap::new();
    for word in lines.iter().flat_map(|(_, words)| words.intersection(&asked)) {
        *found.entry(word).or_default() += 1.0;
    }
    let mut best: Option<(f32, &str)> = None;
    for (line, words) in &lines {
        let score: f32 = words.iter().filter_map(|word| found.get(word)).map(|count| 1.0 / count).sum();
        let score = if line.starts_with("- [ancien]") { score / 2.0 } else { score };
        if score > best.map_or(0.0, |(top, _)| top) {
            best = Some((score, line));
        }
    }
    best.map(|(_, line)| line)
}

/// L’extrait d’un fichier : la ligne qui répond le mieux à la question ; sinon son résumé.
fn excerpt(folder: &Path, relative: &str, query: &str, meta: &FileMeta) -> String {
    let content = fs::read_to_string(folder.join(relative)).unwrap_or_default();
    match best_line(files::parse(&content).1, query) {
        Some(line) => crate::kernel::text::shorten(line, 200),
        None => meta.summary.clone(),
    }
}

/// Cherche dans la mémoire : mots-clés et sens fusionnés, puis filtres. Sans question, les fichiers filtrés, du plus
/// récent au plus ancien.
pub fn search(folder: &Path, query: &str, filters: &Filters, limit: usize, embedder: Option<&dyn Embedder>) -> AppResult<Value> {
    let _guard = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let manifest = load_manifest(folder);
    let limit = limit.clamp(1, 100);
    let query = query.trim();
    let mut semantic_error = None;
    let ranked: Vec<(String, f32)> = if query.is_empty() {
        let mut all: Vec<(&String, &FileMeta)> = manifest.files.iter().filter(|(_, meta)| filters.accepts(meta)).collect();
        all.sort_by(|left, right| right.1.date.cmp(&left.1.date).then_with(|| right.0.cmp(left.0)));
        all.into_iter().map(|(path, _)| (path.clone(), 0.0)).collect()
    } else {
        // Les filtres d’abord : appliqués aux 50 premières notes seulement, ils perdaient les bonnes, plus loin.
        let kept = |list: Vec<(String, f32)>| -> Vec<(String, f32)> {
            list.into_iter().filter(|(path, _)| manifest.files.get(path).is_some_and(|meta| filters.accepts(meta))).collect()
        };
        let all = manifest.files.len().max(1);
        let words = if folder.join(CACHE_DIR).join(FULL_TEXT).is_dir() { kept(keyword_scores(folder, query, all)?) } else { Vec::new() };
        let mut meaning = Vec::new();
        if let Some(embedder) = embedder {
            match semantic_scores(folder, query, embedder) {
                Ok(list) => meaning = kept(list),
                Err(error) => semantic_error = Some(error.message),
            }
        }
        // Un journal ne fait que pointer vers les notes : à score égal ou non, les notes passent devant.
        let mut fused = rank(words, meaning, &manifest);
        fused.sort_by_key(|(path, _)| manifest.files.get(path).is_some_and(|meta| meta.kind == "journal"));
        fused
    };
    let hits: Vec<Value> = ranked
        .into_iter()
        .filter_map(|(path, score)| manifest.files.get(&path).filter(|meta| filters.accepts(meta)).map(|meta| (path, score, meta)))
        .take(limit)
        .map(|(path, score, meta)| {
            json!({
                "path": path,
                "title": meta.title,
                "date": meta.date,
                "module": meta.module,
                "kind": meta.kind,
                "people": meta.people,
                "project": meta.project,
                "excerpt": excerpt(folder, &path, query, meta),
                "score": score,
            })
        })
        .collect();
    Ok(json!({ "hits": hits, "semanticError": semantic_error }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::files::{write_entry, Entry};
    use chrono::{Local, TimeZone};

    /// Un modèle de test : un vecteur par mot connu.
    struct Words;
    impl Embedder for Words {
        fn embed(&self, texts: &[String], _query: bool) -> AppResult<Vec<Vec<f32>>> {
            let vocabulary = ["budget", "argent", "vacances", "congé"];
            Ok(texts
                .iter()
                .map(|text| {
                    let lower = text.to_lowercase();
                    // « argent » et « budget » parlent de la même chose ; « congé » et « vacances » aussi.
                    let money = (lower.contains(vocabulary[0]) || lower.contains(vocabulary[1])) as u8 as f32;
                    let leave = (lower.contains(vocabulary[2]) || lower.contains(vocabulary[3])) as u8 as f32;
                    vec![money, leave, 0.1]
                })
                .collect())
        }
        fn model(&self) -> &str {
            "test/mots"
        }
    }

    fn entry(module: &str, title: &str, body: &str, day: u32, people: &[&str]) -> Entry {
        Entry {
            module: module.into(),
            kind: "reunion".into(),
            title: title.into(),
            at: Local.with_ymd_and_hms(2026, 12, day, 10, 0, 0).unwrap(),
            people: people.iter().map(|name| name.to_string()).collect(),
            project: None,
            body: body.into(),
            raw: None,
            source: "evenement".into(),
        }
    }

    #[test]
    fn keywords_find_french_words_without_accents_and_with_plurals() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        write_entry(folder, &entry("reunions", "Point budget", "Les réunions de décembre sont validées.", 9, &["Marie"])).unwrap();
        write_entry(folder, &entry("ocr", "Facture Orange", "Montant 42 €.", 8, &[])).unwrap();
        let report = update(folder, None).unwrap();
        assert_eq!(report.changed, report.files);
        assert!(report.files >= 4, "{report:?}");

        let found = search(folder, "reunion decembre", &Filters::default(), 10, None).unwrap();
        assert_eq!(found["hits"][0]["title"], "Point budget", "{found:#}");

        // Filtres : module, personne, dates.
        let filters = Filters { module: Some("ocr".into()), ..Default::default() };
        let listed = search(folder, "", &filters, 10, None).unwrap();
        assert_eq!(listed["hits"].as_array().unwrap().len(), 1);
        let filters = Filters { person: Some("Marie".into()), ..Default::default() };
        assert_eq!(search(folder, "", &filters, 10, None).unwrap()["hits"][0]["title"], "Point budget");
        let filters = Filters { from: Some("2026-12-09".into()), kind: Some("reunion".into()), ..Default::default() };
        assert_eq!(search(folder, "", &filters, 10, None).unwrap()["hits"].as_array().unwrap().len(), 1);

        // Les `_index.md` sont écrits, et ne comptent pas comme des fichiers de la mémoire.
        let month = folder.join("evenements/2026/12/_index.md");
        let index = fs::read_to_string(&month).unwrap();
        assert!(index.contains("[Point budget]") && index.contains("[Facture Orange]"), "{index}");
        assert!(fs::read_to_string(folder.join("journal/2026/12/_index.md")).unwrap().contains("2026-12-09"));
        let again = update(folder, None).unwrap();
        assert_eq!((again.changed, again.removed), (0, 0));
    }

    /// Le verrou de l’index est gardé un instant de plus par un programme lancé au même moment : l’index l’attend.
    #[test]
    fn a_lock_held_for_a_moment_does_not_fail_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let (full_text, _) = open_full_text(folder).unwrap();
        let held: IndexWriter<TantivyDocument> = full_text.index.writer(30_000_000).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            drop(held);
        });
        assert!(writer(&full_text.index).is_ok());
        release.join().unwrap();
    }

    #[test]
    fn a_changed_or_removed_file_is_reindexed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let note = write_entry(folder, &entry("reunions", "Point budget", "Texte", 9, &[])).unwrap();
        update(folder, None).unwrap();
        // L’utilisateur modifie le fichier à la main : le fichier gagne.
        let content = fs::read_to_string(&note).unwrap().replace("Texte", "Texte sur les éoliennes");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&note, content).unwrap();
        assert_eq!(update(folder, None).unwrap().changed, 1);
        assert_eq!(search(folder, "eolienne", &Filters::default(), 5, None).unwrap()["hits"][0]["title"], "Point budget");
        fs::remove_dir_all(note.parent().unwrap()).unwrap();
        assert_eq!(update(folder, None).unwrap().removed, 1);
        assert!(search(folder, "eolienne", &Filters::default(), 5, None).unwrap()["hits"].as_array().unwrap().is_empty());
        // Le mois n’a plus d’événement : son `_index.md` disparaît.
        assert!(!folder.join("evenements/2026/12/_index.md").exists());
    }

    #[test]
    fn meaning_and_keywords_are_fused() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        write_entry(folder, &entry("reunions", "Point budget", "Le budget du trimestre.", 9, &[])).unwrap();
        write_entry(folder, &entry("reunions", "Absences", "Marie part en congé.", 8, &[])).unwrap();
        let report = update(folder, Some(&Words)).unwrap();
        assert!(report.embedded > 0 && report.semantic_error.is_none(), "{report:?}");
        // « vacances » n’est écrit nulle part : seul le sens trouve « congé ».
        let found = search(folder, "vacances", &Filters::default(), 5, Some(&Words)).unwrap();
        assert_eq!(found["hits"][0]["title"], "Absences", "{found:#}");
        // Un autre modèle : tout est recalculé.
        assert!(update(folder, Some(&Words)).unwrap().embedded == 0);
    }

    #[test]
    fn a_damaged_vector_cache_is_reported_then_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        write_entry(folder, &entry("reunions", "Absences", "Marie part en congé.", 8, &[])).unwrap();
        update(folder, Some(&Words)).unwrap();
        fs::write(cache(folder).join(VECTORS), "{ abîmé").unwrap();
        // Zéro résultat par le sens ne passe plus pour une absence : l’erreur est rendue.
        let found = search(folder, "vacances", &Filters::default(), 5, Some(&Words)).unwrap();
        assert!(found["semanticError"].as_str().is_some_and(|error| error.contains("abîmé")), "{found:#}");
        // Le prochain index reconstruit le cache.
        assert!(update(folder, Some(&Words)).unwrap().embedded > 0);
        let found = search(folder, "vacances", &Filters::default(), 5, Some(&Words)).unwrap();
        assert!(found["semanticError"].is_null(), "{found:#}");
        assert_eq!(found["hits"][0]["title"], "Absences", "{found:#}");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_index_that_cannot_be_removed_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let note = write_entry(folder, &entry("reunions", "Point budget", "Texte", 9, &[])).unwrap();
        update(folder, None).unwrap();
        let month = folder.join("evenements/2026/12");
        assert!(month.join(FOLDER_INDEX).is_file());
        fs::remove_dir_all(note.parent().unwrap()).unwrap();
        fs::set_permissions(&month, fs::Permissions::from_mode(0o555)).unwrap();
        let result = update(folder, None);
        fs::set_permissions(&month, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err(), "{result:?}");
        assert_eq!(update(folder, None).unwrap().removed, 1);
        assert!(!month.join(FOLDER_INDEX).exists());
    }

    #[test]
    fn meaning_leads_and_the_recent_note_wins_when_close() {
        let dated = |date: &str| FileMeta { date: date.into(), ..Default::default() };
        let manifest = Manifest {
            files: [("ancien", "2026-01-05"), ("recent", "2026-11-05"), ("loin", "2026-11-06")].map(|(path, date)| (path.to_string(), dated(date))).into(),
            ..Default::default()
        };
        let list = |rows: &[(&str, f32)]| rows.iter().map(|(path, score)| (path.to_string(), *score)).collect::<Vec<_>>();
        let order = |words, meaning| rank(words, meaning, &manifest).into_iter().map(|(path, _)| path).collect::<Vec<_>>();
        // À sens presque égal, la note récente ; une note loin du sens reste derrière, même avec les mots et la date.
        assert_eq!(order(vec![], list(&[("ancien", 0.61), ("recent", 0.60), ("loin", 0.30)])), ["recent", "ancien", "loin"]);
        assert_eq!(order(list(&[("loin", 9.0)]), list(&[("ancien", 0.61), ("recent", 0.50), ("loin", 0.30)])), ["ancien", "recent", "loin"]);
        // Sans le sens, les mots décident.
        assert_eq!(order(list(&[("ancien", 9.0), ("recent", 3.0)]), vec![]), ["ancien", "recent"]);
    }

    #[test]
    fn dates_come_from_front_matter_or_path() {
        let fields = BTreeMap::from([("debut".to_string(), Field::Text("2026-12-09T14:00".into()))]);
        assert_eq!(date_of("x.md", &fields), "2026-12-09");
        assert_eq!(date_of("syntheses/jours/2026-12-08.md", &BTreeMap::new()), "2026-12-08");
        assert_eq!(date_of("personnes/marie.md", &BTreeMap::new()), "");
    }

    /// Un filtre cherche dans toutes les notes, pas dans les 50 plus proches de la question.
    #[test]
    fn a_filter_reaches_past_the_fifty_closest_notes() {
        let dir = tempfile::tempdir().unwrap();
        let write = |id: &str, module: &str, body: &str| {
            let head = files::front_matter(&[("type", Field::Text("note".into())), ("date", Field::Text("2026-05-19".into())), ("module", Field::Text(module.into()))]);
            files::write_atomic(&dir.path().join(format!("evenements/2026/05/19/{id}.md")), &format!("{head}{body}\n")).unwrap();
        };
        for i in 0..80 {
            write(&format!("suivi-{i}"), "taches", "Budget budget budget.");
        }
        write("cherche", "courrier", "Un long message du client, avec au milieu un mot sur le budget de la prochaine année et bien d’autres sujets.");
        update(dir.path(), Some(&Words)).unwrap();
        let filters = Filters { module: Some("courrier".into()), ..Default::default() };
        for embedder in [None, Some(&Words as &dyn Embedder)] {
            let found = search(dir.path(), "budget", &filters, 10, embedder).unwrap();
            assert_eq!(found["hits"].as_array().unwrap().len(), 1, "{found}");
        }
    }

    /// Pendant un long calcul des vecteurs, une recherche répond ; un calcul interrompu reprend au passage suivant.
    #[test]
    fn a_search_answers_while_the_vectors_are_computed() {
        struct Slow(Mutex<Option<std::sync::mpsc::Sender<()>>>, Mutex<std::sync::mpsc::Receiver<bool>>);
        impl Embedder for Slow {
            fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
                if !query {
                    if let Some(started) = self.0.lock().unwrap().take() {
                        started.send(()).unwrap();
                    }
                    if !self.1.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20)).unwrap_or(false) {
                        return Err(AppError::new("moteur arrêté"));
                    }
                }
                Words.embed(texts, query)
            }
            fn model(&self) -> &str {
                Words.model()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        write_entry(folder, &entry("reunions", "Point budget", "Le budget du trimestre.", 9, &[])).unwrap();
        // Une note de 20 passages : le deuxième lot échouera.
        write_entry(folder, &entry("reunions", "Longue", &"Congé de Marie. ".repeat(1_800), 8, &[])).unwrap();
        let (started, wait) = std::sync::mpsc::channel();
        let (go, gate) = std::sync::mpsc::channel();
        let slow = Slow(Mutex::new(Some(started)), Mutex::new(gate));
        std::thread::scope(|scope| {
            let indexing = scope.spawn(|| update(folder, Some(&slow)).unwrap());
            wait.recv().unwrap();
            let found = search(folder, "trimestre", &Filters::default(), 5, Some(&Words)).unwrap();
            assert!(!indexing.is_finished(), "la recherche a attendu l’index");
            assert_eq!(found["hits"][0]["title"], "Point budget");
            go.send(true).unwrap();
            go.send(false).unwrap();
            assert!(indexing.join().unwrap().semantic_error.is_some());
        });
        let again = update(folder, Some(&Words)).unwrap();
        assert!(again.embedded >= 19, "la note interrompue se recalcule en entier : {again:?}");
        assert_eq!(update(folder, Some(&Words)).unwrap().embedded, 0);
    }

    /// Un nouveau modèle : l’ancien index répond et suit les changements jusqu’à la fin du nouveau, même après une panne.
    #[test]
    fn a_new_model_prepares_its_vectors_while_the_former_ones_answer() {
        /// Les mêmes mots sous un autre nom ; `0` : combien de lots passent avant la panne.
        struct Newer(std::sync::atomic::AtomicUsize);
        impl Embedder for Newer {
            fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
                use std::sync::atomic::Ordering::SeqCst;
                if self.0.try_update(SeqCst, SeqCst, |left| left.checked_sub(1)).is_err() {
                    return Err(AppError::new("moteur arrêté"));
                }
                Words.embed(texts, query)
            }
            fn model(&self) -> &str {
                "nouveau"
            }
            fn former(&self, name: &str) -> Option<std::sync::Arc<dyn Embedder>> {
                (name == Words.model()).then(|| std::sync::Arc::new(Words) as _)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let vectors = |file: &str| load_vectors(folder, file);
        write_entry(folder, &entry("reunions", "Point budget", "Le budget du trimestre.", 9, &[])).unwrap();
        write_entry(folder, &entry("reunions", "Longue", &"Point sur le projet. ".repeat(1_400), 8, &[])).unwrap();
        update(folder, Some(&Words)).unwrap();
        // Une note arrive ; le nouveau modèle s’arrête après un lot.
        write_entry(folder, &entry("reunions", "Absences", "Marie part en congé.", 7, &[])).unwrap();
        let newer = Newer(1.into());
        assert!(update(folder, Some(&newer)).unwrap().semantic_error.is_some());
        assert_eq!(vectors(VECTORS).model, Words.model());
        assert_eq!(vectors(NEXT_VECTORS).model, "nouveau");
        assert_eq!(vector_model(folder).unwrap().as_deref(), Some(Words.model()));
        // La question passe par l’ancien modèle : le nouveau est en panne, la note du jour est déjà là.
        let found = search(folder, "vacances", &Filters::default(), 5, Some(&newer)).unwrap();
        assert!(found["semanticError"].is_null(), "{found:#}");
        assert_eq!(found["hits"][0]["title"], "Absences", "{found:#}");
        // Le passage suivant finit seulement ce qui manque, puis bascule.
        let total = vectors(VECTORS).chunks.len();
        let done = vectors(NEXT_VECTORS).chunks.len();
        let newer = Newer(100.into());
        assert_eq!(update(folder, Some(&newer)).unwrap().embedded, total - done);
        assert_eq!((vectors(VECTORS).model.as_str(), vectors(VECTORS).chunks.len()), ("nouveau", total));
        assert!(!cache(folder).join(NEXT_VECTORS).exists());
        assert_eq!(vector_model(folder).unwrap().as_deref(), Some("nouveau"));
        assert_eq!(update(folder, Some(&newer)).unwrap().embedded, 0);
        assert_eq!(search(folder, "vacances", &Filters::default(), 5, Some(&newer)).unwrap()["hits"][0]["title"], "Absences");
    }

    /// La ligne montrée à l’agent contient la réponse, et jamais un fait périmé quand le nouveau est écrit.
    #[test]
    fn the_excerpt_is_the_line_that_answers() {
        let bench: Value = serde_json::from_str(include_str!("../../../docs/bancs/extraits.json")).unwrap();
        let (mut right, mut asked, mut missed) = (0, 0, Vec::new());
        for note in bench["notes"].as_array().unwrap() {
            for question in note["questions"].as_array().unwrap() {
                let line = best_line(note["texte"].as_str().unwrap(), question["question"].as_str().unwrap()).unwrap_or_default();
                assert!(!line.contains("[ancien]"), "{} → {line}", question["question"]);
                asked += 1;
                if line.contains(question["reponse"].as_str().unwrap()) {
                    right += 1;
                } else {
                    missed.push(format!("{} → {line}", question["question"]));
                }
            }
        }
        println!("extrait juste : {right} sur {asked} ; {missed:#?}");
        // 8 sur 32 avec la première ligne qui contient un mot de la question.
        assert!(right >= 28, "{right} sur {asked} : {missed:#?}");
    }

    /// Banc de la mémoire (`docs/bancs/memoire.json`, données inventées) : le bon souvenir arrive-t-il, par genre de
    /// question ? `ALFRED_E5_DIR=… cargo test --lib banc_ -- --ignored --nocapture`.
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    #[test]
    #[ignore]
    fn banc_de_la_memoire() {
        let Some(model) = crate::functions::module_semantic::tests::real_model() else { return };
        let bench: Value = serde_json::from_str(include_str!("../../../docs/bancs/memoire.json")).unwrap();
        let documents: Value = serde_json::from_str(include_str!("../../../docs/bancs/recherche.json")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let write = |id: &str, note: &Value| {
            let date = text(&note["date"]);
            let people = note["personnes"].as_array().into_iter().flatten().map(text).collect();
            let body = text(&note["texte"]);
            let head = files::front_matter(&[
                ("type", Field::Text(text(&note["type"]))),
                ("titre", Field::Text(crate::kernel::text::shorten(&body, 60))),
                ("date", Field::Text(date.clone())),
                ("module", Field::Text(text(&note["module"]))),
                ("personnes", Field::List(people)),
                ("projet", Field::Text(text(&note["projet"]))),
            ]);
            files::write_atomic(&folder.join(format!("evenements/{}/{}/{}/{id}.md", &date[..4], &date[5..7], &date[8..10])), &format!("{head}{body}\n")).unwrap();
        };
        for note in bench["notes"].as_array().unwrap() {
            write(note["id"].as_str().unwrap(), note);
        }
        for (id, body) in documents["documents"].as_object().unwrap() {
            write(id, &serde_json::json!({ "date": "2026-05-19", "texte": body, "type": "note", "module": "mes-fichiers" }));
        }
        let started = std::time::Instant::now();
        let report = update(folder, Some(model.as_ref())).unwrap();
        println!("index : {} notes, {} passages, {:?}", report.files, report.embedded, started.elapsed());
        for (name, embedder) in [("mots et sens", Some(model.as_ref())), ("mots seuls", None)] {
            let mut found: BTreeMap<String, [usize; 4]> = BTreeMap::new();
            let mut spent = std::time::Duration::ZERO;
            for question in bench["questions"].as_array().unwrap() {
                let expected: Vec<String> = question["attendu"].as_array().unwrap().iter().map(|id| format!("/{}.md", text(id))).collect();
                let filters: Filters = serde_json::from_value(question["filtres"].clone()).unwrap();
                let started = std::time::Instant::now();
                let answer = search(folder, question["question"].as_str().unwrap(), &filters, 20, embedder).unwrap();
                spent += started.elapsed();
                let rank = answer["hits"].as_array().unwrap().iter().position(|hit| expected.iter().any(|id| hit["path"].as_str().unwrap().ends_with(id.as_str()))).unwrap_or(99);
                let row = found.entry(text(&question["genre"])).or_default();
                for (slot, limit) in row.iter_mut().zip([1, 3, 20]) {
                    *slot += usize::from(rank < limit);
                }
                row[3] += 1;
            }
            for (kind, [first, three, twenty, asked]) in &found {
                println!("{name}, {kind} : premier {first}, 3 premiers {three}, 20 premiers {twenty}, sur {asked}");
            }
            if embedder.is_some() {
                let first: usize = found.values().map(|row| row[0]).sum();
                assert!(first >= 63, "la bonne note vient en tête {first} fois, 65 le 2026-12-23 (61 avec bge-m3)");
            }
            println!("{name} : {:?} par question", spent / bench["questions"].as_array().unwrap().len() as u32);
        }
    }

    /// Un nom accentué ajouté par l’utilisateur (`notes/Réunion équipe.md`) fermait Alfred à chaque ouverture.
    #[test]
    fn a_date_is_found_in_a_path_with_accents() {
        assert_eq!(date_of("notes/Réunion équipe.md", &BTreeMap::new()), "");
        assert_eq!(date_of("été/Réunion 2026-12-22 équipe.md", &BTreeMap::new()), "2026-12-22");
    }

    #[test]
    fn the_year_is_counted_by_week_without_the_syntheses() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert_eq!(weeks(folder, today), Weeks { notes: vec![0; WEEKS], raw: vec![0; WEEKS] });
        let dated = |date: &str| FileMeta { date: date.into(), ..Default::default() };
        let files = [
            ("evenements/a/note.md", "2026-12-23"),
            ("evenements/a/brut.md", "2026-12-23"),
            ("journal/2026/12/2026-12-17.md", "2026-12-17"),
            ("journal/2026/12/2026-12-16.md", "2026-12-16"),
            ("syntheses/jours/2026-12-22.md", "2026-12-22"),
            // Le dernier jour de l’année montrée, puis le premier d’avant ; demain ; sans date.
            ("evenements/b/note.md", "2025-12-25"),
            ("evenements/c/note.md", "2025-12-24"),
            ("evenements/d/note.md", "2026-12-24"),
            ("personnes/marie.md", ""),
        ];
        let manifest = Manifest { version: VERSION, files: files.iter().map(|(path, date)| (path.to_string(), dated(date))).collect(), ..Default::default() };
        save_json(&cache(folder).join(MANIFEST), &manifest).unwrap();
        let found = weeks(folder, today);
        assert_eq!((found.notes[51], found.notes[50], found.notes[0]), (2, 1, 1));
        assert_eq!((found.notes.iter().sum::<usize>(), found.raw[51], found.raw.iter().sum::<usize>()), (4, 1, 1));
    }
}
