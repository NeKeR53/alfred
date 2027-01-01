//! Sauvegardes des données des modules. La base de l’espace (`.alfred/data.sqlite`) et les fichiers des modules
//! (`.alfred/files/`) ne sont pas dans l’historique git : Alfred en garde des copies datées dans
//! `.alfred/backups/`, chaque jour et avant chaque migration, et sait remettre tout l’espace ou un seul module dans
//! l’état d’une copie. Les données d’un module s’exportent aussi en JSON, pour passer d’un espace ou d’un poste à
//! l’autre.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use super::adapters::backups_files as disk;
use super::adapters::backups_store as store;
use serde_json::{json, Map, Value};

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::space::{valid_id, Space};
use crate::space::space_db::{self, owned_tables};
use super::backup_copies::{backup_dir, tables_in};
use crate::kernel::state::AppState;
use crate::kernel::space::FILES_DIR;

pub use super::backup_copies::{create, daily_in_background, ensure_daily, BackupInfo, Reason};
use super::backup_copies::{delete, list, read_settings, write_settings};

pub const EXPORT_FORMAT: &str = "alfred-module-data";

/// Remet toute la base et tous les fichiers dans l’état d’une copie, après en avoir fait une de l’état actuel.
pub fn restore_all(space: &Space, id: &str) -> AppResult<BackupInfo> {
    let dir = backup_dir(space, id)?;
    let safety = create(space, Reason::Restauration, Some(crate::kernel::i18n::fr("tout l’espace de travail")))?;
    let source = store::open_copy(&dir.join("data.sqlite"))?;
    let mut target = space_db::open(space)?;
    {
        // L’API de sauvegarde de SQLite remplace la base page à page, sous verrou : les autres connexions de
        // l’espace voient l’ancienne base ou la nouvelle, jamais un mélange.
        store::replace_with(&mut target, &source)?;
    }
    let files = space.files_root();
    if disk::taken(&files) {
        disk::remove_folder(&files)?;
    }
    if disk::is_folder(&dir.join(FILES_DIR)) {
        disk::copy_folder(&dir.join(FILES_DIR), &files)?;
    }
    Ok(safety)
}

/// Remet un seul module dans l’état d’une copie : ses tables (structure et lignes), ses migrations appliquées et
/// ses fichiers. Les autres modules ne bougent pas.
pub fn restore_module(space: &Space, id: &str, module: &str) -> AppResult<BackupInfo> {
    if !valid_id(module) {
        return Err(AppError::new("Module inconnu."));
    }
    let dir = backup_dir(space, id)?;
    let safety = create(space, Reason::Restauration, Some(&module_label(space, module)))?;
    let db = space_db::open(space)?;
    store::attach_copy(&db, &dir.join("data.sqlite"))?;
    let result: AppResult<()> = (|| {
        store::begin_unchecked(&db)?;
        for table in owned_tables(&db, space, module)? {
            store::drop_table(&db, &table)?;
        }
        let tables = tables_in(&db, space, module, "copie")?;
        let objects = store::copy_objects(&db, &tables)?;
        for (_, sql) in objects.iter().filter(|(kind, _)| kind == "table") {
            store::run(&db, sql)?;
        }
        for table in &tables {
            store::copy_rows(&db, table)?;
        }
        for (_, sql) in objects.iter().filter(|(kind, _)| kind != "table") {
            store::run(&db, sql)?;
        }
        store::restore_migrations(&db, module)?;
        store::commit(&db)?;
        Ok(())
    })();
    if result.is_err() {
        store::rollback(&db);
    }
    store::check_keys_again(&db);
    store::detach_copy(&db);
    result?;
    let files = space.files_root().join(module);
    if disk::taken(&files) {
        disk::remove_folder(&files)?;
    }
    let saved = dir.join(FILES_DIR).join(module);
    if disk::is_folder(&saved) {
        disk::copy_folder(&saved, &files)?;
    }
    // Les index de recherche du module ont perdu leurs déclencheurs avec les tables : ils se reconstruisent.
    space_db::sync_managed(space, module, &mut Vec::new());
    Ok(safety)
}

