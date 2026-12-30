//! Texte des fichiers des modules, pour leurs index. Un index de recherche (`search`) ou de sens (`semantic`) peut
//! nommer dans `files` des colonnes qui portent l’identifiant d’un fichier du module (ou une liste JSON
//! d’identifiants) : le texte de ces fichiers compte alors avec la ligne, y compris celui des images et des pages de
//! PDF scannées, lu par l’OCR local.
//!
//! Lire un fichier prend du temps (0,3 s par image ou page scannée) : les déclencheurs des index mettent seulement
//! les fichiers en file (`_alfred_file_text`, état `pending`) ; une boucle de fond en extrait le texte avec
//! `documents::extract_text`, le garde (un même contenu, même empreinte, n’est lu qu’une fois par module), puis
//! remet à jour les lignes qui citent le fichier. Sans modèle d’OCR, une image ou un PDF scanné attend (`ocr`) ; le
//! fichier est relu dès que le modèle est installé. Chaque module ne voit que ses fichiers et ses index.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::kernel::error::AppResult;
use crate::documents::api::{Ocr, Reading, Source};
use crate::space::api::IndexDecl;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Un fichier par passage : la lecture reste en arrière-plan, sans retenir l’ordinateur.
const BATCH: usize = 1;
/// Pause entre deux fichiers.
const GAP: Duration = Duration::from_secs(2);

pub fn ensure_table(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS _alfred_file_text (
           module TEXT NOT NULL, file_id TEXT NOT NULL,
           status TEXT NOT NULL DEFAULT 'pending', -- pending, done, ocr (attend le modèle d’OCR), failed
           sha256 TEXT, text TEXT, error TEXT, PRIMARY KEY (module, file_id));
         CREATE INDEX IF NOT EXISTS _alfred_file_text_status ON _alfred_file_text (status);",
    )?;
    Ok(())
}

/// Identifiants de fichiers d’une valeur de colonne : un identifiant seul, ou une liste JSON d’identifiants.
fn ids_sql(value: &str) -> String {
    format!(
        "(SELECT value FROM json_each(CASE WHEN json_valid({value}) AND json_type({value}) = 'array' THEN {value} ELSE json_array({value}) END) \
         WHERE value IS NOT NULL AND value <> '')"
    )
}

/// Texte des fichiers que citent les colonnes `files` d’une ligne (`row` : `new.`, `old.` ou `t.`), vide s’il n’est
/// pas encore lu.
pub fn text_sql(module: &str, files: &[String], row: &str) -> String {
    let parts: Vec<String> = files
        .iter()
        .map(|column| {
            format!(
                "COALESCE((SELECT group_concat(ft.text, char(10)) FROM _alfred_file_text AS ft \
                 WHERE ft.module = {} AND ft.text IS NOT NULL AND ft.file_id IN {}), '')",
                crate::kernel::sql::literal(module),
                ids_sql(&format!("{row}{}", crate::kernel::sql::quoted(column)))
            )
        })
        .collect();
    parts.join(" || char(10) || ")
}

/// Instructions de déclencheur qui mettent en file les fichiers cités par la ligne `new`.
pub fn enqueue_sql(module: &str, files: &[String]) -> String {
    files
        .iter()
        .map(|column| {
            format!(
                "INSERT OR IGNORE INTO _alfred_file_text (module, file_id) SELECT {}, value FROM {};",
                crate::kernel::sql::literal(module),
                ids_sql(&format!("new.{}", crate::kernel::sql::quoted(column)))
            )
        })
        .collect()
}

/// Condition « la ligne `t` cite le fichier `?1` ».
fn cites_sql(files: &[String]) -> String {
    files.iter().map(|column| format!("?1 IN {}", ids_sql(&format!("t.{}", crate::kernel::sql::quoted(column))))).collect::<Vec<_>>().join(" OR ")
}

/// Met en file les fichiers déjà cités par les lignes de la table d’un index.
pub fn enqueue_existing(db: &Connection, module: &str, index: &IndexDecl) -> AppResult<()> {
    for column in &index.files {
        let value = format!("t.{}", crate::kernel::sql::quoted(column));
        db.execute(
            &format!(
                "INSERT OR IGNORE INTO _alfred_file_text (module, file_id) SELECT ?1, j.value FROM {} AS t,                  json_each(CASE WHEN json_valid({value}) AND json_type({value}) = 'array' THEN {value} ELSE json_array({value}) END) AS j                  WHERE j.value IS NOT NULL AND j.value <> ''",
                crate::kernel::sql::quoted(&index.table),
            ),
            [module],
        )?;
    }
    Ok(())
}

