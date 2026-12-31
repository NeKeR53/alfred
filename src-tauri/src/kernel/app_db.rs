//! Base d’Alfred, hors de l’espace : ce que l’agent ne doit pas pouvoir modifier en éditant un fichier (accords de
//! permission), et ce qui est propre au poste (réglages, journal, index des conversations).

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::Value;

use crate::kernel::error::AppResult;

/// Ouvre la base du poste. Un fichier abîmé (arrêt brutal du poste, copie interrompue) n’empêche plus Alfred de
/// s’ouvrir : il est mis de côté, jamais effacé, et la dernière copie saine (`app_backups`) prend sa place, ou une base
/// neuve. Une autre panne (disque plein, base verrouillée, droits) ne dit rien du fichier : il reste en place et l’erreur
/// remonte.
/// `prepare` la met à jour : les tables des domaines se composent dans `assembly.rs`.
pub fn open(path: &Path, prepare: Prepare, restore: Restore) -> AppResult<(Connection, Option<Damaged>)> {
    let failure = match super::adapters::settings_db::ready(path, prepare) {
        Ok(db) => return Ok((db, None)),
        Err(error) => error,
    };
    if !super::adapters::settings_db::is_damaged(path) {
        return Err(failure);
    }
    let kept = path.with_file_name(format!("alfred-abime-{}.sqlite", chrono::Local::now().format("%Y-%m-%d-%H%M%S")));
    super::adapters::settings_db::set_aside(path, &kept)?;
    let restored = restore(path);
    Ok((super::adapters::settings_db::ready(path, prepare)?, Some(Damaged { kept, restored })))
}

/// Ce que la base reçoit à l’ouverture : ses migrations.
pub type Prepare = fn(&Connection) -> AppResult<()>;

/// Remet la dernière copie saine à la place d’une base mise de côté ; sa date, `None` sans copie (`app_backups`).
pub type Restore = fn(&Path) -> Option<chrono::DateTime<chrono::Utc>>;

/// Une base abîmée, remplacée à l’ouverture.
pub struct Damaged {
    /// Où elle est gardée.
    pub kept: PathBuf,
    /// Date de la copie qui la remplace ; `None` : une base neuve.
    pub restored: Option<chrono::DateTime<chrono::Utc>>,
}

/// Les tables propres à la base ; la liste entière est `assembly::migrate`.
pub fn migrate(db: &Connection) -> AppResult<()> {
    super::adapters::settings_db::create_tables(db)
}