/// Les données d’un module en JSON : ses migrations appliquées, chaque table (colonnes et lignes) et ses fichiers.
pub fn export_module(space: &Space, module: &str) -> AppResult<Value> {
    if !valid_id(module) || !disk::is_folder(&space.module_dir(module)) {
        return Err(AppError::new("Module inconnu."));
    }
    let manifest = space.module(module)?;
    let db = space_db::open(space)?;
    let mut tables = Map::new();
    for table in owned_tables(&db, space, module)? {
        let (columns, rows) = store::content(&db, &table)?;
        tables.insert(table, json!({ "columns": columns, "rows": rows }));
    }
    let mut found = disk::files_of(&space.files_root().join(module));
    found.sort();
    let mut files = Vec::new();
    for (name, path) in found {
        files.push(json!({ "name": name, "data": base64::engine::general_purpose::STANDARD.encode(disk::module_file(&path)?) }));
    }
    let migrations: Vec<Value> = store::applied_migrations(&db, module)?
        .into_iter()
        .map(|(name, checksum)| json!({ "name": name, "checksum": checksum }))
        .collect();
    Ok(json!({
        "format": EXPORT_FORMAT,
        "formatVersion": 1,
        "module": module,
        "moduleVersion": manifest.version,
        "exportedAt": crate::kernel::app_db::now(),
        "migrations": migrations,
        "tables": tables,
        "files": files,
    }))
}

/// Remplace les données d’un module par celles d’un export. Les migrations appliquées doivent être les mêmes des
/// deux côtés : sinon les tables n’ont pas la même structure, et l’import est refusé sans rien toucher.
pub fn import_module(space: &Space, module: &str, data: &Value) -> AppResult<BackupInfo> {
    if data.get("format").and_then(Value::as_str) != Some(EXPORT_FORMAT) {
        return Err(AppError::new("Ce fichier n’est pas un export de données de module d’Alfred."));
    }
    let source = data.get("module").and_then(Value::as_str).unwrap_or_default();
    if source != module {
        return Err(AppError::new(format!(
            "Ce fichier contient les données du module « {source} », pas de « {module} »."
        )));
    }
    if !valid_id(module) || !disk::is_folder(&space.module_dir(module)) {
        return Err(AppError::new("Module inconnu."));
    }
    // Les migrations du module qui attendent passent d’abord, pour comparer avec la structure réelle.
    space_db::apply_migrations(space)?;
    let db = space_db::open(space)?;
    let local: Vec<String> = store::applied_migrations(&db, module)?.into_iter().map(|(name, _)| name).collect();
    let incoming: Vec<String> = data
        .get("migrations")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|item| item.get("name").and_then(Value::as_str).map(str::to_string)).collect())
        .unwrap_or_default();
    if local != incoming {
        return Err(AppError::new(format!(
            "La structure des données ne correspond pas : ce fichier vient d’un module dont les migrations sont {}, celui-ci a {}. Mettez les deux modules à la même version avant d’importer.",
            describe(&incoming),
            describe(&local)
        )));
    }
    let tables = data.get("tables").and_then(Value::as_object).cloned().unwrap_or_default();
    let owned = owned_tables(&db, space, module)?;
    if let Some(unknown) = tables.keys().find(|table| !owned.contains(table)) {
        return Err(AppError::new(format!("La table « {unknown} » n’existe pas dans le module « {module} ».")));
    }
    let safety = create(space, Reason::Import, Some(&module_label(space, module)))?;
    let result: AppResult<()> = (|| {
        store::begin_unchecked(&db)?;
        for table in &owned {
            store::empty_table(&db, table)?;
        }
        for (table, content) in &tables {
            let columns: Vec<String> = content
                .get("columns")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            if columns.is_empty() {
                continue;
            }
            store::insert_rows(&db, table, &columns, content.get("rows").and_then(Value::as_array).into_iter().flatten()).map_err(|cause| match cause {
                store::RowsRefused::Binary => AppError::new("Valeur binaire illisible dans le fichier."),
                store::RowsRefused::Table(error) => AppError::new(format!("Table « {table} » : {error}")),
            })?;
        }
        let violations = store::keys_broken(&db)?;
        if violations {
            return Err(AppError::new("Les lignes importées ne respectent pas les clés étrangères du module."));
        }
        store::commit(&db)?;
        Ok(())
    })();
    if result.is_err() {
        store::rollback(&db);
    }
    store::check_keys_again(&db);
    result?;
    let file_dir = space.files_root().join(module);
    if let Some(files) = data.get("files").and_then(Value::as_array) {
        if disk::taken(&file_dir) {
            disk::remove_folder(&file_dir)?;
        }
        for file in files {
            let name = file.get("name").and_then(Value::as_str).unwrap_or_default();
            let parts: Vec<&str> = name.split('/').collect();
            if parts.iter().any(|part| part.is_empty() || part.starts_with('.') || part.contains('\\')) || parts.len() > 2 {
                continue;
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(file.get("data").and_then(Value::as_str).unwrap_or_default())
                .map_err(|_| AppError::new(format!("Fichier « {name} » illisible dans l’export.")))?;
            disk::restore_file(&file_dir.join(name), &bytes)?;
        }
    }
    Ok(safety)
}

