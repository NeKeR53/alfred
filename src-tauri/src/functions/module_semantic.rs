//! Recherche sémantique : retrouver des lignes par le sens (« facture d’électricité » trouve « note EDF de mars »),
//! sans que les données quittent l’ordinateur. Le module déclare ses index dans `semantic` de `module.json` ;
//! Alfred calcule pour chaque ligne un ou plusieurs vecteurs avec un modèle local (EmbeddingGemma, français compris, lu
//! par llama.cpp sur la carte graphique ou le processeur), les range dans la base de l’espace, et compare la question à
//! toutes les lignes. Un long texte se coupe en passages : la ligne vaut son meilleur passage.
//!
//! Le modèle (318 Mo) se télécharge une fois, quand l’utilisateur l’accepte dans Réglages › Modèles ; un poste qui a
//! déjà un modèle plus ancien le reçoit en arrière-plan. Tant qu’il manque ou s’il ne se charge pas, bge-m3 ou
//! multilingual-e5-small sert s’il est installé. Des déclencheurs d’Alfred mettent chaque ligne écrite en file ; une
//! boucle de fond calcule les vecteurs en attente.
//!
//! **Changement de modèle.** Les vecteurs portent le nom de leur modèle. Un autre modèle prépare le nouvel index à côté :
//! l’ancien répond jusqu’à la fin, lignes modifiées entre-temps comprises, puis il est effacé ([`Stage`]).

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{json, Value};

use crate::functions::adapters::module_semantic_store as store;
use crate::functions::semantic_models::{embedder, ensure_after_startup, model_status, rest, serving, download};
pub use crate::functions::semantic_models::{focus, worker_main, WORKER_FLAG};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::accounts::api::Subject;
use crate::kernel::space::{valid_id, Space};
use crate::space::api::IndexDecl;
use crate::ai::api::{Capability, Engines, Secrecy};
use crate::kernel::space::{owned_tables, MigrationProblem};
use crate::kernel::state::AppState;

pub(crate) use crate::functions::api::Embedder;

const BATCH: usize = 32;
const MAX_RESULTS: usize = 100;
/// Un texte plus long se coupe en passages de cette longueur (caractères), avec un peu du passage d’avant. Mesuré : un
/// détail à la fin d’un long texte se retrouve 3 fois sur 3, contre 0 sans coupe ; de 400 à 1 800, même résultat.
const PASSAGE: usize = 1_200;
const PASSAGE_OVERLAP: usize = 150;
/// Passages au plus par ligne (environ cinq pages) : un livre entier dans une ligne n’occupe pas l’index à lui seul.
const MAX_PASSAGES: usize = 12;

// ---------------------------------------------------------------------------------------------------------------
// Index
// ---------------------------------------------------------------------------------------------------------------

/// Où en est l’index de l’espace pour un modèle.
enum Stage {
    /// Ses vecteurs répondent.
    Serving,
    /// Ses vecteurs se calculent à côté. `noted` : le modèle de l’index d’avant ; `former` : ce modèle, s’il peut encore
    /// lire une question. Sans lui, les vecteurs déjà calculés répondent.
    Building { noted: String, former: Option<Arc<dyn Embedder>> },
}

/// Met l’index en accord avec `model`. Un autre modèle que celui noté : toutes les lignes partent dans la file du nouvel
/// index, et l’ancien reste en place jusqu’à [`finish`]. Le modèle noté revient (service coupé, modèle abîmé) : le nouvel
/// index est abandonné, l’ancien n’a rien perdu.
fn stage(db: &Connection, model: &dyn Embedder) -> AppResult<Stage> {
    let name = model.model();
    let set_noted = || store::set_noted_model(db, name);
    let Some(noted) = store::noted_model(db)? else {
        set_noted()?;
        return Ok(Stage::Serving);
    };
    let next = store::next_model(db)?;
    if noted == name {
        if next.is_some() {
            store::transaction(db, || store::abandon(db, &noted))?;
        }
        return Ok(Stage::Serving);
    }
    let former = model.former(&noted);
    if next.as_ref() != Some(&(name.to_string(), former.is_some())) {
        store::transaction(db, || {
            if store::next_model(db)?.is_none_or(|(next, _)| next != name) {
                store::prepare(db, &noted)?;
            }
            store::set_next_model(db, name, former.is_some())?;
            Ok(())
        })?;
    }
    Ok(Stage::Building { noted, former })
}

fn validate(db: &Connection, space: &Space, module: &str, index: &IndexDecl) -> Result<(), String> {
    if !valid_id(&index.id) {
        return Err(format!("Identifiant d’index invalide : « {} ».", index.id));
    }
    if !owned_tables(db, space, module).map_err(|error| error.message)?.contains(&index.table) {
        return Err(format!("La table « {} » n’existe pas dans le module.", index.table));
    }
    let existing = store::column_names(db, &index.table).map_err(|error| error.message)?;
    if index.columns.is_empty() {
        return Err("Un index sémantique nomme au moins une colonne (`columns`).".into());
    }
    for column in index.columns.iter().chain(&index.files).chain(std::iter::once(&index.key().to_string())) {
        if !existing.contains(column) {
            return Err(format!("La colonne « {column} » n’existe pas dans « {} ».", index.table));
        }
    }
    Ok(())
}

