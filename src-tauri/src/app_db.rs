//! Base d’Alfred, hors de l’espace : ce que l’agent ne doit pas pouvoir modifier en éditant un fichier (accords de
//! permission), et ce qui est propre au poste (réglages, journal, index des conversations).

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::error::AppResult;

/// Ouvre la base du poste. Un fichier abîmé (arrêt brutal du poste, copie interrompue) n’empêche plus Alfred de
/// s’ouvrir : il est mis de côté, jamais effacé, et la dernière copie saine (`app_backups`) prend sa place, ou une base
/// neuve. Une autre panne (disque plein, base verrouillée, droits) ne dit rien du fichier : il reste en place et l’erreur
/// remonte.
pub fn open(path: &Path) -> AppResult<(Connection, Option<Damaged>)> {
    let failure = match ready(path) {
        Ok(db) => return Ok((db, None)),
        Err(error) => error,
    };
    if !is_damaged(path) {
        return Err(failure);
    }
    let kept = set_aside(path)?;
    let restored = crate::app_backups::restore(path);
    Ok((ready(path)?, Some(Damaged { kept, restored })))
}

/// Une base abîmée, remplacée à l’ouverture.
pub struct Damaged {
    /// Où elle est gardée.
    pub kept: PathBuf,
    /// Date de la copie qui la remplace ; `None` : une base neuve.
    pub restored: Option<chrono::DateTime<chrono::Utc>>,
}

/// Base ouverte, à jour, et dont les réglages se lisent.
fn ready(path: &Path) -> AppResult<Connection> {
    let db = Connection::open(path)?;
    migrate(&db)?;
    crate::agents::task_course::interrupt(&db)?;
    let mut settings = db.prepare("SELECT value FROM settings")?;
    settings.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    drop(settings);
    Ok(db)
}

/// SQLite dit-il que le contenu du fichier est abîmé ?
fn is_damaged(path: &Path) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match Connection::open(path).and_then(|db| db.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))) {
        Ok(answer) => answer != "ok",
        Err(error) => matches!(error.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)),
    }
}

/// Renomme la base abîmée, avec ses fichiers `-wal` et `-shm` : eux d’abord, une base neuve ne doit pas les lire.
fn set_aside(path: &Path) -> AppResult<PathBuf> {
    let kept = path.with_file_name(format!("alfred-abime-{}.sqlite", chrono::Local::now().format("%Y-%m-%d-%H%M%S")));
    let beside = |path: &Path, suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    for suffix in ["-wal", "-shm"] {
        crate::best_effort::missing_ok(std::fs::rename(beside(path, suffix), beside(&kept, suffix)))?;
    }
    std::fs::rename(path, &kept)?;
    Ok(kept)
}

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS grants (
           space TEXT NOT NULL, subject TEXT NOT NULL, resource TEXT NOT NULL, granted_at TEXT NOT NULL,
           PRIMARY KEY (space, subject, resource));
         CREATE TABLE IF NOT EXISTS journal (
           id INTEGER PRIMARY KEY AUTOINCREMENT, space TEXT NOT NULL, at TEXT NOT NULL, kind TEXT NOT NULL,
           subject TEXT NOT NULL, status TEXT NOT NULL, duration_ms INTEGER, summary TEXT NOT NULL, detail TEXT);
         CREATE INDEX IF NOT EXISTS journal_space_at ON journal (space, id DESC);
         CREATE TABLE IF NOT EXISTS conversations (
           id TEXT PRIMARY KEY, space TEXT NOT NULL, updated_at TEXT NOT NULL, data TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS conversations_space ON conversations (space, updated_at DESC);
         CREATE TABLE IF NOT EXISTS agent_page_specs (
             conversation TEXT PRIMARY KEY,
             space TEXT NOT NULL,
             module TEXT NOT NULL,
             page TEXT NOT NULL,
             spec TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS mockup_gates (conversation TEXT PRIMARY KEY, data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS agent_scopes (
           conversation TEXT PRIMARY KEY, module TEXT NOT NULL, functions TEXT NOT NULL);",
    )?;
    // En-tête de chaque conversation (elle sans ses tours), écrit avec elle : lister les conversations ne relit plus
    // tout leur historique. Vide pour une ligne d’avant, rempli à la lecture suivante (`conversations::list`).
    let has_header: bool = db.prepare("SELECT 1 FROM pragma_table_info('conversations') WHERE name = 'header'")?.exists([])?;
    if !has_header {
        db.execute_batch("ALTER TABLE conversations ADD COLUMN header TEXT;")?;
    }
    crate::meetings::store::migrate(db)?;
    crate::pill::contents::migrate(db)?;
    crate::pill::launch::migrate(db)?;
    crate::desk::alarms::migrate(db)?;
    crate::agents::task_course::migrate(db)?;
    crate::voice::said::migrate(db)?;
    Ok(())
}

pub fn get_setting(db: &Connection, key: &str) -> AppResult<Option<Value>> {
    let text: Option<String> =
        db.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |row| row.get(0)).optional()?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

/// Un réglage lu dans son type. Absent : `None`. Présent mais illisible (version plus ancienne, base abîmée) : une
/// erreur, jamais une valeur vide que l’écriture suivante garderait à sa place.
pub fn get_typed<T: serde::de::DeserializeOwned>(db: &Connection, key: &str) -> AppResult<Option<T>> {
    let text: Option<String> =
        db.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |row| row.get(0)).optional()?;
    Ok(text.map(|text| serde_json::from_str::<Option<T>>(&text)).transpose()?.flatten())
}