pub fn get_setting(db: &Connection, key: &str) -> AppResult<Option<Value>> {
    let text = super::adapters::settings_db::value(db, key)?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

/// Un réglage lu dans son type. Absent : `None`. Présent mais illisible (version plus ancienne, base abîmée) : mis de
/// côté, et lu comme absent ; la clé ne change qu’à la prochaine écriture, la copie reste.
pub fn get_typed<T: serde::de::DeserializeOwned>(db: &Connection, key: &str) -> AppResult<Option<T>> {
    get_typed_or(db, key, || None)
}

/// [`get_typed`], quand un réglage illisible ne vaut pas un réglage absent : `unreadable` dit ce qu’il donne.
pub fn get_typed_or<T: serde::de::DeserializeOwned>(db: &Connection, key: &str, unreadable: impl FnOnce() -> Option<T>) -> AppResult<Option<T>> {
    let text = super::adapters::settings_db::value(db, key)?;
    let Some(text) = text else { return Ok(None) };
    match serde_json::from_str::<Option<T>>(&text) {
        Ok(value) => Ok(value),
        Err(error) => {
            keep_unreadable(db, key, &text, &error)?;
            Ok(unreadable())
        }
    }
}

/// Copie la valeur brute sous `<clé>.illisible` (puis `.illisible.2`…) : aucune copie n’en remplace une autre. Le
/// journal technique le dit une fois par valeur.
fn keep_unreadable(db: &Connection, key: &str, text: &str, error: &serde_json::Error) -> AppResult<()> {
    let mut copy = format!("{key}.illisible");
    for rank in 2.. {
        if super::adapters::settings_db::insert_if_absent(db, &copy, text)? {
            log::warn!("Réglage « {key} » illisible, mis de côté sous « {copy} » : {error}");
            break;
        }
        if super::adapters::settings_db::value(db, &copy)?.as_deref() == Some(text) {
            break;
        }
        copy = format!("{key}.illisible.{rank}");
    }
    Ok(())
}

pub fn set_setting(db: &Connection, key: &str, value: &Value) -> AppResult<()> {
    if value.is_null() {
        super::adapters::settings_db::delete(db, key)
    } else {
        super::adapters::settings_db::put(db, key, &value.to_string())
    }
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

/// Entrées du journal gardées par espace.
const KEPT_ENTRIES: u32 = 5000;

pub fn record_journal(db: &Connection, entry: &JournalEntry<'_>) -> AppResult<i64> {
    record_journal_at(db, entry, &now())
}

/// `record_journal`, à l’heure `at` : une ligne retenue pendant un passage d’écoute (`listening_pass.rs`).
pub fn record_journal_at(db: &Connection, entry: &JournalEntry<'_>, at: &str) -> AppResult<i64> {
    super::adapters::journal_db::record(db, entry, at, KEPT_ENTRIES)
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
    super::adapters::journal_db::read(db, space, filter, limit)
}

/// Dernières exécutions de chaque élément qui tourne seul (automatisation, planification, webhook, tâche,
/// partage), en une lecture : par source et sujet, les `per` plus récentes, la plus ancienne d’abord.
pub fn recent_runs(db: &Connection, space: &str, kinds: &[&str], per: u32) -> AppResult<Value> {
    super::adapters::journal_db::recent_runs(db, space, kinds, per)
}

pub fn is_granted(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<bool> {
    super::adapters::grants_db::exists(db, space, subject, resource)
}

pub fn grant(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<()> {
    super::adapters::grants_db::insert(db, space, subject, resource, &now())
}

pub fn revoke(db: &Connection, space: &str, subject: &str, resource: &str) -> AppResult<()> {
    super::adapters::grants_db::delete(db, space, subject, resource)
}

/// Retire tous les accords d’un module : ceux de ses pages, de ses panneaux et de ses fonctions. Un module installé
/// plus tard sous le même identifiant repart de zéro.
pub fn revoke_module(db: &Connection, space: &str, module: &str) -> AppResult<()> {
    super::adapters::grants_db::delete_of_module(db, space, module)
}

/// Oublie les accords portant sur une ressource retirée (une fonction supprimée) : celle qui reprendrait son nom
/// redemandera.
pub fn revoke_resource(db: &Connection, space: &str, resource: &str) -> AppResult<()> {
    super::adapters::grants_db::delete_on_resource(db, space, resource)
}

/// Retire les accords d’une page (et de son panneau, qui les partage).
pub fn revoke_subject(db: &Connection, space: &str, subject: &str) -> AppResult<()> {
    super::adapters::grants_db::delete_of_subject(db, space, subject)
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
    super::adapters::scopes_db::put(db, conversation, &scope.module, &scoped_functions(scope).to_string())
}

/// Retire le périmètre posé sur une conversation.
pub fn drop_agent_scope(db: &Connection, conversation: &str) -> AppResult<()> {
    super::adapters::scopes_db::delete(db, conversation)
}

/// Retire les périmètres d’un passage restés sur des conversations qui existaient avant lui.
pub fn drop_leftover_agent_scopes(db: &Connection) -> AppResult<()> {
    super::adapters::scopes_db::delete_of_modules_outside(db, "automatisation:%", "auto-%")
}

/// Le module `source` est devenu `target` : ses périmètres suivent.
pub fn move_agent_scopes(db: &Connection, source: &str, target: &str) -> AppResult<()> {
    super::adapters::scopes_db::rename_module(db, source, target)
}

pub fn agent_scope(db: &Connection, conversation: &str) -> AppResult<Option<AgentScope>> {
    let row = super::adapters::scopes_db::of(db, conversation)?;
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
    super::adapters::grants_db::list(db, space)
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
}