/// Met les index d’un module en accord avec sa déclaration ; une ligne déjà calculée garde son vecteur tant que la
/// déclaration ne change pas.
pub fn sync(space: &Space, module: &str, problems: &mut Vec<MigrationProblem>) -> AppResult<()> {
    let Ok(manifest) = space.module(module) else { return Ok(()) };
    let db = space.open_database()?;
    store::ensure_tables(&db)?;
    let applied = store::applied(&db, module)?;
    for (id, _) in applied.iter().filter(|(id, _)| !manifest.semantic.iter().any(|index| &index.id == id)) {
        store::drop_index(&db, module, id)?;
    }
    for index in &manifest.semantic {
        let definition = serde_json::to_string(index)?;
        let current = applied.iter().find(|(id, _)| id == &index.id).map(|(_, definition)| definition.as_str());
        let file = format!("module.json (semantic « {} »)", index.id);
        if let Err(message) = validate(&db, space, module, index) {
            problems.push(MigrationProblem { module: module.to_string(), file, message });
            continue;
        }
        let found = if current == Some(definition.as_str()) { Some(store::triggers(&db, module, &index.id)?) } else { None };
        if found == Some(store::Triggers::Intact) {
            continue;
        }
        let result = store::transaction(&db, || {
            if found == Some(store::Triggers::Older) {
                return store::create_triggers(&db, module, index);
            }
            if found == Some(store::Triggers::Missing) {
                // Même déclaration, déclencheurs emportés (table recréée) : on les repose et on recalcule tout,
                // les numéros de ligne ayant pu changer.
                for table in ["_alfred_vectors", "_alfred_passages"] {
                    store::delete_rows(&db, table, module, &index.id)?;
                }
            } else {
                store::drop_index(&db, module, &index.id)?;
            }
            store::create_index(&db, module, index)?;
            store::save_definition(&db, module, &index.id, &definition)?;
            Ok(())
        });
        if let Err(error) = result {
            problems.push(MigrationProblem { module: module.to_string(), file, message: error.message });
        }
    }
    Ok(())
}

pub fn drop_module(db: &Connection, module: &str) -> AppResult<()> {
    store::ensure_tables(db)?;
    let ids = store::index_ids(db, module)?;
    for id in ids {
        store::drop_index(db, module, &id)?;
    }
    Ok(())
}

/// Produit scalaire d’un vecteur rangé (`to_blob`) et de la question, lu dans la base sans copie. Seize sommes
/// avancent ensemble : le compilateur les calcule en parallèle. Mesuré sur 23 131 vecteurs : 40 ms au lieu de 69 à 176.
fn similarity(bytes: &[u8], query: &[f32]) -> f32 {
    let (blocks, rest) = bytes.as_chunks::<4>().0.as_chunks::<16>();
    let (query_blocks, query_rest) = query.as_chunks::<16>();
    let mut sums = [0f32; 16];
    for (block, values) in blocks.iter().zip(query_blocks) {
        for i in 0..16 {
            sums[i] += f32::from_le_bytes(block[i]) * values[i];
        }
    }
    let tail: f32 = rest.iter().zip(query_rest).map(|(a, b)| f32::from_le_bytes(*a) * b).sum();
    sums.iter().sum::<f32>() + tail
}

/// Calcule les vecteurs en attente de l’espace, par lots ; rend le nombre de lignes traitées.
#[cfg(test)]
pub fn index_pending(space: &Space, model: &dyn Embedder, limit: usize) -> AppResult<usize> {
    index_pending_except(space, model, limit, &std::collections::BTreeSet::new())
}

/// Comme [`index_pending`], sans les lignes des modules `excluded` : un module secret ne part pas vers une API
/// d’embeddings publique (`ai_secret`). Ses lignes restent en attente, jusqu’à un modèle secret.
pub fn index_pending_except(space: &Space, model: &dyn Embedder, limit: usize, excluded: &std::collections::BTreeSet<String>) -> AppResult<usize> {
    let db = space.open_database()?;
    store::ensure_tables(&db)?;
    let stage = stage(&db, model)?;
    let excluded = serde_json::to_string(excluded)?;
    let mut done = 0;
    while done < limit {
        // Les lignes qui viennent de changer d’abord.
        let changed = store::waiting(&db, "_alfred_vector_queue", &excluded, BATCH)?;
        let batch = match &stage {
            Stage::Serving if changed.is_empty() => break,
            Stage::Serving => {
                compute(&db, space, model, &changed, "_alfred_vector_queue")?;
                changed
            }
            Stage::Building { former, .. } if !changed.is_empty() => {
                // L’ancien index les suit tant qu’il répond ; le nouveau les reprend.
                if let Some(Err(error)) = former.as_ref().map(|former| write_vectors(&db, former.model(), &read_rows(&db, space, &changed), former.as_ref())) {
                    log::warn!("Recherche par le sens : l’index d’avant ne suit plus les changements ({})", error.message);
                }
                store::transaction(&db, || {
                    for (module, idx, row_id) in &changed {
                        store::move_to_next(&db, module, idx, *row_id)?;
                    }
                    Ok(())
                })?;
                changed
            }
            Stage::Building { .. } => {
                let rows = store::waiting(&db, "_alfred_vector_next", &excluded, BATCH)?;
                if rows.is_empty() {
                    store::finish(&db, model.model())?;
                    log::info!("Recherche par le sens : l’index de {} est complet et remplace celui d’avant", model.model());
                    break;
                }
                compute(&db, space, model, &rows, "_alfred_vector_next")?;
                rows
            }
        };
        done += batch.len();
    }
    Ok(done)
}