pub fn set_setting(db: &Connection, key: &str, value: &Value) -> AppResult<()> {
    if value.is_null() {
        db.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
    } else {
        db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value.to_string()],
        )?;
    }
    Ok(())
}

/// Horodatage ISO 8601 en UTC, à la seconde : `2026-12-17T09:30:00Z`.
pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Entrée du journal d’exécution : appels de fonctions, webhooks reçus, requêtes des clients, appels IA.
pub struct JournalEntry<'a> {
    pub space: &'a str,
    /// `function`, `webhook`, `client`, `ai`, `schedule`, `module`.
    pub kind: &'a str,
    /// Ce qui a été exécuté : `module/fonction`, identifiant du client…
    pub subject: &'a str,
    /// `ok` ou `error`.
    pub status: &'a str,
    pub duration_ms: Option<u64>,
    pub summary: &'a str,
    /// Détail technique en JSON ; ne doit contenir aucun secret.
    pub detail: Option<&'a Value>,
}

pub fn record_journal(db: &Connection, entry: &JournalEntry<'_>) -> AppResult<i64> {
    record_journal_at(db, entry, &now())
}

/// `record_journal`, à l’heure `at` : une ligne retenue pendant un passage d’écoute (`listening_pass.rs`).
pub fn record_journal_at(db: &Connection, entry: &JournalEntry<'_>, at: &str) -> AppResult<i64> {
    db.execute(
        "INSERT INTO journal (space, at, kind, subject, status, duration_ms, summary, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            entry.space,
            at,
            entry.kind,
            entry.subject,
            entry.status,
            entry.duration_ms.map(|value| value as i64),
            entry.summary,
            entry.detail.map(Value::to_string),
        ],
    )?;
    // Le journal reste borné : seules les 5 000 dernières entrées de l’espace sont gardées.
    db.execute(
        "DELETE FROM journal WHERE space = ?1 AND id <= (SELECT id FROM journal WHERE space = ?1 ORDER BY id DESC LIMIT 1 OFFSET 5000)",
        params![entry.space],
    )?;
    Ok(db.last_insert_rowid())
}

/// Filtre d’une lecture du journal : sa source (`kind`), un sujet exact, ou les sujets d’un module (`module/…`).
#[derive(Default)]
pub struct JournalFilter<'a> {
    pub kind: Option<&'a str>,
    pub subject: Option<&'a str>,
    pub module: Option<&'a str>,
}

#[cfg(test)]
pub fn read_journal(db: &Connection, space: &str, kind: Option<&str>, limit: u32) -> AppResult<Vec<Value>> {
    read_journal_filtered(db, space, &JournalFilter { kind, ..JournalFilter::default() }, limit)
}

