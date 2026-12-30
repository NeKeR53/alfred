//! Assemblage : le seul endroit qui connaît à la fois la base et les domaines. Il compose les migrations, ouvre
//! l’état, relie les contrats des domaines (`ports.rs`) et fait ce qui va avec un changement d’espace. La base (`app_db`, `state`) ne cite aucun domaine (`layering.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::Connection;

use crate::kernel::app_db::{self, Damaged};
use crate::kernel::error::AppResult;
use crate::space::Space;
use crate::kernel::state::AppState;

/// Toutes les tables de la base du poste, dans cet ordre.
pub fn migrate(db: &Connection) -> AppResult<()> {
    app_db::migrate(db)?;
    crate::meetings::store::migrate(db)?;
    crate::pill::contents::migrate(db)?;
    crate::pill::launch::migrate(db)?;
    crate::desk::alarms::migrate(db)?;
    crate::agents::task_course::migrate(db)?;
    crate::voice::said::migrate(db)?;
    Ok(())
}

/// Ce que la base reçoit à chaque ouverture.
fn prepare(db: &Connection) -> AppResult<()> {
    migrate(db)?;
    crate::agents::task_course::interrupt(db)
}

/// Ouvre la base du poste, à jour (`app_db::open`).
pub fn open_database(path: &Path) -> AppResult<(Connection, Option<Damaged>)> {
    app_db::open(path, prepare, crate::platform::app_backups::restore)
}

/// Relie chaque domaine à son contrat.
pub(crate) fn connect(ports: &crate::kernel::ports::Ports) {
    crate::accounts::provide::register(ports);
    crate::agents::provide::register(ports);
    crate::ai::provide::register(ports);
    crate::automations::provide::register(ports);
    crate::desk::provide::register(ports);
    crate::documents::provide::register(ports);
    crate::entry::provide::register(ports);
    crate::functions::provide::register(ports);
    crate::marketplace::provide::register(ports);
    crate::meetings::provide::register(ports);
    crate::memory::provide::register(ports);
    crate::pill::provide::register(ports);
    crate::skills::provide::register(ports);
    crate::space::provide::register(ports);
    crate::studio::provide::register(ports);
    crate::voice::provide::register(ports);
}

impl AppState {
    pub fn new(data_dir: &Path) -> AppResult<Arc<Self>> {
        std::fs::create_dir_all(data_dir)?;
        // Les processus d’agent orphelins d’une instance précédente (fermée sans s’arrêter proprement) s’arrêtent.
        crate::platform::process_tree::start(data_dir);
        let (app_db, damaged_db) = open_database(&data_dir.join("alfred.sqlite"))?;
        // Langue des messages du cœur : celle que l’utilisateur a choisie pour l’interface.
        crate::kernel::i18n::apply_setting(app_db::get_setting(&app_db, crate::kernel::i18n::SETTING)?.as_ref());
        // Garder Alfred en arrière-plan à la fermeture (AP-1) : lu une fois, gardé en mémoire pour la croix.
        crate::entry::background::apply_setting(app_db::get_setting(&app_db, crate::entry::background::KEEP_SETTING)?.as_ref());
        // Où vit Alfred sous Windows (AP-126) : près de l’heure, ou dans la barre.
        crate::entry::background::apply_home(app_db::get_setting(&app_db, crate::pill::home_life::SETTING)?.as_ref());
        let state = Self::opened(PathBuf::from(data_dir), app_db, damaged_db);
        connect(&state.ports);
        Ok(state)
    }

    pub fn set_space(&self, space: Option<Space>) {
        // Un autre espace (ou aucun) : les noyaux Python des modules de l’ancien s’arrêtent.
        let previous = self.try_space().map(|current| current.root);
        if let Some(previous) = &previous {
            if space.as_ref().is_none_or(|space| &space.root != previous) {
                crate::functions::python::kernel::kernels()
                    .stop_under(previous, "L’espace de travail a été fermé : le noyau Python s’est arrêté.");
                crate::functions::states::close_space(&previous.to_string_lossy());
            }
        }
        // Les états gardés sur le disque reviennent dans le magasin : les pages s’affichent tout de suite.
        if let Some(space) = space.as_ref().filter(|space| previous.as_ref() != Some(&space.root)) {
            crate::functions::states::open_space(space);
        }
        self.replace_space(space);
        crate::space::forget_manifests();
        self.listening.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::app_db::{get_setting, set_setting};

    /// Les tables, leur ordre de création et leur texte, relevés sur la liste d’avant l’assemblage
    /// (`schema_reference.sql`). Une migration ajoutée met ce fichier à jour.
    #[test]
    fn the_migrations_give_the_same_schema_in_the_same_order() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        let mut statement = db.prepare("SELECT type, name, sql FROM sqlite_master ORDER BY rowid").unwrap();
        let schema: String = statement
            .query_map([], |row| {
                let (kind, name, sql): (String, String, Option<String>) = (row.get(0)?, row.get(1)?, row.get(2)?);
                Ok(format!("-- {kind} {name}\n{};\n", sql.unwrap_or_default()))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(schema, include_str!("schema_reference.sql").replace("\r\n", "\n"));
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
            let (db, _) = open_database(path).unwrap();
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
            let state = AppState::new(dir.path()).unwrap();
            let kept = state.damaged_db.as_ref().expect("l’utilisateur sera prévenu").kept.clone();
            assert_eq!(std::fs::read(kept).unwrap(), before, "le fichier abîmé est gardé tel quel");
            set_setting(&state.app_db.lock().unwrap(), "essai", &serde_json::json!(1)).unwrap();
            drop(state);
            // Au lancement suivant : la base neuve, sans rien mettre de côté.
            let (db, damaged) = open_database(&path).unwrap();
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
        drop(open_database(&path).unwrap());
        // Une table d’une autre forme : la mise à jour échoue, le fichier est sain.
        Connection::open(&path).unwrap().execute_batch("DROP TABLE settings; CREATE TABLE settings (autre TEXT);").unwrap();
        assert!(open_database(&path).is_err());
        assert!(path.is_file());
        // Un dossier à la place du fichier.
        let other = dir.path().join("dossier.sqlite");
        std::fs::create_dir(&other).unwrap();
        assert!(open_database(&other).is_err());
        assert!(other.is_dir());
        assert!(!std::fs::read_dir(dir.path()).unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().starts_with("alfred-abime-")));
    }
}