/// Une ligne d’un index : module, index, numéro de ligne.
pub(super) type RowId = (String, String, i64);

/// Le texte de chaque ligne ; vide si elle n’a rien à calculer.
fn read_rows<'a>(db: &Connection, space: &Space, rows: &'a [RowId]) -> Vec<(&'a RowId, String)> {
    let read = |(module, idx, row_id): &RowId| -> Option<String> {
        let index = space.module(module).ok()?.semantic.into_iter().find(|index| &index.id == idx)?;
        let mut columns = index.columns.iter().map(|column| format!("COALESCE(CAST(t.{} AS TEXT), '')", crate::kernel::sql::quoted(column))).collect::<Vec<_>>();
        // Le texte des fichiers cités, une fois lu, suit celui des colonnes.
        if !index.files.is_empty() {
            columns.push(crate::functions::file_text::text_sql(module, &index.files, "t."));
        }
        let columns = columns.join(" || char(10) || ");
        let text = store::row_text(db, &columns, &index.table, *row_id)?;
        Some(text.trim().to_string())
    };
    rows.iter().map(|row| (row, read(row).unwrap_or_default())).collect()
}

/// Un texte en passages d’au plus [`PASSAGE`] caractères, coupés après une ligne, une phrase ou un mot ; chacun reprend
/// la fin du précédent. Un texte court reste entier.
fn passages(text: &str) -> Vec<String> {
    let letters: Vec<char> = text.chars().take((PASSAGE - PASSAGE_OVERLAP) * MAX_PASSAGES).collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < letters.len() {
        let mut end = (start + PASSAGE).min(letters.len());
        if end < letters.len() {
            // La coupe tombe dans la seconde moitié du passage.
            let half = start + PASSAGE / 2;
            let after = |found: &dyn Fn(usize) -> bool| (half..end).rev().find(|&at| found(at)).map(|at| at + 1);
            end = after(&|at| letters[at] == '\n')
                .or_else(|| after(&|at| letters[at].is_whitespace() && matches!(letters[at - 1], '.' | '!' | '?' | ';' | ':')))
                .or_else(|| after(&|at| letters[at].is_whitespace()))
                .unwrap_or(end);
        }
        let passage: String = letters[start..end].iter().collect();
        if !passage.trim().is_empty() {
            out.push(passage.trim().to_string());
        }
        if end == letters.len() {
            break;
        }
        // Le recouvrement commence au début d’un mot.
        let back = end - PASSAGE_OVERLAP;
        start = (back..end).find(|&at| letters[at].is_whitespace()).map_or(back, |at| at + 1);
    }
    out
}

/// Calcule et range les vecteurs de lignes pour un modèle ; une ligne sans texte n’en a plus.
fn write_vectors(db: &Connection, name: &str, rows: &[(&RowId, String)], model: &dyn Embedder) -> AppResult<()> {
    let texts: Vec<Vec<String>> = rows.iter().map(|(_, text)| passages(text)).collect();
    let mut vectors = model.embed(&texts.concat(), false)?.into_iter();
    let noted = store::noted_model(db)?;
    store::transaction(db, || {
        for (((module, idx, row_id), _), texts) in rows.iter().zip(&texts) {
            store::delete_passages(db, name, module, idx, *row_id)?;
            if noted.as_deref() == Some(name) {
                store::delete_former_vector(db, module, idx, *row_id)?;
            }
            for (part, vector) in vectors.by_ref().take(texts.len()).enumerate() {
                store::add_passage(db, name, (module, idx, *row_id), part, &vector)?;
            }
        }
        Ok(())
    })
}

/// Calcule un lot, puis le retire de sa file. Une ligne changée pendant le calcul y reste : elle se refait.
fn compute(db: &Connection, space: &Space, model: &dyn Embedder, batch: &[RowId], queue: &str) -> AppResult<()> {
    let rows = read_rows(db, space, batch);
    write_vectors(db, model.model(), &rows, model)?;
    store::transaction(db, || {
        for ((row, before), (_, after)) in rows.iter().zip(read_rows(db, space, batch)) {
            if *before == after {
                let (module, idx, row_id) = row;
                store::unqueue(db, queue, module, idx, *row_id)?;
            }
        }
        Ok(())
    })
}