pub fn read_journal_filtered(db: &Connection, space: &str, filter: &JournalFilter<'_>, limit: u32) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT id, at, kind, subject, status, duration_ms, summary, detail FROM journal
         WHERE space = ?1 AND (?2 IS NULL OR kind = ?2) AND (?3 IS NULL OR subject = ?3)
           AND (?4 IS NULL OR subject = ?4 OR substr(subject, 1, length(?4) + 1) = ?4 || '/')
         ORDER BY id DESC LIMIT ?5",
    )?;
    let rows = statement.query_map(params![space, filter.kind, filter.subject, filter.module, limit], |row| {
        let detail: Option<String> = row.get(7)?;
        Ok(serde_json::json!({
            "id": row.get::<_, i64>(0)?,
            "at": row.get::<_, String>(1)?,
            "kind": row.get::<_, String>(2)?,
            "subject": row.get::<_, String>(3)?,
            "status": row.get::<_, String>(4)?,
            "durationMs": row.get::<_, Option<i64>>(5)?,
            "summary": row.get::<_, String>(6)?,
            "detail": detail.and_then(|text| serde_json::from_str::<Value>(&text).ok()),
        }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Dernières exécutions de chaque élément qui tourne seul (automatisation, planification, webhook, tâche,
/// partage), en une lecture : par source et sujet, les `per` plus récentes, la plus ancienne d’abord.
pub fn recent_runs(db: &Connection, space: &str, kinds: &[&str], per: u32) -> AppResult<Value> {
    let placeholders = kinds.iter().enumerate().map(|(index, _)| format!("?{}", index + 3)).collect::<Vec<_>>().join(", ");
    let mut statement = db.prepare(&format!(
        "SELECT kind, subject, at, status, duration_ms FROM (
           SELECT kind, subject, at, status, duration_ms, id,
                  ROW_NUMBER() OVER (PARTITION BY kind, subject ORDER BY id DESC) AS rank
           FROM journal WHERE space = ?1 AND kind IN ({placeholders})
         ) WHERE rank <= ?2 ORDER BY id ASC"
    ))?;
    let mut values: Vec<&dyn rusqlite::ToSql> = vec![&space, &per];
    for kind in kinds {
        values.push(kind);
    }
    let mut runs = serde_json::Map::new();
    let rows = statement.query_map(values.as_slice(), |row| {
        Ok((
            format!("{}:{}", row.get::<_, String>(0)?, row.get::<_, String>(1)?),
            serde_json::json!({
                "at": row.get::<_, String>(2)?,
                "ok": row.get::<_, String>(3)? == "ok",
                "durationMs": row.get::<_, Option<i64>>(4)?,
            }),
        ))
    })?;
    for row in rows {
        let (key, run) = row?;
        if let Value::Array(list) = runs.entry(key).or_insert_with(|| Value::Array(Vec::new())) {
            list.push(run);
        }
    }
    Ok(Value::Object(runs))
}

pub fn is_granted(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<bool> {
    Ok(db
        .query_row(
            "SELECT 1 FROM grants WHERE space = ?1 AND subject = ?2 AND resource = ?3",
            params![space, subject, resource],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn grant(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<()> {
    db.execute(
        "INSERT OR IGNORE INTO grants (space, subject, resource, granted_at) VALUES (?1, ?2, ?3, ?4)",
        params![space, subject, resource, now()],
    )?;
    Ok(())
}

pub fn revoke(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<()> {
    db.execute(
        "DELETE FROM grants WHERE space = ?1 AND subject = ?2 AND resource = ?3",
        params![space, subject, resource],
    )?;
    Ok(())
}

/// Retire tous les accords d’un module : ceux de ses pages, de ses panneaux et de ses fonctions. Un module installé
/// plus tard sous le même identifiant repart de zéro.
pub fn revoke_module(db: &Connection, space: &str, module: &str) -> AppResult<()> {
    let escaped = like_escape(module);
    // Les accords que le module a reçus (ses pages, ses fonctions)… et ceux que d’autres ont reçus sur ses
    // fonctions : un module recréé sous le même identifiant ne doit hériter d’aucun des deux.
    db.execute(
        "DELETE FROM grants WHERE space = ?1
           AND (subject LIKE ?2 ESCAPE '\\' OR subject = ?3 OR resource LIKE ?4 ESCAPE '\\')",
        params![space, format!("page:{escaped}/%"), format!("function:{module}/*"), format!("function:{escaped}/%")],
    )?;
    Ok(())
}

/// Oublie les accords portant sur une ressource retirée (une fonction supprimée) : celle qui reprendrait son nom
/// redemandera.
pub fn revoke_resource(db: &Connection, space: &str, resource: &str) -> AppResult<()> {
    db.execute("DELETE FROM grants WHERE space = ?1 AND resource = ?2", params![space, resource])?;
    Ok(())
}

/// Retire les accords d’une page (et de son panneau, qui les partage).
pub fn revoke_subject(db: &Connection, space: &str, subject: &str) -> AppResult<()> {
    db.execute("DELETE FROM grants WHERE space = ?1 AND subject = ?2", params![space, subject])?;
    Ok(())
}

fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// Périmètre d’une conversation lancée par une page ou par les fonctions d’un module : l’agent n’agit que sur ce
/// module, et sur les fonctions d’autres modules que l’utilisateur a accordées au demandeur.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AgentScope {
    pub module: String,
    pub functions: Vec<String>,
    /// Entrées imposées par le demandeur, par fonction (« module/fonction ») : le modèle ne peut pas les changer.
    pub inputs: std::collections::BTreeMap<String, serde_json::Value>,
    /// Page agent : seules les fonctions listées, ni les autres lectures du module, ni sa base, ni ses états.
    pub only: bool,
}

pub fn set_agent_scope(db: &Connection, conversation: &str, scope: &AgentScope) -> AppResult<()> {
    db.execute(
        "INSERT INTO agent_scopes (conversation, module, functions) VALUES (?1, ?2, ?3)
         ON CONFLICT (conversation) DO UPDATE SET module = excluded.module, functions = excluded.functions",
        params![conversation, scope.module, scoped_functions(scope).to_string()],
    )?;
    Ok(())
}

pub fn agent_scope(db: &Connection, conversation: &str) -> AppResult<Option<AgentScope>> {
    let row: Option<(String, String)> = db
        .query_row("SELECT module, functions FROM agent_scopes WHERE conversation = ?1", params![conversation], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    row.map(|(module, functions)| {
        let mut scope = AgentScope { module, ..AgentScope::default() };
        // Chaque fonction est son nom, ou `{ name, input }` quand le demandeur impose des entrées. Une liste abîmée
        // n’est pas une liste vide : le périmètre de l’agent changerait sans le dire.
        let listed: Vec<serde_json::Value> = serde_json::from_str(&functions)?;
        for item in listed {
            match item {
                serde_json::Value::String(name) => scope.functions.push(name),
                serde_json::Value::Object(mut object) => {
                    if object.get("only") == Some(&serde_json::Value::Bool(true)) {
                        scope.only = true;
                        continue;
                    }
                    let Some(serde_json::Value::String(name)) = object.remove("name") else { continue };
                    if let Some(input) = object.remove("input").filter(serde_json::Value::is_object) {
                        scope.inputs.insert(name.clone(), input);
                    }
                    scope.functions.push(name);
                }
                _ => {}
            }
        }
        Ok(scope)
    })
    .transpose()
}

/// Colonne `functions` d’un périmètre : les noms, avec leurs entrées imposées.
fn scoped_functions(scope: &AgentScope) -> serde_json::Value {
    serde_json::Value::Array(
        scope
            .functions
            .iter()
            .map(|name| match scope.inputs.get(name) {
                Some(input) => serde_json::json!({ "name": name, "input": input }),
                None => serde_json::Value::String(name.clone()),
            })
            .chain(scope.only.then(|| serde_json::json!({ "only": true })))
            .collect(),
    )
}

pub fn list_grants(db: &Connection, space: &str) -> AppResult<Vec<Value>> {
    let mut statement =
        db.prepare("SELECT subject, resource, granted_at FROM grants WHERE space = ?1 ORDER BY subject, resource")?;
    let rows = statement.query_map(params![space], |row| {
        Ok(serde_json::json!({
            "subject": row.get::<_, String>(0)?,
            "resource": row.get::<_, String>(1)?,
            "grantedAt": row.get::<_, String>(2)?,
        }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_agent_scope_is_an_error_not_an_empty_scope() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        db.execute("INSERT INTO agent_scopes (conversation, module, functions) VALUES ('c', 'crm', '{ abîmé')", []).unwrap();
        assert!(agent_scope(&db, "c").is_err());
        assert!(agent_scope(&db, "autre").unwrap().is_none());
    }

    fn entry<'a>(kind: &'a str, subject: &'a str, ok: bool, ms: u64) -> JournalEntry<'a> {
        JournalEntry { space: "/espace", kind, subject, status: if ok { "ok" } else { "error" }, duration_ms: Some(ms), summary: "", detail: None }
    }

    /// Page Activité : le journal se filtre par source, par sujet ou par module (sans attraper « crm-ajouts ») ; les
    /// dernières durées de chaque élément arrivent en une lecture, la plus ancienne d’abord.
    #[test]
    fn the_journal_is_read_per_subject_and_module() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        for ms in 1..=15 {
            record_journal(&db, &entry("schedule", "crm/releve", ms != 15, ms)).unwrap();
        }
        record_journal(&db, &entry("function", "crm-ajouts/lire", true, 3)).unwrap();
        record_journal(&db, &entry("automation", "matin", true, 40)).unwrap();
        let module = JournalFilter { module: Some("crm"), ..JournalFilter::default() };
        assert_eq!(read_journal_filtered(&db, "/espace", &module, 100).unwrap().len(), 15);
        let subject = JournalFilter { subject: Some("matin"), ..JournalFilter::default() };
        assert_eq!(read_journal_filtered(&db, "/espace", &subject, 100).unwrap()[0]["kind"], "automation");

        let runs = recent_runs(&db, "/espace", &["schedule", "automation"], 12).unwrap();
        let releve = runs["schedule:crm/releve"].as_array().unwrap();
        assert_eq!(releve.len(), 12);
        assert_eq!(releve[0]["durationMs"], 4);
        assert_eq!(releve[11]["ok"], false);
        assert_eq!(runs["automation:matin"][0]["durationMs"], 40);
        assert!(runs.get("function:crm-ajouts/lire").is_none());
    }

    /// Un module retiré emporte les accords qu’il a reçus et ceux donnés sur ses fonctions ; une fonction retirée,
    /// ceux donnés sur elle. Les modules voisins (même préfixe) ne sont pas touchés.
    #[test]
    fn removing_a_module_or_a_function_forgets_the_grants_about_it() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        let space = "/espace";
        for (subject, resource) in [
            ("page:recettes/carnet", "client:jira"),
            ("function:recettes/*", "client:jira"),
            ("page:semaine/menu", "function:recettes/compter"),
            ("page:semaine/menu", "function:recettes-ajouts/compter"),
            ("page:semaine/menu", "function:semaine/total"),
        ] {
            grant(&db, space, subject, resource).unwrap();
        }
        revoke_module(&db, space, "recettes").unwrap();
        assert!(!is_granted(&db, space, "page:recettes/carnet", "client:jira").unwrap());
        assert!(!is_granted(&db, space, "function:recettes/*", "client:jira").unwrap());
        assert!(!is_granted(&db, space, "page:semaine/menu", "function:recettes/compter").unwrap());
        assert!(is_granted(&db, space, "page:semaine/menu", "function:recettes-ajouts/compter").unwrap());

        revoke_resource(&db, space, "function:semaine/total").unwrap();
        assert!(!is_granted(&db, space, "page:semaine/menu", "function:semaine/total").unwrap());
        assert!(is_granted(&db, space, "page:semaine/menu", "function:recettes-ajouts/compter").unwrap());
    }

    /// Une base abîmée fermait Alfred à chaque lancement (« Failed to setup app »). Elle est gardée telle quelle.
    #[test]
    fn a_damaged_database_is_set_aside_and_a_new_one_opens() {
        let kept_ones = |dir: &Path| {
            std::fs::read_dir(dir).unwrap().filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().starts_with("alfred-abime-")).count()
        };
        let garbage = |path: &Path| std::fs::write(path, b"ceci n\xE2\x80\x99est pas une base ".repeat(400)).unwrap();
        // Les pages du schéma et des tables remplies de zéros, l’en-tête intact : ce que laisse une coupure de courant.
        let zeroed = |path: &Path| {
            let (db, _) = open(path).unwrap();
            set_setting(&db, "app.locale", &serde_json::json!("en")).unwrap();
            db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
            drop(db);
            let mut bytes = std::fs::read(path).unwrap();
            bytes[100..].fill(0);
            std::fs::write(path, bytes).unwrap();
        };
        for damage in [&garbage as &dyn Fn(&Path), &zeroed] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("alfred.sqlite");
            damage(&path);
            let before = std::fs::read(&path).unwrap();
            let state = crate::state::AppState::new(dir.path()).unwrap();
            let kept = state.damaged_db.as_ref().expect("l’utilisateur sera prévenu").kept.clone();
            assert_eq!(std::fs::read(kept).unwrap(), before, "le fichier abîmé est gardé tel quel");
            set_setting(&state.app_db.lock().unwrap(), "essai", &serde_json::json!(1)).unwrap();
            drop(state);
            // Au lancement suivant : la base neuve, sans rien mettre de côté.
            let (db, damaged) = open(&path).unwrap();
            assert!(damaged.is_none());
            assert_eq!(get_setting(&db, "essai").unwrap(), Some(serde_json::json!(1)));
            assert_eq!(kept_ones(dir.path()), 1);
        }
    }

    /// Une panne qui ne vient pas du contenu ne met rien de côté.
    #[test]
    fn another_failure_leaves_the_database_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alfred.sqlite");
        drop(open(&path).unwrap());
        // Une table d’une autre forme : la mise à jour échoue, le fichier est sain.
        Connection::open(&path).unwrap().execute_batch("DROP TABLE settings; CREATE TABLE settings (autre TEXT);").unwrap();
        assert!(open(&path).is_err());
        assert!(path.is_file());
        // Un dossier à la place du fichier.
        let other = dir.path().join("dossier.sqlite");
        std::fs::create_dir(&other).unwrap();
        assert!(open(&other).is_err());
        assert!(other.is_dir());
        assert!(!std::fs::read_dir(dir.path()).unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().starts_with("alfred-abime-")));
    }
}