/// Nom du module tel que l’utilisateur le voit.
fn module_label(space: &Space, module: &str) -> String {
    space.module(module).map(|manifest| manifest.name).unwrap_or_else(|_| module.to_string())
}

fn describe(migrations: &[String]) -> String {
    if migrations.is_empty() {
        "aucune".into()
    } else {
        migrations.join(", ")
    }
}

/// Copie quotidienne vérifiée à l’ouverture de l’espace puis toutes les heures.
pub fn start(state: Arc<AppState>) {
    crate::kernel::blocking::spawn(async move {
        let mut wake = tokio::time::interval(Duration::from_secs(3_600));
        wake.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            wake.tick().await;
            if let Some(space) = state.try_space() {
                let result = tokio::task::spawn_blocking(move || ensure_daily(&space)).await;
                match result {
                    Ok(Ok(Some(_))) => state.emit("backups:changed", Value::Null),
                    Ok(Err(error)) => log::error!("sauvegarde quotidienne impossible : {}", error.message),
                    _ => {}
                }
            }
        }
    });
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let changed = |value: AppResult<Value>| {
        if value.is_ok() {
            state.emit("backups:changed", Value::Null);
        }
        value
    };
    Some(match command {
        "backups.list" => (|| Ok(serde_json::to_value(list(&state.space()?))?))(),
        "backups.settings" => (|| Ok(serde_json::to_value(read_settings(&state.space()?)?)?))(),
        "backups.setSettings" => (|| {
            let space = state.space()?;
            let mut settings = read_settings(&space)?;
            if let Some(keep) = opt_arg::<usize>(args, "keep")? {
                settings.keep = keep;
            }
            if args.get("copyDir").is_some() {
                settings.copy_dir = opt_arg::<String>(args, "copyDir")?.filter(|dir| !dir.trim().is_empty());
            }
            write_settings(&space, &settings)?;
            Ok(serde_json::to_value(settings)?)
        })(),
        "backups.create" => changed((|| Ok(serde_json::to_value(create(&state.space()?, Reason::Manuelle, None)?)?))()),
        "backups.delete" => changed((|| {
            let id: String = arg(args, "id")?;
            delete(&state.space()?, &id)?;
            Ok(Value::Null)
        })()),
        "backups.restore" => {
            let result = (|| {
                let space = state.space()?;
                let id: String = arg(args, "id")?;
                let module: Option<String> = opt_arg(args, "module")?;
                let safety = match module {
                    Some(module) => restore_module(&space, &id, &module)?,
                    None => restore_all(&space, &id)?,
                };
                Ok(serde_json::to_value(safety)?)
            })();
            if result.is_ok() {
                state.emit("space:changed", Value::Null);
            }
            changed(result)
        }
        "backups.exportModule" => crate::kernel::blocking::run(|| {
            let module: String = arg(args, "module")?;
            let path: String = arg(args, "path")?;
            let data = export_module(&state.space()?, &module)?;
            disk::write_export(Path::new(&path), &serde_json::to_vec_pretty(&data)?)?;
            Ok(json!({ "path": path }))
        }),
        "backups.importModule" => {
            let result = crate::kernel::blocking::run(|| {
                let module: String = arg(args, "module")?;
                let path: String = arg(args, "path")?;
                let text = disk::export_text(Path::new(&path))
                    .map_err(|error| AppError::new(format!("Le fichier n’a pas pu être lu : {error}")))?;
                let data: Value = serde_json::from_str(&text)
                    .map_err(|_| AppError::new("Ce fichier n’est pas un export de données de module d’Alfred."))?;
                Ok(serde_json::to_value(import_module(&state.space()?, &module, &data)?)?)
            });
            if result.is_ok() {
                state.emit("space:changed", Value::Null);
            }
            changed(result)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::backup_copies::{expired, local, Settings, SETTINGS_FILE};
    use crate::space::{ModuleManifest, Space};

    #[test]
    fn damaged_settings_are_an_error_not_the_defaults() {
        let (_dir, space) = space_with(&[]);
        assert_eq!(read_settings(&space).unwrap().keep, Settings::default().keep);
        std::fs::create_dir_all(local(&space)).unwrap();
        std::fs::write(local(&space).join(SETTINGS_FILE), "{ abîmé").unwrap();
        assert!(read_settings(&space).is_err());
        // Rien n’est élagué ni réécrit avec les réglages par défaut.
        assert!(create(&space, Reason::Quotidienne, None).is_err());
        assert_eq!(std::fs::read_to_string(local(&space).join(SETTINGS_FILE)).unwrap(), "{ abîmé");
    }

    fn space_with(modules: &[(&str, &str)]) -> (tempfile::TempDir, Space) {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        for (module, sql) in modules {
            let manifest = ModuleManifest { id: (*module).into(), name: (*module).into(), ..Default::default() };
            space.write_module(&manifest).unwrap();
            let migrations = space.module_dir(module).join("migrations");
            std::fs::create_dir_all(&migrations).unwrap();
            std::fs::write(migrations.join("0001.sql"), sql).unwrap();
        }
        assert!(space_db::apply_migrations(&space).unwrap().is_empty());
        (dir, space)
    }

    fn rows(space: &Space, module: &str, sql: &str) -> Value {
        space_db::run(space, module, sql, &[], false).unwrap()
    }

    fn write(space: &Space, module: &str, sql: &str) {
        space_db::run(space, module, sql, &[], true).unwrap();
    }

    #[test]
    fn a_backup_restores_the_whole_space_or_a_single_module() {
        let (_dir, space) = space_with(&[
            ("notes", "CREATE TABLE notes_n (id INTEGER PRIMARY KEY, texte TEXT); CREATE INDEX notes_n_texte ON notes_n (texte);"),
            ("suivi", "CREATE TABLE suivi_t (id INTEGER PRIMARY KEY, titre TEXT);"),
        ]);
        write(&space, "notes", "INSERT INTO notes_n (texte) VALUES ('avant')");
        write(&space, "suivi", "INSERT INTO suivi_t (titre) VALUES ('avant')");
        let piece = crate::functions::module_files::save(&space, "notes", "a.txt", None, b"piece").unwrap();

        let backup = create(&space, Reason::Manuelle, None).unwrap();
        let notes = backup.modules.iter().find(|module| module.id == "notes").unwrap();
        assert_eq!((notes.tables, notes.rows, notes.files), (1, 1, 1));
        assert_eq!(list(&space)[0].id, backup.id);

        write(&space, "notes", "UPDATE notes_n SET texte = 'apres'");
        write(&space, "suivi", "UPDATE suivi_t SET titre = 'apres'");
        crate::functions::module_files::remove(&space, "notes", &piece.id).unwrap();

        // Un seul module : l’autre garde ses changements.
        restore_module(&space, &backup.id, "notes").unwrap();
        assert_eq!(rows(&space, "notes", "SELECT texte FROM notes_n"), json!([{ "texte": "avant" }]));
        assert_eq!(rows(&space, "suivi", "SELECT titre FROM suivi_t"), json!([{ "titre": "apres" }]));
        assert_eq!(crate::functions::module_files::read(&space, "notes", &piece.id).unwrap().1, b"piece");
        let schema = space_db::schema(&space, Some("notes")).unwrap();
        assert!(schema[0]["sql"].as_str().unwrap().contains("notes_n"));
        let db = space_db::open(&space).unwrap();
        assert!(db.prepare("SELECT 1 FROM sqlite_master WHERE name = 'notes_n_texte'").unwrap().exists([]).unwrap(), "index restauré");
        assert!(space_db::apply_migrations(&space).unwrap().is_empty(), "migrations du module restaurées");

        // Tout l’espace, après une copie de sécurité.
        let before = list(&space).len();
        restore_all(&space, &backup.id).unwrap();
        assert_eq!(rows(&space, "suivi", "SELECT titre FROM suivi_t"), json!([{ "titre": "avant" }]));
        assert_eq!(list(&space).len(), before + 1);
        assert_eq!(list(&space)[0].reason, Reason::Restauration);

        assert!(restore_all(&space, "../../etc").is_err());
    }

    #[test]
    fn a_migration_is_preceded_by_a_backup_once_the_module_has_tables() {
        let (_dir, space) = space_with(&[("notes", "CREATE TABLE notes_n (id INTEGER PRIMARY KEY);")]);
        assert!(list(&space).is_empty(), "première migration : rien à sauvegarder");
        write(&space, "notes", "INSERT INTO notes_n (id) VALUES (1)");
        std::fs::write(space.module_dir("notes").join("migrations/0002.sql"), "ALTER TABLE notes_n ADD COLUMN x TEXT;").unwrap();
        assert_eq!(rows(&space, "notes", "SELECT id FROM notes_n"), json!([{ "id": 1 }]));
        let backups = list(&space);
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].reason, Reason::Migration);
        assert_eq!(backups[0].note.as_deref(), Some("notes : 0002.sql"));

        // La copie quotidienne n’est faite qu’une fois par jour.
        assert!(ensure_daily(&space).unwrap().is_some());
        assert!(ensure_daily(&space).unwrap().is_none());
    }

    #[test]
    fn only_the_latest_automatic_backups_are_kept() {
        let (_dir, space) = space_with(&[("notes", "CREATE TABLE notes_n (id INTEGER PRIMARY KEY);")]);
        write_settings(&space, &Settings { keep: 2, copy_dir: None }).unwrap();
        for _ in 0..4 {
            create(&space, Reason::Quotidienne, None).unwrap();
        }
        create(&space, Reason::Manuelle, None).unwrap();
        let backups = list(&space);
        assert_eq!(backups.iter().filter(|backup| backup.reason == Reason::Quotidienne).count(), 2);
        assert_eq!(backups.iter().filter(|backup| backup.reason == Reason::Manuelle).count(), 1);
        delete(&space, &backups[0].id).unwrap();
        assert_eq!(list(&space).len(), 2);
    }

    #[test]
    fn backups_are_copied_to_the_folder_the_user_chose() {
        let (_dir, space) = space_with(&[("notes", "CREATE TABLE notes_n (id INTEGER PRIMARY KEY);")]);
        let target = tempfile::tempdir().unwrap();
        write_settings(&space, &Settings { keep: 3, copy_dir: Some(target.path().to_string_lossy().into()) }).unwrap();
        let backup = create(&space, Reason::Manuelle, None).unwrap();
        assert!(backup.copy_error.is_none());
        assert!(target.path().join("Alfred - Test").join(&backup.id).join("data.sqlite").is_file());
        assert!(write_settings(&space, &Settings { keep: 3, copy_dir: Some("/nulle/part".into()) }).is_err());
    }

    #[test]
    fn module_data_moves_between_spaces_as_json() {
        let sql = "CREATE TABLE notes_n (id INTEGER PRIMARY KEY, texte TEXT, image BLOB);
                   CREATE TABLE notes_tag (n INTEGER REFERENCES notes_n (id), tag TEXT);";
        let (_a, source) = space_with(&[("notes", sql)]);
        write(&source, "notes", "INSERT INTO notes_n (id, texte, image) VALUES (1, 'élan', x'00ff')");
        write(&source, "notes", "INSERT INTO notes_tag (n, tag) VALUES (1, 'a')");
        std::fs::create_dir_all(source.files_root().join("notes")).unwrap();
        std::fs::write(source.files_root().join("notes/f1"), b"\x01\x02").unwrap();
        let export = export_module(&source, "notes").unwrap();
        assert_eq!(export["tables"]["notes_n"]["rows"][0][2], json!({ "$blob": "AP8=" }));

        let (_b, target) = space_with(&[("notes", sql)]);
        write(&target, "notes", "INSERT INTO notes_n (id, texte) VALUES (9, 'remplacée')");
        import_module(&target, "notes", &export).unwrap();
        assert_eq!(
            rows(&target, "notes", "SELECT id, texte, hex(image) AS image FROM notes_n"),
            json!([{ "id": 1, "texte": "élan", "image": "00FF" }])
        );
        assert_eq!(std::fs::read(target.files_root().join("notes/f1")).unwrap(), b"\x01\x02");
        assert_eq!(list(&target)[0].reason, Reason::Import);

        // Pas le même module, ou pas les mêmes migrations : refusé sans rien toucher.
        assert!(import_module(&target, "suivi", &export).unwrap_err().message.contains("notes"));
        std::fs::write(target.module_dir("notes").join("migrations/0002.sql"), "ALTER TABLE notes_n ADD COLUMN y TEXT;").unwrap();
        let refused = import_module(&target, "notes", &export).unwrap_err();
        assert!(refused.message.contains("structure"), "{}", refused.message);
        assert_eq!(rows(&target, "notes", "SELECT count(*) AS n FROM notes_n"), json!([{ "n": 1 }]));
    }

    #[test]
    fn manual_copies_never_expire_and_daily_ones_keep_the_newest() {
        let copy = |id: &str, reason| BackupInfo { id: id.into(), created_at: String::new(), reason, note: None, size: 0, modules: Vec::new(), copy_error: None };
        let backups = [copy("5", Reason::Quotidienne), copy("4", Reason::Manuelle), copy("3", Reason::Quotidienne), copy("2", Reason::Manuelle), copy("1", Reason::Quotidienne)];
        assert_eq!(expired(&backups, &Settings { keep: 1, copy_dir: None }), ["3", "1"]);
    }
}