/// Lignes de l’index qui répond, et lignes qu’il attend.
fn counts(db: &Connection, module: &str, index: &str) -> AppResult<(i64, i64)> {
    let noted = store::noted_model(db)?.unwrap_or_default();
    // Le nouvel index répond déjà quand le modèle d’avant n’est plus là ; ses lignes manquantes attendent aussi.
    let building = store::next_model(db)?.filter(|(_, former)| !former).map(|(model, _)| model);
    let model = building.as_ref().unwrap_or(&noted);
    let indexed = store::count_indexed(db, module, index, model, building.is_none())?;
    let pending = store::count_pending(db, module, index, building.is_some())?;
    Ok((indexed, pending))
}

fn declared(space: &Space, module: &str, index: &str) -> AppResult<IndexDecl> {
    let mut problems = Vec::new();
    sync(space, module, &mut problems)?;
    let manifest = space.module(module)?;
    let found = manifest.semantic.into_iter().find(|declared| declared.id == index).ok_or_else(|| {
        AppError::new(format!("L’index sémantique « {index} » n’est pas déclaré dans `semantic` du module."))
    })?;
    if let Some(problem) = problems.iter().find(|problem| problem.file.contains(&format!("« {index} »"))) {
        return Err(AppError::new(format!("Index sémantique inutilisable : {}", problem.message)));
    }
    Ok(found)
}

pub fn status(space: &Space, module: &str, index: &str) -> AppResult<Value> {
    let declaration = declared(space, module, index)?;
    let db = space.open_database()?;
    let (indexed, pending) = counts(&db, module, index)?;
    let mut value = json!({ "indexed": indexed, "pending": pending });
    if !declaration.files.is_empty() {
        value["files"] = crate::functions::file_text::counts(space, module)?;
    }
    Ok(value)
}

/// Les lignes les plus proches du sens de `text`, avec leur similarité (de -1 à 1, plus grand = plus proche).
pub fn search(space: &Space, module: &str, index: &str, text: &str, limit: usize, model: &dyn Embedder) -> AppResult<Value> {
    let declaration = declared(space, module, index)?;
    let db = space.open_database()?;
    let stage = stage(&db, model)?;
    let (_, pending) = counts(&db, module, index)?;
    if text.trim().is_empty() {
        return Ok(json!({ "pending": pending, "results": [] }));
    }
    let question = [text.trim().to_string()];
    let (serving, noted, vectors) = match &stage {
        // L’index d’avant répond pendant que le nouveau se prépare.
        Stage::Building { noted, former: Some(former) } => (noted.as_str(), true, former.embed(&question, true)?),
        Stage::Building { former: None, .. } => (model.model(), false, model.embed(&question, true)?),
        Stage::Serving => (model.model(), true, model.embed(&question, true)?),
    };
    let query = vectors.into_iter().next().unwrap_or_default();
    // Une ligne vaut son passage le plus proche.
    let mut best: std::collections::HashMap<i64, f32> = Default::default();
    store::each_vector(&db, module, index, serving, noted, |row_id, vector| {
        let score = similarity(vector, &query);
        let entry = best.entry(row_id).or_insert(score);
        *entry = entry.max(score);
    })?;
    let mut scored: Vec<(i64, f32)> = best.into_iter().collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.truncate(limit.min(MAX_RESULTS));
    let key_sql = format!("SELECT {} FROM {} WHERE rowid = ?1", crate::kernel::sql::quoted(declaration.key()), crate::kernel::sql::quoted(&declaration.table));
    let mut results = Vec::new();
    for (row_id, score) in scored {
        let key = store::row_key(&db, &key_sql, row_id);
        if let Ok(key) = key {
            results.push(json!({ "key": key, "score": (f64::from(score) * 1000.0).round() / 1000.0 }));
        }
    }
    Ok(json!({ "pending": pending, "results": results }))
}

// ---------------------------------------------------------------------------------------------------------------
// Boucle de fond et commandes
// ---------------------------------------------------------------------------------------------------------------

fn wake() -> &'static tokio::sync::Notify {
    static WAKE: OnceLock<tokio::sync::Notify> = OnceLock::new();
    WAKE.get_or_init(tokio::sync::Notify::new)
}

pub fn kick() {
    wake().notify_one();
}

/// Le fournisseur des vecteurs a changé (`ai_providers`) : l’index se recalcule si le modèle n’est plus le même.
pub fn provider_changed() {
    kick();
}