pub fn drop_module(db: &Connection, module: &str) -> AppResult<()> {
    ensure_table(db)?;
    db.execute("DELETE FROM _alfred_file_text WHERE module = ?1", [module])?;
    Ok(())
}

/// Remet à jour les lignes des index du module qui citent `file` : le sens est recalculé, la recherche plein texte
/// reçoit le nouveau texte.
fn refresh_citing(db: &Connection, space: &Space, module: &str, file: &str) {
    let Ok(manifest) = space.module(module) else { return };
    for index in manifest.semantic.iter().filter(|index| !index.files.is_empty()) {
        let _ = db.execute(
            &format!(
                "INSERT OR IGNORE INTO _alfred_vector_queue (module, idx, row_id) SELECT ?2, ?3, t.rowid FROM {} AS t WHERE {}",
                crate::kernel::sql::quoted(&index.table),
                cites_sql(&index.files)
            ),
            params![file, module, index.id],
        );
    }
    for index in manifest.search.iter().filter(|index| !index.files.is_empty()) {
        let _ = crate::functions::module_search::refresh_rows(db, module, index, &format!("WHERE {}", cites_sql(&index.files)), file);
    }
}

/// Un fichier retiré du module : son texte quitte les index.
pub fn forget(space: &Space, module: &str, file: &str) -> AppResult<()> {
    let db = space.open_database()?;
    ensure_table(&db)?;
    if db.execute("DELETE FROM _alfred_file_text WHERE module = ?1 AND file_id = ?2", params![module, file])? > 0 {
        refresh_citing(&db, space, module, file);
    }
    Ok(())
}

/// Ce qu’il reste à lire des fichiers d’un module.
pub fn counts(space: &Space, module: &str) -> AppResult<Value> {
    let db = space.open_database()?;
    ensure_table(&db)?;
    let count = |status: &str| -> AppResult<i64> {
        Ok(db.query_row("SELECT count(*) FROM _alfred_file_text WHERE module = ?1 AND status = ?2", params![module, status], |row| row.get(0))?)
    };
    Ok(json!({ "pending": count("pending")?, "waitingOcr": count("ocr")?, "failed": count("failed")? }))
}

/// Lit le texte d’au plus `limit` fichiers en file ; rend le nombre de fichiers traités. Avec l’OCR, les fichiers
/// qui l’attendaient repassent en file.
pub fn process_pending(space: &Space, reading: &dyn Reading, ocr: Option<&dyn Ocr>, limit: usize) -> AppResult<usize> {
    let db = space.open_database()?;
    ensure_table(&db)?;
    if ocr.is_some() {
        db.execute("UPDATE _alfred_file_text SET status = 'pending' WHERE status = 'ocr'", [])?;
    }
    let pending: Vec<(String, String)> = {
        let mut statement = db.prepare("SELECT module, file_id FROM _alfred_file_text WHERE status = 'pending' LIMIT ?1")?;
        let rows = statement.query_map([limit as i64], |row| Ok((row.get(0)?, row.get(1)?)))?.filter_map(Result::ok).collect();
        rows
    };
    let missing_model = crate::documents::api::missing_model().message;
    for (module, file) in &pending {
        let (status, sha256, text, error) = match crate::functions::module_files::read(space, module, file) {
            Err(error) => ("failed", None, None, Some(error.message)),
            Ok((info, bytes)) => {
                // Même contenu déjà lu dans ce module : pas de seconde lecture.
                let known: Option<String> = db
                    .query_row(
                        "SELECT text FROM _alfred_file_text WHERE module = ?1 AND sha256 = ?2 AND status = 'done' AND text IS NOT NULL LIMIT 1",
                        params![module, info.sha256],
                        |row| row.get(0),
                    )
                    .optional()?;
                match known {
                    Some(text) => ("done", Some(info.sha256), Some(text), None),
                    None => match reading.extract(&Source { name: &info.name, mime: &info.mime, sha256: &info.sha256, bytes: &bytes }, ocr) {
                        Ok(read) => {
                            let waiting = read["unreadPages"].as_array().is_some_and(|pages| !pages.is_empty());
                            let text = read["text"].as_str().unwrap_or_default().to_string();
                            (if waiting { "ocr" } else { "done" }, Some(info.sha256), Some(text), None)
                        }
                        Err(error) if error.message == missing_model => ("ocr", Some(info.sha256), None, None),
                        Err(error) => ("failed", Some(info.sha256), None, Some(error.message)),
                    },
                }
            }
        };
        db.execute(
            "UPDATE _alfred_file_text SET status = ?3, sha256 = ?4, text = ?5, error = ?6 WHERE module = ?1 AND file_id = ?2",
            params![module, file, status, sha256, text, error],
        )?;
        if text.is_some() {
            refresh_citing(&db, space, module, file);
        }
    }
    Ok(pending.len())
}

