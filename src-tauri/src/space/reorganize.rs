//! Fusion et scission de modules locaux, depuis l’écran des modules. Rien n’est commité :
//! le dépôt git de l’espace appartient à l’utilisateur.
//!
//! Les tables gardent leurs données : une table change de préfixe en même temps que de module. Pour une fusion, les
//! migrations du module absorbé sont recopiées dans le module d’accueil avec les nouveaux noms et marquées comme
//! appliquées, tandis que les tables existantes sont renommées dans la même transaction ; rejouées sur une base neuve,
//! elles produisent la même structure. Pour une scission, les tables qui suivent les pages déplacées sont décrites
//! par une migration générée dans le nouveau module (leur structure actuelle, sous le nouveau nom), et le module
//! d’origine reçoit une migration qui les retire ; les deux sont marquées comme appliquées. Tout ce qui ne peut pas
//! être déplacé sans risque (webhooks dont l’adresse changerait, identifiants en double, table partagée…) fait
//! refuser l’opération avec la raison.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde_json::{json, Value};

use super::adapters::reorganize_files as files;
use super::adapters::reorganize_store as store;
use super::reorganize_refs::{refuse, writable, replace_words, replace_literals, is_source, read_source, rewrite_file, migrations_of, next_migration, without_number, rewrite_manifest, references, rewrite_layout, carry_grants, qualified_rename, table_renames, table_conflicts};
use super::reorganize_split::{plan_split, split};
use crate::space::api::plugs::{PageFollowers, ScheduleFollowers};
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;
use crate::space::{Space, MODULE_FILE};
use crate::space::space_db;

pub async fn handle(
    state: &Arc<AppState>,
    command: &str,
    args: &Value,
) -> Option<AppResult<Value>> {
    let result = match command {
        "modules.merge" => (|| {
            let source: String = arg(args, "source")?;
            let target: String = arg(args, "target")?;
            let space = state.space()?;
            let report = merge(state, &space, &source, &target)?;
            state.emit("space:changed", Value::Null);
            Ok(json!({ "module": target, "report": report }))
        })(),
        "modules.splitPlan" => (|| {
            let module: String = arg(args, "module")?;
            let pages: Vec<String> = arg(args, "pages")?;
            Ok(serde_json::to_value(plan_split(
                &state.space()?,
                &module,
                &pages,
            )?)?)
        })(),
        "modules.split" => (|| {
            let module: String = arg(args, "module")?;
            let pages: Vec<String> = arg(args, "pages")?;
            let name: String = arg(args, "name")?;
            let space = state.space()?;
            let created = split(state, &space, &module, &pages, &name)?;
            state.emit("space:changed", Value::Null);
            Ok(json!({ "module": created }))
        })(),
        _ => return None,
    };
    Some(result)
}

// ---------------------------------------------------------------------------------------------------------------
// Fusion
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeReport {
    pub pages: usize,
    pub functions: usize,
    /// Tables renommées : ancien nom → nouveau.
    pub tables: Vec<(String, String)>,
}