/// Calcule en fond les vecteurs en attente, tant que le modèle est installé.
pub fn start(state: Arc<AppState>) {
    static QUIET: crate::kernel::quiet::Quiet = crate::kernel::quiet::Quiet::new();
    ensure_after_startup(&state);
    crate::kernel::blocking::spawn(async move {
        loop {
            let woken = tokio::time::timeout(Duration::from_secs(10), wake().notified()).await.is_ok();
            let _ = tokio::task::spawn_blocking(rest).await;
            let Some(space) = state.try_space() else { continue };
            let worker = state.clone();
            let result = tokio::task::spawn_blocking(move || -> AppResult<usize> {
                let Some(model) = embedder(&worker)? else { return Ok(0) };
                let excluded = excluded(&worker)?;
                let mut count = 0;
                // Un autre modèle ou un module qui n’est plus secret donnent du travail sans que la base change.
                QUIET.look(&space, &format!("{} {excluded:?}", model.model()), woken, || {
                    count = index_pending_except(&space, model.as_ref(), 512, &excluded)?;
                    AppResult::Ok(count == 0)
                })?;
                Ok(count)
            })
            .await;
            match result {
                Ok(Ok(count)) if count > 0 => {
                    state.emit("semantic:changed", Value::Null);
                    kick();
                }
                Ok(Err(error)) => log::error!("recherche sémantique : {}", error.message),
                _ => {}
            }
        }
    });
}

/// Modules dont les lignes ne partent pas vers le fournisseur des vecteurs : les modules secrets, quand il est public.
pub(crate) fn excluded(state: &AppState) -> AppResult<std::collections::BTreeSet<String>> {
    let provider = state.port::<dyn Engines>().resolve_blocking(state, Capability::Embeddings)?;
    let secrecy = state.port::<dyn Secrecy>();
    if secrecy.provider_secret(state, &provider) {
        return Ok(Default::default());
    }
    Ok(secrecy.secret_modules(state))
}