fn wake() -> &'static tokio::sync::Notify {
    static WAKE: OnceLock<tokio::sync::Notify> = OnceLock::new();
    WAKE.get_or_init(tokio::sync::Notify::new)
}

/// Réveille la boucle (modèle d’OCR installé).
pub fn kick() {
    wake().notify_one();
}

/// L’ordinateur est-il occupé ? Charge moyenne de la dernière minute au-delà des trois quarts des cœurs (Mac,
/// Linux). Sous Windows, pas de mesure : la pause entre deux fichiers et la priorité basse du processus suffisent.
fn busy() -> bool {
    #[cfg(unix)]
    {
        let mut load = [0f64; 3];
        // SAFETY : `getloadavg` écrit au plus 1 valeur dans le tableau donné.
        let read = unsafe { libc::getloadavg(load.as_mut_ptr(), 1) };
        let cores = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) as f64;
        read == 1 && load[0] > cores * 0.75
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Lit en fond le texte des fichiers en file, dans l’espace ouvert : un fichier à la fois, une pause entre deux, et
/// rien tant que l’ordinateur est occupé. Le processus de l’OCR tourne en priorité basse (`ocr::worker_main`).
pub fn start(state: Arc<AppState>) {
    static QUIET: crate::kernel::quiet::Quiet = crate::kernel::quiet::Quiet::new();
    crate::kernel::blocking::spawn(async move {
        loop {
            let woken = tokio::time::timeout(Duration::from_secs(10), wake().notified()).await.is_ok();
            let Some(space) = state.try_space() else { continue };
            if busy() {
                continue;
            }
            let worker = state.clone();
            let result = tokio::task::spawn_blocking(move || {
                let reading = worker.port::<dyn Reading>();
                let ocr = reading.local_ocr(&worker);
                // L’OCR qui s’installe rend leur tour aux fichiers qui l’attendaient, sans que la base change.
                let context = if ocr.is_some() { "ocr" } else { "" };
                let mut count = 0;
                QUIET.look(&space, context, woken, || {
                    count = process_pending(&space, reading.as_ref(), ocr.as_deref(), BATCH)?;
                    AppResult::Ok(count == 0)
                })?;
                AppResult::Ok(count)
            })
            .await;
            match result {
                Ok(Ok(count)) if count > 0 => {
                    crate::functions::module_semantic::kick();
                    tokio::time::sleep(GAP).await;
                    kick();
                }
                Ok(Err(error)) => log::error!("texte des fichiers : {}", error.message),
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::error::AppError;
    use crate::functions::module_search::{query, Query};
    use crate::functions::module_semantic::{index_pending, status, Embedder};
    use crate::space::ModuleManifest;
    use crate::space::space_db::{apply_migrations, run};
    use rusqlite::types::Value as SqlValue;

    /// OCR de test : chaque image lue est notée, son texte est fixe.
    fn reading() -> Arc<dyn Reading> {
        let data = tempfile::tempdir().unwrap();
        AppState::new(data.path()).unwrap().port::<dyn Reading>()
    }

    struct FakeOcr(std::cell::RefCell<usize>);

    impl Ocr for FakeOcr {
        fn image(&self, _bytes: &[u8]) -> AppResult<Value> {
            *self.0.borrow_mut() += 1;
            Ok(json!({ "text": "Facture chaudière n° 2026-1142", "lines": [] }))
        }

        fn pdf(&self, _bytes: &[u8], _pages: Option<&[usize]>) -> AppResult<Vec<(usize, String)>> {
            Err(AppError::new("pas de PDF ici"))
        }
    }

    /// Vecteurs de test : on vérifie seulement ce qui part au calcul.
    struct Seen(std::sync::Mutex<Vec<String>>);

    impl Embedder for Seen {
        fn embed(&self, texts: &[String], _query: bool) -> AppResult<Vec<Vec<f32>>> {
            self.0.lock().unwrap().extend(texts.iter().cloned());
            Ok(texts.iter().map(|_| vec![1.0]).collect())
        }

        fn model(&self) -> &str {
            "vu"
        }
    }

    fn search(space: &Space, text: &str) -> Value {
        query(space, "pieces", &Query { index: "texte", text, limit: 10, offset: 0, raw: false, prefix: true }).unwrap()
    }

    fn keys(found: &Value) -> Vec<String> {
        found["results"].as_array().unwrap().iter().map(|result| result["key"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn the_text_of_cited_files_is_read_in_the_background_and_indexed_with_the_row() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let index = |id: &str| IndexDecl {
            id: id.into(),
            table: "pieces_p".into(),
            key: "uid".into(),
            columns: vec!["titre".into()],
            files: vec!["fichier".into()],
        };
        let manifest = ModuleManifest {
            id: "pieces".into(),
            name: "Pièces".into(),
            search: vec![index("texte")],
            semantic: vec![index("sens")],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("pieces").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE pieces_p (uid TEXT PRIMARY KEY, titre TEXT, fichier TEXT);").unwrap();

        let scan = crate::functions::module_files::save(&space, "pieces", "scan.png", None, b"image-1").unwrap();
        let copy = crate::functions::module_files::save(&space, "pieces", "copie.png", None, b"image-1").unwrap();
        let note = crate::functions::module_files::save(&space, "pieces", "note.txt", None, "Relevé du compteur d’eau".as_bytes()).unwrap();
        let archive = crate::functions::module_files::save(&space, "pieces", "lot.zip", None, b"PK").unwrap();
        let insert = |uid: &str, titre: &str, fichier: String| {
            let values = [SqlValue::Text(uid.into()), SqlValue::Text(titre.into()), SqlValue::Text(fichier)];
            run(&space, "pieces", "INSERT INTO pieces_p (uid, titre, fichier) VALUES (?1, ?2, ?3)", &values, true).unwrap();
        };
        // Une ligne écrite avant l’index, puis des lignes suivies par ses déclencheurs ; une liste JSON compte aussi.
        insert("a", "Dossier A", scan.id.clone());
        let problems = apply_migrations(&space).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        insert("b", "Dossier B", json!([note.id, archive.id]).to_string());
        insert("c", "Dossier C", copy.id.clone());
        assert_eq!(counts(&space, "pieces").unwrap(), json!({ "pending": 4, "waitingOcr": 0, "failed": 0 }));
        assert!(search(&space, "compteur")["results"].as_array().unwrap().is_empty(), "rien n’est lu pendant l’écriture");

        // Sans modèle d’OCR : le texte est lu, les images attendent, un fichier illisible le dit.
        assert_eq!(process_pending(&space, reading().as_ref(), None, 10).unwrap(), 4);
        assert_eq!(counts(&space, "pieces").unwrap(), json!({ "pending": 0, "waitingOcr": 2, "failed": 1 }));
        assert_eq!(keys(&search(&space, "compteur eau")), ["b"]);
        assert!(keys(&search(&space, "chaudiere")).is_empty());

        // Le modèle installé : les images repassent, un même contenu n’est lu qu’une fois.
        let ocr = FakeOcr(Default::default());
        assert_eq!(process_pending(&space, reading().as_ref(), Some(&ocr), 10).unwrap(), 2);
        assert_eq!(*ocr.0.borrow(), 1);
        let mut found = keys(&search(&space, "chaudiere 2026"));
        found.sort();
        assert_eq!(found, ["a", "c"]);
        assert_eq!(status(&space, "pieces", "sens").unwrap()["files"], json!({ "pending": 0, "waitingOcr": 0, "failed": 1 }));

        // Le sens : chaque ligne part au calcul avec le texte de ses fichiers.
        let seen = Seen(Default::default());
        index_pending(&space, &seen, 100).unwrap();
        let texts = seen.0.lock().unwrap().clone();
        assert!(texts.iter().any(|text| text.contains("Dossier A") && text.contains("Facture chaudière")), "{texts:?}");
        assert!(texts.iter().any(|text| text.contains("Dossier B") && text.contains("compteur d’eau")), "{texts:?}");

        // Un nouveau texte de fichier remet la ligne en calcul ; un fichier retiré quitte les index.
        crate::functions::module_files::remove(&space, "pieces", &scan.id).unwrap();
        assert_eq!(keys(&search(&space, "chaudiere")), ["c"]);
        assert_eq!(status(&space, "pieces", "sens").unwrap()["pending"], 1);

        // Les modules ne lisent ni ce texte ni celui d’un autre module.
        assert!(run(&space, "pieces", "SELECT * FROM _alfred_file_text", &[], false).is_err());
    }

    #[test]
    fn a_wrong_files_column_is_reported_by_check() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let manifest = ModuleManifest {
            id: "pieces".into(),
            name: "Pièces".into(),
            search: vec![IndexDecl {
                id: "texte".into(),
                table: "pieces_p".into(),
                key: "uid".into(),
                columns: vec!["titre".into()],
                files: vec!["absente".into()],
            }],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("pieces").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE pieces_p (uid TEXT PRIMARY KEY, titre TEXT);").unwrap();
        let problems = apply_migrations(&space).unwrap();
        assert!(problems.iter().any(|problem| problem.message.contains("« absente »")), "{problems:?}");
    }

    /// L’OCR du processus d’Alfred, lancé à part (mesure).
    struct WorkerOcr(crate::platform::compute_worker::Worker, tempfile::TempDir);

    impl Ocr for WorkerOcr {
        fn image(&self, bytes: &[u8]) -> AppResult<Value> {
            use base64::Engine as _;
            self.0.call(&json!({ "image": base64::engine::general_purpose::STANDARD.encode(bytes) })).map_err(|failure| failure.into_error())
        }

        fn pdf(&self, bytes: &[u8], pages: Option<&[usize]>) -> AppResult<Vec<(usize, String)>> {
            let path = self.1.path().join("lu.pdf");
            std::fs::write(&path, bytes)?;
            let path = path.to_string_lossy().to_string();
            let all = match pages {
                Some(pages) => pages.to_vec(),
                None => {
                    let count = self.0.call(&json!({ "pdf": path })).map_err(|failure| failure.into_error())?["pages"].as_u64().unwrap_or(0);
                    (0..count as usize).collect()
                }
            };
            all.into_iter()
                .map(|page| {
                    let reply = self.0.call(&json!({ "pdf": path, "page": page })).map_err(|failure| failure.into_error())?;
                    Ok((page, reply["text"].as_str().unwrap_or_default().to_string()))
                })
                .collect()
        }
    }

    /// Mesure sur de vrais fichiers, un par un comme dans Alfred. `OCR_EXE` : l’exécutable d’Alfred ; `OCR_DET`,
    /// `OCR_REC` : les dossiers du modèle ; `OCR_FILES` : les fichiers, séparés par `:`.
    #[test]
    #[ignore = "mesure : lance le processus de l’OCR"]
    fn measure_indexing_time_on_real_files() {
        let var = |name: &str| std::env::var(name).unwrap();
        let worker = crate::platform::compute_worker::Worker::start(
            std::path::Path::new(&var("OCR_EXE")),
            &[crate::documents::ocr::WORKER_FLAG, &var("OCR_DET")],
            std::path::Path::new(&var("OCR_REC")),
        )
        .ok()
        .unwrap();
        let ocr = WorkerOcr(worker, tempfile::tempdir().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Mesure")).unwrap();
        let manifest = ModuleManifest {
            id: "pieces".into(),
            name: "Pièces".into(),
            search: vec![IndexDecl { id: "texte".into(), table: "pieces_p".into(), key: "uid".into(), columns: vec!["titre".into()], files: vec!["fichier".into()] }],
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir("pieces").join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), "CREATE TABLE pieces_p (uid TEXT PRIMARY KEY, titre TEXT, fichier TEXT);").unwrap();
        assert!(apply_migrations(&space).unwrap().is_empty());
        for (number, path) in var("OCR_FILES").split(':').enumerate() {
            let name = std::path::Path::new(path).file_name().unwrap().to_string_lossy().to_string();
            let saved = crate::functions::module_files::save(&space, "pieces", &name, None, &std::fs::read(path).unwrap()).unwrap();
            let values = [SqlValue::Text(number.to_string()), SqlValue::Text(name.clone()), SqlValue::Text(saved.id)];
            run(&space, "pieces", "INSERT INTO pieces_p (uid, titre, fichier) VALUES (?1, ?2, ?3)", &values, true).unwrap();
            let started = std::time::Instant::now();
            assert_eq!(process_pending(&space, reading().as_ref(), Some(&ocr), 1).unwrap(), 1);
            let db = crate::space::space_db::open(&space).unwrap();
            let (status, length): (String, i64) = db
                .query_row("SELECT status, length(coalesce(text, '')) FROM _alfred_file_text ORDER BY rowid DESC LIMIT 1", [], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap();
            println!("{name} : {:.2} s, {status}, {length} caractères", started.elapsed().as_secs_f64());
        }
        println!("{}", search(&space, "facture")["total"]);
    }
}