/// Fusionne le module `source` dans `target` : pages, fonctions, sections, clients, planifications, code partagé et
/// migrations rejoignent `target` ; `source` disparaît.
pub fn merge(
    state: &AppState,
    space: &Space,
    source: &str,
    target: &str,
) -> AppResult<MergeReport> {
    if source == target {
        return Err(AppError::new("Choisir deux modules différents."));
    }
    let absorbed = writable(space, source)?;
    let host = writable(space, target)?;
    let action = format!(
        "Fusion de « {} » dans « {} » refusée",
        absorbed.name, host.name
    );
    let mut problems = Vec::new();

    let mut duplicates = |kind: &str, left: Vec<&String>, right: Vec<&String>| {
        let right: BTreeSet<&String> = right.into_iter().collect();
        let both: Vec<&str> = left
            .into_iter()
            .filter(|id| right.contains(id))
            .map(String::as_str)
            .collect();
        if !both.is_empty() {
            problems.push(format!(
                "{kind} existent dans les deux modules : {}.",
                both.join(", ")
            ));
        }
    };
    duplicates(
        "Des sections",
        absorbed.sections.iter().map(|s| &s.id).collect(),
        host.sections.iter().map(|s| &s.id).collect(),
    );
    duplicates(
        "Des pages",
        absorbed.pages.iter().map(|p| &p.id).collect(),
        host.pages.iter().map(|p| &p.id).collect(),
    );
    duplicates(
        "Des fonctions",
        absorbed.functions.iter().map(|f| &f.id).collect(),
        host.functions.iter().map(|f| &f.id).collect(),
    );
    duplicates(
        "Des planifications",
        absorbed.schedules.iter().map(|s| &s.id).collect(),
        host.schedules.iter().map(|s| &s.id).collect(),
    );
    for need in &absorbed.clients {
        if host
            .clients
            .iter()
            .any(|other| other.id == need.id && other != need)
        {
            problems.push(format!(
                "Le client « {} » est déclaré différemment dans les deux modules.",
                need.id
            ));
        }
    }
    if !absorbed.webhooks.is_empty() {
        problems.push(format!(
            "Le module « {} » a des webhooks : leur adresse (…/hooks/{source}/…) changerait et les services qui les appellent ne les trouveraient plus. Retirer ces webhooks d’abord, ou garder les modules séparés.",
            absorbed.name
        ));
    }
    if files::is_folder(&space.module_dir(&format!("{source}-ajouts"))) {
        problems.push(format!(
            "Le module « {source}-ajouts » lit les tables de « {source} » : il perdrait cet accès."
        ));
    }
    let rename = qualified_rename(source, target);
    for id in space.module_ids() {
        if id == source || id == target {
            continue;
        }
        if let Ok(other) = space.module(&id) {
            if other.read_only() && references(&other, &rename) {
                problems.push(format!(
                    "Le module installé « {} » vise ce module et ne peut pas être modifié.",
                    other.name
                ));
            }
        }
    }
    let source_dir = space.module_dir(source);
    let target_dir = space.module_dir(target);
    let files: Vec<PathBuf> = files::files_under(&source_dir)
        .into_iter()
        .filter(|path| path != Path::new(MODULE_FILE) && !path.starts_with("migrations"))
        .collect();
    for path in &files {
        if files::taken(&target_dir.join(path)) {
            problems.push(format!(
                "Le fichier « {} » existe dans les deux modules.",
                path.display()
            ));
        }
    }
    let bindings = space.manifest()?.bindings;
    for need in &absorbed.clients {
        if let (Some(mine), Some(theirs)) = (
            bindings.get(&format!("{source}/{}", need.id)),
            bindings.get(&format!("{target}/{}", need.id)),
        ) {
            if mine != theirs {
                problems.push(format!(
                    "Le besoin « {} » est relié à deux clients différents.",
                    need.id
                ));
            }
        }
    }
    for problem in space_db::apply_migrations(space)? {
        if problem.module == source || problem.module == target {
            problems.push(format!(
                "La migration « {}/{} » est en échec : la corriger d’abord ({}).",
                problem.module, problem.file, problem.message
            ));
        }
    }
    let db = space_db::open(space)?;
    let tables = space_db::owned_tables(&db, space, source)?;
    let renames = table_renames(&tables, source, target);
    problems.extend(table_conflicts(&db, space, target, &renames, &[source])?);
    if !problems.is_empty() {
        return Err(refuse(&action, &problems));
    }

    // Migrations : recopiées sous les nouveaux noms de tables, à la suite de celles du module d’accueil.
    files::make_folder(&target_dir.join("migrations"))?;
    let mut written = Vec::new();
    for (number, file) in (next_migration(&target_dir)..).zip(migrations_of(&source_dir)) {
        let sql = replace_words(
            &read_source(&source_dir.join("migrations").join(&file))?,
            &renames,
        );
        let name = format!("{number:04}_{}", without_number(&file));
        files::write(&target_dir.join("migrations").join(&name), &sql)?;
        written.push((name, space_db::checksum(&sql)));
    }
    let applied = store::absorb_tables(&db, source, target, &renames, &written);
    if let Err(error) = applied {
        for (name, _) in &written {
            crate::kernel::best_effort::remove_file(&target_dir.join("migrations").join(name));
        }
        return Err(AppError::new(format!(
            "Les tables n’ont pas pu être renommées : {}",
            error.message
        )));
    }
    drop(db);

    // Fichiers : pages, fonctions, code partagé. Le code suit les nouveaux noms de tables et de fonctions.
    let function_renames: Vec<(String, String)> = absorbed
        .functions
        .iter()
        .map(|function| {
            (
                format!("{source}/{}", function.id),
                format!("{target}/{}", function.id),
            )
        })
        .collect();
    for path in &files {
        let (from, to) = (source_dir.join(path), target_dir.join(path));
        files::make_parent(&to)?;
        if is_source(path) {
            let text = replace_literals(
                &replace_words(&read_source(&from)?, &renames),
                &function_renames,
            );
            files::write(&to, &text)?;
            files::take_away(&from)?;
        } else {
            files::move_file(&from, &to)?;
        }
    }

    let mut merged = host.clone();
    merged.sections.extend(absorbed.sections.iter().cloned());
    merged.pages.extend(absorbed.pages.iter().cloned());
    merged.functions.extend(absorbed.functions.iter().cloned());
    for need in &absorbed.clients {
        if !merged.clients.iter().any(|other| other.id == need.id) {
            merged.clients.push(need.clone());
        }
    }
    merged.schedules.extend(absorbed.schedules.iter().cloned());
    rewrite_manifest(&mut merged, &rename);
    space.write_module(&merged)?;
    files::remove_module(&source_dir)?;

    // Les autres modules locaux qui visaient le module absorbé suivent : emplacements, `uses` et appels de fonctions.
    for id in space.module_ids() {
        let Ok(mut other) = space.module(&id) else {
            continue;
        };
        if other.read_only() {
            continue;
        }
        if id != target && rewrite_manifest(&mut other, &rename) {
            space.write_module(&other)?;
        }
        for path in files::files_under(&space.module_dir(&id)) {
            if is_source(&path) && path.extension().is_some_and(|extension| extension != "sql") {
                rewrite_file(&space.module_dir(&id).join(&path), |text| {
                    replace_literals(text, &function_renames)
                })?;
            }
        }
    }
    rewrite_layout(
        space,
        &rename,
        &|need| {
            need.strip_prefix(&format!("{source}/"))
                .map(|id| vec![format!("{target}/{id}")])
                .unwrap_or_default()
        },
        false,
    )?;
    let page_prefix = format!("page:{source}/");
    let function_prefix = format!("function:{source}/");
    carry_grants(state, space, &|key| {
        key.strip_prefix(&page_prefix)
            .map(|rest| (format!("page:{target}/{rest}"), false))
            .or_else(|| {
                key.strip_prefix(&function_prefix)
                    .map(|rest| (format!("function:{target}/{rest}"), false))
            })
    })?;
    // Les fichiers et les tables ont déjà bougé : ce qui ne suit pas ici se dit dans le journal, sans arrêter la fusion.
    let schedules: Vec<(String, String)> = absorbed
        .schedules
        .iter()
        .map(|schedule| (format!("{source}/{}", schedule.id), format!("{target}/{}", schedule.id)))
        .collect();
    let followed = [
        state.port::<dyn ScheduleFollowers>().schedules_renamed(state, space, &schedules),
        state.port::<dyn PageFollowers>().module_merged(state, space, source, target),
    ];
    for error in followed.into_iter().filter_map(Result::err) {
        log::warn!("Fusion de {source} dans {target}, suite incomplète : {}", error.message);
    }
    state.port::<dyn PageFollowers>().carry_page_conversations(state, space, &|page| {
        page.strip_prefix(&format!("{source}/")).map(|rest| format!("{target}/{rest}"))
    })?;
    Ok(MergeReport {
        pages: absorbed.pages.len(),
        functions: absorbed.functions.len(),
        tables: renames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::space_db;
    use std::fs;
    use crate::space::{FunctionDecl, ModuleManifest, PageDecl, Placement, SectionDecl, Uses, WebhookDecl};

    #[test]
    fn an_unreadable_source_is_an_error_and_a_missing_one_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_source(&dir.path().join("absent.tsx")).unwrap(), "");
        // Un dossier à la place du fichier : illisible, jamais réécrit comme un fichier vide.
        assert!(read_source(dir.path()).is_err());
    }

    fn page(id: &str, placement: Placement) -> PageDecl {
        PageDecl {
            id: id.into(),
            title: id.into(),
            icon: None,
            description: String::new(),
            placement,
            uses: Uses::default(),
            per_instance: None,
            agent: None,
        }
    }

    fn module(
        space: &Space,
        id: &str,
        sections: &[&str],
        pages: Vec<PageDecl>,
        functions: &[&str],
    ) {
        let manifest = ModuleManifest {
            id: id.into(),
            name: id.to_uppercase(),
            version: "0.1.0".into(),
            sections: sections
                .iter()
                .map(|s| SectionDecl {
                    id: (*s).into(),
                    label: (*s).into(),
                    ..Default::default()
                })
                .collect(),
            pages,
            functions: functions
                .iter()
                .map(|f| FunctionDecl {
                    id: (*f).into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        space.write_module(&manifest).unwrap();
    }

    fn write(space: &Space, path: &str, text: &str) {
        let path = space.root.join("modules").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn count(space: &Space, sql: &str) -> i64 {
        space_db::open(space)
            .unwrap()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }

    fn setup() -> (tempfile::TempDir, Arc<AppState>, Space) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space.clone()));
        (dir, state, space)
    }

    async fn invoke(state: &Arc<AppState>, command: &str, args: Value) -> Result<Value, String> {
        crate::entry::dispatch::dispatch(state.clone(), command, args)
            .await
            .map_err(|error| error.message)
    }

    #[test]
    fn table_names_are_replaced_as_whole_words_only() {
        let renames = vec![("notes_items".to_string(), "suivi_items".to_string())];
        assert_eq!(
            replace_words(
                "SELECT * FROM notes_items JOIN notes_items_tags; \"notes_items\"",
                &renames
            ),
            "SELECT * FROM suivi_items JOIN notes_items_tags; \"suivi_items\""
        );
        assert_eq!(without_number("0003_taches.sql"), "taches.sql");
    }

    /// Deux modules locaux deviennent un : pages, fonctions, migrations et données suivent, les références des
    /// autres modules et de la navigation aussi, sans commit.
    #[tokio::test(flavor = "multi_thread")]
    async fn merging_two_local_modules_keeps_pages_functions_and_data() {
        let (_dir, state, space) = setup();
        module(
            &space,
            "notes",
            &["principal"],
            vec![page(
                "liste",
                Placement::Tab {
                    section: "principal".into(),
                },
            )],
            &["compter"],
        );
        write(&space, "notes/pages/liste.tsx", "import { db, functions } from \"@alfred/sdk\";\nexport default function Page() { void db.query(\"SELECT * FROM notes_items\"); void functions.call(\"compter\"); return null; }\n");
        write(
            &space,
            "notes/functions/compter.ts",
            "export default async () => ({ n: 1 });\n",
        );
        write(&space, "notes/lib/format.ts", "export const f = 1;\n");
        write(
            &space,
            "notes/migrations/0001_items.sql",
            "CREATE TABLE notes_items (id INTEGER PRIMARY KEY, titre TEXT);\n",
        );
        module(
            &space,
            "suivi",
            &["suivi"],
            vec![page(
                "taches",
                Placement::Tab {
                    section: "suivi".into(),
                },
            )],
            &[],
        );
        write(
            &space,
            "suivi/pages/taches.tsx",
            "export default function Page() { return null; }\n",
        );
        write(
            &space,
            "suivi/migrations/0001_taches.sql",
            "CREATE TABLE suivi_taches (id INTEGER PRIMARY KEY);\n",
        );
        // Un autre module appelle une fonction du module fusionné et pose un panneau sur sa page.
        let mut extra = ModuleManifest {
            id: "outils".into(),
            name: "Outils".into(),
            ..Default::default()
        };
        extra.pages.push(page(
            "detail",
            Placement::Panel {
                page: "notes/liste".into(),
                role: Default::default(),
            },
        ));
        space.write_module(&extra).unwrap();
        write(&space, "outils/pages/detail.tsx", "import { functions } from \"@alfred/sdk\";\nvoid functions.call(\"notes/compter\");\nexport default function Page() { return null; }\n");
        assert!(space_db::apply_migrations(&space).unwrap().is_empty());
        space_db::open(&space)
            .unwrap()
            .execute("INSERT INTO notes_items (titre) VALUES ('garder')", [])
            .unwrap();
        let mut notes = space.module("notes").unwrap();
        notes.schedules.push(serde_json::from_value(json!({ "id": "relever", "function": "compter", "everyMinutes": 60 })).unwrap());
        space.write_module(&notes).unwrap();
        // Ce que la base d’Alfred sait du module : l’état d’une tâche, une page agent, un périmètre.
        let key = space.key();
        state.port::<dyn ScheduleFollowers>().schedules_renamed(&state, &space, &[]).unwrap();
        {
            let db = state.app_db().unwrap();
            db.execute("INSERT INTO schedule_state (space, schedule, enabled) VALUES (?1, 'notes/relever', 0)", [&key]).unwrap();
            db.execute("INSERT INTO agent_page_specs (conversation, space, module, page, spec) VALUES ('c1', ?1, 'notes', 'notes/liste', '{}')", [&key]).unwrap();
            db.execute("INSERT INTO agent_scopes (conversation, module, functions) VALUES ('c1', 'notes', '[]')", []).unwrap();
        }
        crate::platform::git::commit_all(&space.root, "départ").unwrap();

        let merged = invoke(
            &state,
            "modules.merge",
            json!({ "source": "notes", "target": "suivi" }),
        )
        .await
        .unwrap();
        let followed: (String, i64, String, String, String) = state
            .app_db()
            .unwrap()
            .query_row(
                "SELECT schedule, enabled, p.module, page, s.module FROM schedule_state, agent_page_specs p, agent_scopes s WHERE p.conversation = 'c1' AND s.conversation = 'c1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .unwrap();
        assert_eq!(followed, ("suivi/relever".into(), 0, "suivi".into(), "suivi/liste".into(), "suivi".into()));
        assert!(merged.get("commit").is_none(), "{merged}");
        assert!(!space.module_dir("notes").exists());
        let suivi = space.module("suivi").unwrap();
        assert!(
            suivi.pages.iter().any(|p| p.id == "liste")
                && suivi.functions.iter().any(|f| f.id == "compter")
        );
        assert!(space.module_dir("suivi").join("lib/format.ts").is_file());
        let page_text = fs::read_to_string(space.page_file("suivi", "liste")).unwrap();
        assert!(
            page_text.contains("FROM suivi_items") && page_text.contains("call(\"compter\")"),
            "{page_text}"
        );
        assert!(fs::read_to_string(space.page_file("outils", "detail"))
            .unwrap()
            .contains("\"suivi/compter\""));
        assert_eq!(
            space.module("outils").unwrap().pages[0].placement,
            Placement::Panel {
                page: "suivi/liste".into(),
                role: Default::default()
            }
        );
        assert_eq!(
            count(
                &space,
                "SELECT count(*) FROM suivi_items WHERE titre = 'garder'"
            ),
            1,
            "les données suivent"
        );
        let migration =
            fs::read_to_string(space.module_dir("suivi").join("migrations/0002_items.sql"))
                .unwrap();
        assert!(migration.contains("CREATE TABLE suivi_items"));
        assert!(
            space_db::apply_migrations(&space).unwrap().is_empty(),
            "rien ne repasse, rien n’échoue"
        );
        let snapshot = space.snapshot().unwrap();
        assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
        let history = crate::platform::git::log(&space.root, 5, None).unwrap();
        assert_eq!(history.len(), 1, "la fusion ne commite rien");

        // Un module installé est refusé, avec la raison.
        let mut installed = ModuleManifest {
            id: "achat".into(),
            name: "Achats".into(),
            ..Default::default()
        };
        installed.origin = Some(crate::space::Origin {
            marketplace: "m".into(),
            version: "1".into(),
            commit: "c".into(),
            ..Default::default()
        });
        space.write_module(&installed).unwrap();
        let refused = invoke(
            &state,
            "modules.merge",
            json!({ "source": "achat", "target": "suivi" }),
        )
        .await
        .unwrap_err();
        assert!(refused.contains("lecture seule"), "{refused}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_merge_that_is_not_safe_is_refused_with_its_reasons() {
        let (_dir, state, space) = setup();
        module(
            &space,
            "notes",
            &[],
            vec![page("liste", Placement::Settings)],
            &["recevoir"],
        );
        let mut notes = space.module("notes").unwrap();
        notes.webhooks.push(WebhookDecl {
            id: "entree".into(),
            description: String::new(),
            function: "recevoir".into(),
        });
        space.write_module(&notes).unwrap();
        module(
            &space,
            "suivi",
            &[],
            vec![page("liste", Placement::Settings)],
            &[],
        );
        let refused = invoke(
            &state,
            "modules.merge",
            json!({ "source": "notes", "target": "suivi" }),
        )
        .await
        .unwrap_err();
        assert!(
            refused.contains("Des pages existent dans les deux modules : liste."),
            "{refused}"
        );
        assert!(refused.contains("webhooks"), "{refused}");
        assert!(space.module_dir("notes").exists(), "rien n’a bougé");
    }

    /// Des pages choisies partent dans un nouveau module avec les fonctions et les tables qu’elles seules utilisent ;
    /// ce qui est partagé reste et s’appelle par « module/id ».
    #[tokio::test(flavor = "multi_thread")]
    async fn splitting_moves_chosen_pages_with_what_only_they_use() {
        let (_dir, state, space) = setup();
        module(
            &space,
            "ventes",
            &["principal", "archives"],
            vec![
                page(
                    "factures",
                    Placement::Tab {
                        section: "principal".into(),
                    },
                ),
                page(
                    "clients",
                    Placement::Tab {
                        section: "principal".into(),
                    },
                ),
                page(
                    "anciennes",
                    Placement::Tab {
                        section: "archives".into(),
                    },
                ),
            ],
            &["archiver", "formater"],
        );
        write(&space, "ventes/pages/factures.tsx", "import { db, functions } from \"@alfred/sdk\";\nvoid db.query(\"SELECT * FROM ventes_factures\");\nvoid functions.call(\"formater\");\nexport default function Page() { return null; }\n");
        write(
            &space,
            "ventes/pages/clients.tsx",
            "export default function Page() { return null; }\n",
        );
        write(&space, "ventes/pages/anciennes.tsx", "import { db, functions } from \"@alfred/sdk\";\nvoid db.query(\"SELECT * FROM ventes_archives\");\nvoid functions.call(\"archiver\");\nvoid functions.call(\"formater\");\nexport default function Page() { return null; }\n");
        write(&space, "ventes/functions/archiver.ts", "import { db } from \"@alfred/sdk\";\nexport default async () => db.query(\"SELECT * FROM ventes_archives\");\n");
        write(
            &space,
            "ventes/functions/formater.ts",
            "export default async () => ({});\n",
        );
        write(&space, "ventes/migrations/0001_tables.sql", "CREATE TABLE ventes_factures (id INTEGER PRIMARY KEY);\nCREATE TABLE ventes_archives (id INTEGER PRIMARY KEY, annee INTEGER);\nCREATE INDEX ventes_archives_annee ON ventes_archives (annee);\n");
        assert!(space_db::apply_migrations(&space).unwrap().is_empty());
        space_db::open(&space)
            .unwrap()
            .execute("INSERT INTO ventes_archives (annee) VALUES (2019)", [])
            .unwrap();
        crate::platform::git::commit_all(&space.root, "départ").unwrap();

        let plan = invoke(
            &state,
            "modules.splitPlan",
            json!({ "module": "ventes", "pages": ["anciennes"] }),
        )
        .await
        .unwrap();
        assert_eq!(plan["functions"], json!(["archiver"]));
        assert_eq!(plan["sharedFunctions"], json!(["formater"]));
        assert_eq!(plan["sections"], json!(["archives"]));
        assert_eq!(plan["tables"], json!(["ventes_archives"]));
        assert_eq!(plan["problems"], json!([]));

        let split = invoke(
            &state,
            "modules.split",
            json!({ "module": "ventes", "pages": ["anciennes"], "name": "Archives" }),
        )
        .await
        .unwrap();
        assert_eq!(split["module"], json!("archives"));
        let archives = space.module("archives").unwrap();
        assert_eq!(
            archives.pages[0].placement,
            Placement::Tab {
                section: "archives".into()
            }
        );
        assert_eq!(archives.functions[0].id, "archiver");
        let page_text = fs::read_to_string(space.page_file("archives", "anciennes")).unwrap();
        assert!(
            page_text.contains("archives_archives")
                && page_text.contains("\"ventes/formater\"")
                && page_text.contains("call(\"archiver\")"),
            "{page_text}"
        );
        assert!(!space.page_file("ventes", "anciennes").exists());
        assert_eq!(
            count(
                &space,
                "SELECT count(*) FROM archives_archives WHERE annee = 2019"
            ),
            1,
            "les données suivent"
        );
        let ventes = space.module("ventes").unwrap();
        assert_eq!(ventes.sections.len(), 1);
        assert!(
            ventes.functions.iter().any(|f| f.id == "formater")
                && !ventes.functions.iter().any(|f| f.id == "archiver")
        );
        assert!(
            space_db::apply_migrations(&space).unwrap().is_empty(),
            "les migrations générées sont marquées appliquées"
        );
        assert!(space.snapshot().unwrap().problems.is_empty());
        // Rejouées sur une base neuve, les migrations redonnent la même structure.
        fs::remove_file(space.local_dir().join("data.sqlite")).unwrap();
        let _ = fs::remove_file(space.local_dir().join("data.sqlite-wal"));
        let _ = fs::remove_file(space.local_dir().join("data.sqlite-shm"));
        assert!(space_db::apply_migrations(&space).unwrap().is_empty());
        assert_eq!(count(&space, "SELECT count(*) FROM sqlite_master WHERE name IN ('archives_archives', 'archives_archives_annee', 'ventes_factures')"), 3);
        assert_eq!(
            count(
                &space,
                "SELECT count(*) FROM sqlite_master WHERE name = 'ventes_archives'"
            ),
            0
        );

        // Une table partagée entre ce qui part et ce qui reste fait refuser, sans rien déplacer.
        write(&space, "ventes/pages/clients.tsx", "import { db } from \"@alfred/sdk\";\nvoid db.query(\"SELECT * FROM ventes_factures\");\nexport default function Page() { return null; }\n");
        let refused = invoke(
            &state,
            "modules.split",
            json!({ "module": "ventes", "pages": ["factures"], "name": "Autre" }),
        )
        .await
        .unwrap_err();
        assert!(
            refused.contains("« ventes_factures » sert aux pages déplacées et à ce qui reste"),
            "{refused}"
        );
        assert!(space.page_file("ventes", "factures").exists());
    }
}