pub(crate) fn missing_model() -> AppError {
    AppError::new(
        "La recherche par le sens n’est pas encore installée : l’utilisateur télécharge son modèle dans Réglages › Modèles › Voir, entendre, chercher.",
    )
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        "semantic.model" => Some(Ok(model_status(state))),
        "semantic.download" => Some(download(state.clone()).map(|()| model_status(state))),
        "frame.semantic.search" | "frame.semantic.status" => {
            let state = state.clone();
            let command = command.to_string();
            let args = args.clone();
            let result = tokio::task::spawn_blocking(move || -> AppResult<Value> {
                let subject: Subject = arg(&args, "subject")?;
                let index: String = arg(&args, "index")?;
                let space = state.space()?;
                if command == "frame.semantic.status" {
                    let mut value = status(&space, &subject.module, &index)?;
                    let remote = state.port::<dyn Engines>().resolve_blocking(&state, Capability::Embeddings)?.remote().is_some();
                    value["model"] = if remote || serving(&state) { json!("ready") } else { model_status(&state)["status"].clone() };
                    return Ok(value);
                }
                let text: String = arg(&args, "text")?;
                if excluded(&state)?.contains(&subject.module) {
                    return Err(crate::ai::api::refused(&subject.module, "la recherche par le sens passe par une API publique."));
                }
                let limit: Option<usize> = opt_arg(&args, "limit")?;
                let model = embedder(&state)?.ok_or_else(missing_model)?;
                search(&space, &subject.module, &index, &text, limit.unwrap_or(10), model.as_ref())
            })
            .await
            .unwrap_or_else(|_| Err(AppError::new("La recherche par le sens a échoué.")));
            kick();
            Some(result)
        }
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    use crate::functions::adapters::embed_engines as engines;
    use crate::functions::semantic_models::{models_in_use, remove_former, Model, MODELS};
    use std::path::Path;
    use super::store::trigger_names;
    use crate::space::ModuleManifest;
    use crate::space::space_db::{apply_migrations, run};

    #[test]
    fn a_stored_vector_is_compared_without_a_copy() {
        for size in [0, 5, 16, 37, 1024] {
            let a: Vec<f32> = (0..size).map(|i| (i as f32 * 0.37).sin()).collect();
            let b: Vec<f32> = (0..size).map(|i| (i as f32 * 0.11).cos()).collect();
            let plain: f32 = a.iter().zip(&b).map(|(a, b)| a * b).sum();
            assert!((similarity(&store::to_blob(&a), &b) - plain).abs() < 1e-3, "{size}");
        }
    }

    /// Le vrai modèle, pour les bancs (`ALFRED_E5_DIR`, et `ALFRED_EMBED_MODEL` si ce n’est pas EmbeddingGemma ;
    /// `ALFRED_EMBED_CPU=1` : sans la carte graphique).
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    pub(crate) fn real_model() -> Option<Box<dyn Embedder>> {
        let dir = std::env::var_os("ALFRED_E5_DIR")?;
        Some(engines::open(Path::new(&dir), tested_model(MODELS[0].spec.repo), std::env::var_os("ALFRED_EMBED_CPU").is_some()).unwrap().0)
    }

    /// Banc de pertinence (`docs/bancs/recherche.json`, données inventées) : part des questions dont le bon document est
    /// premier, dans les 3 et dans les 10 premiers. Ne descend pas sous la mesure du 2026-12-23 (89, 95, 98 ;
    /// bge-m3 : 75, 87, 94).
    /// `ALFRED_E5_DIR=… cargo test --lib banc_ -- --ignored --nocapture`.
    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    #[test]
    #[ignore]
    fn banc_de_la_recherche_par_le_sens() {
        let Some(model) = real_model() else { return };
        let bench: Value = serde_json::from_str(include_str!("../../../docs/bancs/recherche.json")).unwrap();
        let documents: Vec<(&String, String)> = bench["documents"].as_object().unwrap().iter().map(|(id, text)| (id, text.as_str().unwrap().to_string())).collect();
        let vectors = model.embed(&documents.iter().map(|(_, text)| text.clone()).collect::<Vec<_>>(), false).unwrap();
        let (mut found, mut asked) = ([0; 3], 0);
        for question in bench["questions"].as_array().unwrap() {
            let expected: Vec<&str> = question["attendu"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            if expected.is_empty() {
                continue;
            }
            asked += 1;
            let query = &model.embed(&[question["question"].as_str().unwrap().to_string()], true).unwrap()[0];
            let mut ranked: Vec<(f32, &str)> = vectors.iter().zip(&documents).map(|(vector, (id, _))| (similarity(&store::to_blob(vector), query), id.as_str())).collect();
            ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
            let rank = ranked.iter().position(|(_, id)| expected.contains(id)).unwrap();
            for (slot, limit) in found.iter_mut().zip([1, 3, 10]) {
                *slot += usize::from(rank < limit);
            }
        }
        let shares = found.map(|count| (100.0 * count as f64 / asked as f64).round());
        println!("recherche par le sens, {} : premier {} %, 3 premiers {} %, 10 premiers {} %", model.model(), shares[0], shares[1], shares[2]);
        assert!(shares[0] >= 88.0 && shares[1] >= 94.0 && shares[2] >= 97.0, "{shares:?}");
    }

    /// Vecteurs de test : un sac de mots haché, assez pour vérifier que la ligne qui partage les mots de la question
    /// sort la première.
    struct Words;

    impl Embedder for Words {
        fn model(&self) -> &str {
            "mots"
        }

        fn embed(&self, texts: &[String], _query: bool) -> AppResult<Vec<Vec<f32>>> {
            Ok(texts
                .iter()
                .map(|text| {
                    let mut vector = vec![0.0f32; 64];
                    for word in text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 2) {
                        let hash = word.bytes().fold(7u32, |acc, byte| acc.wrapping_mul(31).wrapping_add(u32::from(byte)));
                        vector[(hash % 64) as usize] += 1.0;
                    }
                    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt().max(1e-6);
                    vector.iter().map(|value| value / norm).collect()
                })
                .collect())
        }
    }

    #[test]
    fn rows_are_queued_indexed_and_ranked_by_meaning() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let manifest = ModuleManifest {
            id: "notes".into(),
            name: "Notes".into(),
            semantic: vec![IndexDecl { id: "sens".into(), table: "notes_n".into(), key: "uid".into(), columns: vec!["titre".into(), "corps".into()], files: vec![] }],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("notes").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE notes_n (uid TEXT PRIMARY KEY, titre TEXT, corps TEXT);").unwrap();
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité', 'Montant de la facture électricité de mars')", &[], true).unwrap();
        assert!(apply_migrations(&space).unwrap().is_empty());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('b', 'Vacances', 'Réserver hôtel montagne')", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 0, "pending": 2 }));

        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 2);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 2, "pending": 0 }));
        let found = search(&space, "notes", "sens", "réserver un hôtel", 5, &Words).unwrap();
        assert_eq!(found["results"][0]["key"], "b", "{found}");

        // Une modification remet la ligne en file ; une suppression retire son vecteur.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Réserver hôtel et facture' WHERE uid = 'b'", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap()["pending"], 1);
        run(&space, "notes", "DELETE FROM notes_n WHERE uid = 'a'", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 1, "pending": 1 }));

        // Un autre module ne cherche pas dans cet index et ne lit pas les vecteurs.
        assert!(search(&space, "autre", "sens", "x", 5, &Words).is_err());
        assert!(run(&space, "notes", "SELECT * FROM _alfred_vectors", &[], false).is_err());
    }

    /// Un autre modèle : les mêmes mots, sous un autre nom.
    struct OtherWords;

    impl Embedder for OtherWords {
        fn model(&self) -> &str {
            "autres-mots"
        }

        fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
            Words.embed(texts, query)
        }
    }

    #[test]
    fn a_new_model_recomputes_the_whole_index() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let manifest = ModuleManifest {
            id: "notes".into(),
            name: "Notes".into(),
            semantic: vec![IndexDecl { id: "sens".into(), table: "notes_n".into(), key: "uid".into(), columns: vec!["corps".into()], files: vec![] }],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("notes").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE notes_n (uid TEXT PRIMARY KEY, corps TEXT);").unwrap();
        assert!(apply_migrations(&space).unwrap().is_empty());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 2);
        // Les vecteurs d’un autre modèle ne servent pas : tout repart en file, la recherche attend le recalcul.
        let found = search(&space, "notes", "sens", "hôtel", 5, &OtherWords).unwrap();
        assert_eq!(found, json!({ "pending": 2, "results": [] }));
        assert_eq!(index_pending(&space, &OtherWords, 100).unwrap(), 2);
        assert_eq!(search(&space, "notes", "sens", "réserver hôtel", 5, &OtherWords).unwrap()["results"][0]["key"], "b");
        // Le même modèle ne recalcule rien.
        assert_eq!(index_pending(&space, &OtherWords, 100).unwrap(), 0);
    }

    /// Un espace dont l’index `notes/sens` porte sur `corps`.
    fn notes_space(dir: &Path) -> Space {
        let space = Space::open_or_create(dir, Some("Test")).unwrap();
        let manifest = ModuleManifest {
            id: "notes".into(),
            name: "Notes".into(),
            semantic: vec![IndexDecl { id: "sens".into(), table: "notes_n".into(), key: "uid".into(), columns: vec!["corps".into()], files: vec![] }],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("notes").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE notes_n (uid TEXT PRIMARY KEY, corps TEXT);").unwrap();
        assert!(apply_migrations(&space).unwrap().is_empty());
        space
    }

    /// Un nouveau modèle, sur un poste qui a encore l’ancien (« mots »).
    struct Upgrade;

    impl Embedder for Upgrade {
        fn model(&self) -> &str {
            "nouveau"
        }

        fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>> {
            // Une autre longueur : un mélange des deux index ne trouverait rien.
            Ok(Words.embed(texts, query)?.into_iter().map(|vector| [vec![0.0; 8], vector].concat()).collect())
        }

        fn former(&self, name: &str) -> Option<Arc<dyn Embedder>> {
            (name == "mots").then(|| Arc::new(Words) as _)
        }
    }

    fn first(space: &Space, question: &str, model: &dyn Embedder) -> Value {
        search(space, "notes", "sens", question, 5, model).unwrap()["results"][0]["key"].clone()
    }

    #[test]
    fn the_former_index_answers_until_the_new_one_is_complete() {
        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        for i in 0..40 {
            run(&space, "notes", &format!("INSERT INTO notes_n VALUES ('n{i}', 'Compte rendu numéro {i}')"), &[], true).unwrap();
        }
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 42);

        // Le nouvel index commence : l’ancien répond, complet.
        assert_eq!(index_pending(&space, &Upgrade, 1).unwrap(), BATCH);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 42, "pending": 0 }));
        assert_eq!(first(&space, "réserver hôtel", &Upgrade), "b");

        // Une ligne ajoutée, une modifiée, une effacée pendant ce temps : l’ancien index les suit.
        run(&space, "notes", "INSERT INTO notes_n VALUES ('c', 'Rendez-vous dentiste')", &[], true).unwrap();
        run(&space, "notes", "UPDATE notes_n SET corps = 'Plombier fuite cuisine' WHERE uid = 'a'", &[], true).unwrap();
        run(&space, "notes", "DELETE FROM notes_n WHERE uid = 'b'", &[], true).unwrap();
        assert_eq!(index_pending(&space, &Upgrade, 1).unwrap(), 2);
        assert_eq!(first(&space, "dentiste", &Upgrade), "c");
        assert_eq!(first(&space, "plombier cuisine", &Upgrade), "a");
        assert_ne!(first(&space, "réserver hôtel", &Upgrade), "b");
        assert_eq!(store::noted_model(&crate::space::space_db::open(&space).unwrap()).unwrap().as_deref(), Some("mots"));

        // La fin : le nouveau modèle répond seul, l’ancien index est effacé, rien ne se recalcule.
        index_pending(&space, &Upgrade, 1_000).unwrap();
        let db = crate::space::space_db::open(&space).unwrap();
        assert_eq!(store::noted_model(&db).unwrap().as_deref(), Some("nouveau"));
        let others: i64 = db.query_row("SELECT (SELECT count(*) FROM _alfred_vectors) + (SELECT count(*) FROM _alfred_passages WHERE model <> 'nouveau')", [], |row| row.get(0)).unwrap();
        assert_eq!(others, 0);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 42, "pending": 0 }));
        assert_eq!(first(&space, "dentiste", &Upgrade), "c");
        assert_eq!(first(&space, "plombier cuisine", &Upgrade), "a");
        assert_eq!(index_pending(&space, &Upgrade, 100).unwrap(), 0);
    }

    /// Le nouveau modèle s’en va avant la fin (abîmé, service coupé) : l’ancien index n’a rien perdu.
    #[test]
    fn an_abandoned_index_leaves_the_former_one_whole() {
        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        // Une ligne change juste avant le changement de modèle : son ancien vecteur n’est plus juste.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Plombier fuite cuisine' WHERE uid = 'a'", &[], true).unwrap();
        search(&space, "notes", "sens", "hôtel", 5, &Upgrade).unwrap();
        assert_eq!(first(&space, "réserver hôtel", &Words), "b");
        assert_eq!(index_pending(&space, &Words, 100).unwrap(), 1, "seule la ligne changée se recalcule");
        assert_eq!(first(&space, "plombier cuisine", &Words), "a");
    }

    /// L’espace d’une version d’avant les passages : ses vecteurs servent, ses déclencheurs se remplacent sans recalcul.
    #[test]
    fn an_index_from_before_the_passages_keeps_its_vectors() {
        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        run(&space, "notes", "INSERT INTO notes_n VALUES ('a', 'Facture électricité'), ('b', 'Réserver hôtel montagne')", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        {
            let db = crate::space::space_db::open(&space).unwrap();
            db.execute_batch("INSERT INTO _alfred_vectors (module, idx, row_id, vector) SELECT module, idx, row_id, vector FROM _alfred_passages; DELETE FROM _alfred_passages;").unwrap();
            let name = &trigger_names("notes", "sens")[2];
            db.execute_batch(&format!("DROP TRIGGER {0}; CREATE TRIGGER {0} AFTER DELETE ON notes_n BEGIN DELETE FROM _alfred_vectors WHERE row_id = old.rowid; END;", crate::kernel::sql::quoted(name))).unwrap();
            for name in &trigger_names("notes", "sens")[..2] {
                let sql: String = db.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [name], |row| row.get(0)).unwrap();
                assert!(!sql.contains("_alfred_vector_next"), "{sql}");
            }
            assert!(store::triggers(&db, "notes", "sens").unwrap() == store::Triggers::Older);
        }
        assert!(apply_migrations(&space).unwrap().is_empty());
        assert!(store::triggers(&crate::space::space_db::open(&space).unwrap(), "notes", "sens").unwrap() == store::Triggers::Intact);
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 2, "pending": 0 }));
        assert_eq!(first(&space, "réserver hôtel", &Words), "b");
        run(&space, "notes", "DELETE FROM notes_n WHERE uid = 'b'", &[], true).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap()["indexed"], 1);
        // Une ligne modifiée quitte l’ancienne table : pas de vecteur périmé à côté du nouveau.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Plombier fuite cuisine' WHERE uid = 'a'", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        assert_eq!(status(&space, "notes", "sens").unwrap(), json!({ "indexed": 1, "pending": 0 }));
        let score = |question| search(&space, "notes", "sens", question, 5, &Words).unwrap()["results"][0]["score"].as_f64().unwrap();
        assert!(score("plombier cuisine") > score("facture électricité") + 0.3);
    }

    /// Le modèle d’avant ne se libère que lorsque ni l’espace ni la mémoire ne le lisent.
    #[test]
    fn a_former_model_is_free_only_when_no_index_reads_it() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let space = state.space().unwrap();
        let db = crate::space::space_db::open(&space).unwrap();
        store::ensure_tables(&db).unwrap();
        db.execute("INSERT INTO _alfred_vector_model (id, model) VALUES (1, 'BAAI/bge-m3')", []).unwrap();
        db.execute("INSERT INTO _alfred_vector_next_model (id, model, former) VALUES (1, 'nouveau', 1)", []).unwrap();
        assert_eq!(models_in_use(&state).unwrap(), ["BAAI/bge-m3"]);
        store::finish(&db, "nouveau").unwrap();
        assert_eq!(models_in_use(&state).unwrap(), ["nouveau"]);
        // Un modèle absent ou encore lu ne s’efface pas.
        assert!(remove_former(&state, "org/inconnu").is_err());
    }

    #[test]
    fn a_long_text_is_found_by_its_end() {
        let filler = "Compte rendu ordinaire sans rien de spécial. ".repeat(200);
        let parts = passages(&format!("{filler}Réserver hôtel montagne."));
        assert!(parts.len() > 5 && parts.iter().all(|part| part.chars().count() <= PASSAGE), "{}", parts.len());
        assert!(parts.iter().all(|part| part.starts_with(|c: char| c.is_alphabetic()) && part.ends_with('.')), "{parts:#?}");
        assert!(parts.last().unwrap().ends_with("Réserver hôtel montagne."));
        assert_eq!(passages("court"), ["court"]);
        assert!(passages(" \n ").is_empty());
        assert_eq!(passages(&"é".repeat(100_000)).len(), MAX_PASSAGES);

        let dir = tempfile::tempdir().unwrap();
        let space = notes_space(dir.path());
        run(&space, "notes", &format!("INSERT INTO notes_n VALUES ('long', '{filler}Réserver hôtel montagne.'), ('court', 'Réserver une table')"), &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        let found = search(&space, "notes", "sens", "hôtel montagne", 5, &Words).unwrap();
        assert_eq!(found["results"][0]["key"], "long", "{found}");
        assert_eq!(found["results"].as_array().unwrap().len(), 2, "une ligne ne sort qu’une fois");
        // Raccourci, il ne garde aucun passage d’avant.
        run(&space, "notes", "UPDATE notes_n SET corps = 'Rien' WHERE uid = 'long'", &[], true).unwrap();
        index_pending(&space, &Words, 100).unwrap();
        let left: i64 = crate::space::space_db::open(&space).unwrap().query_row("SELECT count(*) FROM _alfred_passages", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 2);
    }

    pub(in crate::functions) fn tested_model(default: &str) -> &'static Model {
        Model::of(&std::env::var("ALFRED_EMBED_MODEL").unwrap_or_else(|_| default.into())).unwrap()
    }
}
