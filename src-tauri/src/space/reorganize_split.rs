//! Scission d’un module local : les pages choisies partent dans un nouveau module avec ce qu’elles seules utilisent.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::Serialize;

use super::adapters::reorganize_files as files;
use super::adapters::reorganize_store as store;
use super::reorganize_refs::{refuse, writable, replace_words, mentions_word, replace_literals, mentions_literal, is_source, read_source, rewrite_file, next_migration, rewrite_manifest, references, rewrite_layout, carry_grants, table_renames, table_conflicts};
use crate::space::api::plugs::PageFollowers;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::space::{self, ModuleManifest, Placement, Space};
use crate::space::space_db::{self, table_prefix};

#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SplitPlan {
    pub pages: Vec<String>,
    /// Fonctions que seules les pages déplacées utilisent : elles partent avec elles.
    pub functions: Vec<String>,
    /// Fonctions utilisées par les pages déplacées et par ce qui reste : elles restent, appelées par « module/id ».
    pub shared_functions: Vec<String>,
    pub sections: Vec<String>,
    /// Tables que seul le code déplacé utilise : elles partent avec leurs données.
    pub tables: Vec<String>,
    /// Raisons d’un refus ; vide si la scission est possible.
    pub problems: Vec<String>,
}

struct Usage {
    /// Fonctions du module appelées par chaque élément (`page:id`, `function:id`, `webhook:id`, `schedule:id`).
    calls: BTreeMap<String, BTreeSet<String>>,
}

fn usage(space: &Space, module: &ModuleManifest) -> AppResult<Usage> {
    let ids: Vec<&String> = module
        .functions
        .iter()
        .map(|function| &function.id)
        .collect();
    let mentioned = |text: &str, uses: &[String]| -> BTreeSet<String> {
        ids.iter()
            .filter(|id| {
                let qualified = format!("{}/{id}", module.id);
                uses.iter()
                    .any(|used| used == id.as_str() || *used == qualified)
                    || mentions_literal(text, id)
                    || mentions_literal(text, &qualified)
            })
            .map(|id| id.to_string())
            .collect()
    };
    let mut calls = BTreeMap::new();
    for page in &module.pages {
        let text = read_source(&space.page_file(&module.id, &page.id))?;
        // Une page agent n’a pas de TSX : ses fonctions sont dans sa déclaration.
        let mut uses = page.uses.functions.clone();
        uses.extend(page.agent.iter().flat_map(|agent| agent.functions.iter().map(|offered| offered.name().to_string())));
        calls.insert(
            format!("page:{}", page.id),
            mentioned(&text, &uses),
        );
    }
    for function in &module.functions {
        let text = read_source(&space.function_file(&module.id, &function.id))?;
        let mut used = mentioned(&text, &function.uses.functions);
        used.remove(&function.id);
        calls.insert(format!("function:{}", function.id), used);
    }
    for webhook in &module.webhooks {
        calls.insert(
            format!("webhook:{}", webhook.id),
            BTreeSet::from([webhook.function.clone()]),
        );
    }
    for schedule in &module.schedules {
        calls.insert(
            format!("schedule:{}", schedule.id),
            BTreeSet::from([schedule.function.clone()]),
        );
    }
    Ok(Usage { calls })
}

/// Ce que déplacerait la scission de `pages` hors du module, et ce qui l’empêche.
pub fn plan_split(space: &Space, module_id: &str, pages: &[String]) -> AppResult<SplitPlan> {
    let module = writable(space, module_id)?;
    let mut plan = SplitPlan::default();
    let selected: BTreeSet<String> = pages
        .iter()
        .map(|page| page.rsplit('/').next().unwrap_or(page).to_string())
        .collect();
    if selected.is_empty() {
        plan.problems
            .push("Choisir au moins une page à déplacer.".into());
        return Ok(plan);
    }
    for page in &selected {
        if !module.pages.iter().any(|declared| &declared.id == page) {
            plan.problems
                .push(format!("La page « {module_id}/{page} » n’existe pas."));
        }
    }
    if selected.len() == module.pages.len() {
        plan.problems.push("Garder au moins une page dans le module : déplacer toutes ses pages revient à le renommer.".into());
    }
    plan.pages = selected
        .iter()
        .map(|page| format!("{module_id}/{page}"))
        .collect();

    // Une fonction part quand tous ceux qui l’appellent partent, et qu’au moins l’un d’eux part.
    let usage = usage(space, &module)?;
    let mut moved: BTreeSet<String> = selected.iter().map(|page| format!("page:{page}")).collect();
    loop {
        let mut grew = false;
        for function in &module.functions {
            let key = format!("function:{}", function.id);
            if moved.contains(&key) {
                continue;
            }
            let users: Vec<&String> = usage
                .calls
                .iter()
                .filter(|(user, called)| **user != key && called.contains(&function.id))
                .map(|(user, _)| user)
                .collect();
            if !users.is_empty() && users.iter().all(|user| moved.contains(*user)) {
                moved.insert(key);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    plan.functions = module
        .functions
        .iter()
        .filter(|function| moved.contains(&format!("function:{}", function.id)))
        .map(|function| function.id.clone())
        .collect();
    let mut shared = BTreeSet::new();
    for (user, called) in &usage.calls {
        if moved.contains(user) {
            shared.extend(
                called
                    .iter()
                    .filter(|id| !plan.functions.contains(id))
                    .cloned(),
            );
        }
    }
    plan.shared_functions = shared.into_iter().collect();

    // Une section part avec ses pages quand elles partent toutes.
    for section in &module.sections {
        let qualified = format!("{module_id}/{}", section.id);
        let inside: Vec<&String> = module
            .pages
            .iter()
            .filter(|page| matches!(&page.placement, Placement::Tab { section: target } if *target == section.id || *target == qualified))
            .map(|page| &page.id)
            .collect();
        if !inside.is_empty() && inside.iter().all(|page| selected.contains(*page)) {
            plan.sections.push(section.id.clone());
        }
    }

    // Tables : chacune reste ou part, jamais partagée entre deux modules.
    let dir = space.module_dir(module_id);
    let moved_text: Vec<String> = selected
        .iter()
        .map(|page| read_source(&space.page_file(module_id, page)))
        .chain(
            plan.functions
                .iter()
                .map(|function| read_source(&space.function_file(module_id, function))),
        )
        .collect::<AppResult<_>>()?;
    let lib: Vec<String> = files::files_under(&dir.join("lib"))
        .iter()
        .map(|path| read_source(&dir.join("lib").join(path)))
        .collect::<AppResult<_>>()?;
    let remaining_text: Vec<String> = module
        .pages
        .iter()
        .filter(|page| !selected.contains(&page.id))
        .map(|page| read_source(&space.page_file(module_id, &page.id)))
        .chain(
            module
                .functions
                .iter()
                .filter(|function| !plan.functions.contains(&function.id))
                .map(|function| read_source(&space.function_file(module_id, &function.id))),
        )
        .chain(lib.iter().cloned().map(Ok))
        .collect::<AppResult<_>>()?;
    let lib_used = moved_text.iter().any(|text| text.contains("lib/"));
    for problem in space_db::apply_migrations(space)? {
        if problem.module == module_id {
            plan.problems.push(format!(
                "La migration « {} » est en échec : la corriger d’abord.",
                problem.file
            ));
        }
    }
    let db = space_db::open(space)?;
    let tables = space_db::owned_tables(&db, space, module_id)?;
    for table in &tables {
        let by_moved = moved_text.iter().any(|text| mentions_word(text, table))
            || (lib_used && lib.iter().any(|text| mentions_word(text, table)));
        let by_remaining = remaining_text.iter().any(|text| mentions_word(text, table));
        match (by_moved, by_remaining) {
            (true, true) => plan.problems.push(format!(
                "La table « {table} » sert aux pages déplacées et à ce qui reste : une table n’appartient qu’à un module. Déplacer aussi les pages qui l’utilisent, ou garder ces pages ensemble."
            )),
            (true, false) => plan.tables.push(table.clone()),
            _ => {}
        }
    }
    for table in &plan.tables {
        let parents = store::referenced_by(&db, table)?;
        for parent in parents {
            if !plan
                .tables
                .iter()
                .any(|moved| moved.eq_ignore_ascii_case(&parent))
            {
                plan.problems.push(format!(
                    "La table « {table} » référence « {parent} », qui resterait dans le module."
                ));
            }
        }
        for other in tables.iter().filter(|other| !plan.tables.contains(other)) {
            let parents = store::referenced_by(&db, other)?;
            if parents
                .iter()
                .any(|parent| parent.eq_ignore_ascii_case(table))
            {
                plan.problems.push(format!(
                    "La table « {other} », qui reste, référence « {table} », qui partirait."
                ));
            }
        }
    }

    // Modules installés qui visent une page ou une section qui partirait.
    let moving: BTreeSet<String> = plan
        .pages
        .iter()
        .cloned()
        .chain(
            plan.sections
                .iter()
                .map(|section| format!("{module_id}/{section}")),
        )
        .chain(
            plan.functions
                .iter()
                .map(|function| format!("{module_id}/{function}")),
        )
        .collect();
    let rename = |value: &str| moving.contains(value).then(|| value.to_string());
    for id in space.module_ids() {
        if let Ok(other) = space.module(&id) {
            if id != module_id && other.read_only() && references(&other, &rename) {
                plan.problems.push(format!(
                    "Le module installé « {} » vise une page ou une fonction déplacée.",
                    other.name
                ));
            }
        }
    }
    Ok(plan)
}

fn new_module_id(space: &Space, db: &store::Db, name: &str) -> AppResult<String> {
    let base = space::slug(name);
    if base.is_empty() {
        return Err(AppError::new("Donner un nom au nouveau module."));
    }
    let existing: BTreeSet<String> = space.module_ids().into_iter().collect();
    let tables = store::all_names(db)?;
    // Ni un module existant, ni un préfixe qui s’approprierait des tables déjà là.
    let free = |id: &str| {
        !existing.contains(id)
            && !tables
                .iter()
                .any(|table| table.starts_with(&table_prefix(id)))
    };
    std::iter::once(base.clone())
        .chain((2..100).map(|index| format!("{base}-{index}")))
        .find(|id| space::valid_id(id) && free(id))
        .ok_or_else(|| AppError::new("Aucun identifiant libre pour ce nom de module."))
}

/// Déplace `pages` (et ce que le plan emporte avec elles) dans un nouveau module nommé `name` ; renvoie son
/// identifiant.
pub fn split(
    state: &AppState,
    space: &Space,
    module_id: &str,
    pages: &[String],
    name: &str,
) -> AppResult<String> {
    let plan = plan_split(space, module_id, pages)?;
    let module = space.module(module_id)?;
    if !plan.problems.is_empty() {
        return Err(refuse(
            &format!("Scission de « {} » refusée", module.name),
            &plan.problems,
        ));
    }
    let db = space_db::open(space)?;
    let created = new_module_id(space, &db, name)?;
    let source_dir = space.module_dir(module_id);
    let target_dir = space.module_dir(&created);
    let selected: BTreeSet<String> = plan
        .pages
        .iter()
        .map(|page| page.rsplit('/').next().unwrap_or(page).to_string())
        .collect();
    let renames = table_renames(&plan.tables, module_id, &created);
    let conflicts = table_conflicts(&db, space, &created, &renames, &[])?;
    if !conflicts.is_empty() {
        return Err(refuse(
            &format!("Scission de « {} » refusée", module.name),
            &conflicts,
        ));
    }

    // Références qualifiées qui changent de module.
    let moving: BTreeMap<String, String> = selected
        .iter()
        .map(|page| page.as_str())
        .chain(plan.sections.iter().map(String::as_str))
        .chain(plan.functions.iter().map(String::as_str))
        .map(|id| (format!("{module_id}/{id}"), format!("{created}/{id}")))
        .collect();
    let rename = |value: &str| moving.get(value).cloned();

    // Tables : décrites par une migration du nouveau module, retirées par une migration du module d’origine. Les
    // deux sont marquées comme appliquées : la base a déjà la bonne structure, renommée dans la même transaction.
    let mut create_sql = String::new();
    let mut drop_sql = String::new();
    // Index et déclencheurs des tables qui partent : renommés eux aussi, sinon une base neuve qui rejoue les deux
    // modules verrait deux index du même nom.
    let objects: Vec<(String, String, String)> = {
        let names: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let rows = store::declarations(&db)?;
        rows.into_iter()
            .filter(|(_, _, table, _)| names.iter().any(|name| name.eq_ignore_ascii_case(table)))
            .map(|(kind, name, _, sql)| (kind, name, sql))
            .collect()
    };
    let (old_prefix, new_prefix) = (table_prefix(module_id), table_prefix(&created));
    let mut every_rename = renames.clone();
    for (kind, name, _) in &objects {
        if kind != "table" {
            let renamed = match name.strip_prefix(&old_prefix) {
                Some(rest) => format!("{new_prefix}{rest}"),
                None => format!("{new_prefix}{name}"),
            };
            every_rename.push((name.clone(), renamed));
        }
    }
    if !renames.is_empty() {
        create_sql.push_str(&format!(
            "-- Tables reprises du module {module_id} lors de la scission, avec leurs données.\n"
        ));
        for (_, _, sql) in &objects {
            create_sql.push_str(&replace_words(sql, &every_rename));
            create_sql.push_str(";\n");
        }
        drop_sql.push_str(&format!(
            "-- Tables parties dans le module {created} lors de la scission.\n"
        ));
        for table in plan.tables.iter().rev() {
            drop_sql.push_str(&format!("DROP TABLE IF EXISTS {table};\n"));
        }
    }
    let create_name = format!("0001_reprise_{}.sql", module_id.replace('-', "_"));
    let drop_name = format!(
        "{:04}_scission_{}.sql",
        next_migration(&source_dir),
        created.replace('-', "_")
    );
    if !renames.is_empty() {
        let recreated: Vec<(&str, &str, String)> = objects
            .iter()
            .filter(|(kind, _, _)| kind != "table")
            .map(|(kind, name, sql)| {
                let keyword = if kind == "trigger" {
                    "TRIGGER"
                } else {
                    "INDEX"
                };
                (keyword, name.as_str(), replace_words(sql, &every_rename))
            })
            .collect();
        let marks = [
            (created.as_str(), create_name.as_str(), space_db::checksum(&create_sql)),
            (module_id, drop_name.as_str(), space_db::checksum(&drop_sql)),
        ];
        let applied = store::split_tables(&db, &renames, &recreated, &marks);
        if let Err(error) = applied {
            return Err(AppError::new(format!(
                "Les tables n’ont pas pu être déplacées : {}",
                error.message
            )));
        }
        files::make_folder(&target_dir.join("migrations"))?;
        files::write(&target_dir.join("migrations").join(&create_name), &create_sql)?;
        files::write(&source_dir.join("migrations").join(&drop_name), &drop_sql)?;
    }
    drop(db);

    // Manifestes.
    let mut origin = module.clone();
    let mut target = ModuleManifest {
        id: created.clone(),
        name: name.trim().to_string(),
        version: "0.1.0".to_string(),
        description: format!("Pages reprises du module {}.", module.name),
        ..ModuleManifest::default()
    };
    target.sections = origin
        .sections
        .iter()
        .filter(|section| plan.sections.contains(&section.id))
        .cloned()
        .collect();
    origin
        .sections
        .retain(|section| !plan.sections.contains(&section.id));
    let qualify = |value: &str, moves: &dyn Fn(&str) -> bool| -> String {
        if value.contains('/') || moves(value) {
            value.to_string()
        } else {
            format!("{module_id}/{value}")
        }
    };
    for mut page in origin
        .pages
        .iter()
        .filter(|page| selected.contains(&page.id))
        .cloned()
    {
        if let Placement::Tab { section } = &mut page.placement {
            *section = qualify(section, &|id| plan.sections.iter().any(|moved| moved == id));
        }
        page.uses.functions = page
            .uses
            .functions
            .iter()
            .map(|id| qualify(id, &|id| plan.functions.iter().any(|moved| moved == id)))
            .collect();
        if let Some(agent) = &mut page.agent {
            for offered in &mut agent.functions {
                let name = offered.name_mut();
                *name = qualify(name, &|id| plan.functions.iter().any(|moved| moved == id));
            }
        }
        target.pages.push(page);
    }
    origin.pages.retain(|page| !selected.contains(&page.id));
    for mut function in origin
        .functions
        .iter()
        .filter(|function| plan.functions.contains(&function.id))
        .cloned()
    {
        function.uses.functions = function
            .uses
            .functions
            .iter()
            .map(|id| qualify(id, &|id| plan.functions.iter().any(|moved| moved == id)))
            .collect();
        target.functions.push(function);
    }
    origin
        .functions
        .retain(|function| !plan.functions.contains(&function.id));
    target.clients = origin.clients.clone();
    rewrite_manifest(&mut target, &rename);
    rewrite_manifest(&mut origin, &rename);
    space.write_module(&target)?;
    space.write_module(&origin)?;

    // Fichiers : pages et fonctions déplacées, code partagé recopié s’il est importé. Le code déplacé appelle les
    // fonctions restées par « module/id » et ses tables par leur nouveau nom.
    let stayed: Vec<(String, String)> = plan
        .shared_functions
        .iter()
        .map(|id| (id.clone(), format!("{module_id}/{id}")))
        .collect();
    let function_moves: Vec<(String, String)> = moving
        .iter()
        .map(|(from, to)| (from.clone(), to.clone()))
        .collect();
    let rewrite = |text: &str| {
        replace_literals(
            &replace_literals(&replace_words(text, &renames), &stayed),
            &function_moves,
        )
    };
    let mut moves: Vec<(PathBuf, bool)> = selected
        .iter()
        .map(|page| (PathBuf::from("pages").join(format!("{page}.tsx")), true))
        .collect();
    moves.extend(
        plan.functions
            .iter()
            .map(|id| {
                let name = module
                    .functions
                    .iter()
                    .find(|declared| &declared.id == id)
                    .map(|declared| declared.file_name())
                    .unwrap_or_else(|| format!("{id}.ts"));
                (PathBuf::from("functions").join(name), true)
            }),
    );
    let mut lib_used = false;
    for (path, _) in &moves {
        if read_source(&source_dir.join(path))?.contains("lib/") {
            lib_used = true;
            break;
        }
    }
    if lib_used {
        moves.extend(
            files::files_under(&source_dir.join("lib"))
                .into_iter()
                .map(|path| (PathBuf::from("lib").join(path), false)),
        );
    }
    for (path, take) in moves {
        let from = source_dir.join(&path);
        if !files::is_file(&from) {
            continue;
        }
        let to = target_dir.join(&path);
        files::make_parent(&to)?;
        if is_source(&path) {
            files::write(&to, &rewrite(&read_source(&from)?))?;
        } else {
            files::copy(&from, &to)?;
        }
        if take {
            files::take_away(&from)?;
        }
    }

    // Les autres modules locaux suivent : emplacements, `uses` et appels « module/fonction ».
    for id in space.module_ids() {
        if id == created || id == module_id {
            continue;
        }
        let Ok(mut other) = space.module(&id) else {
            continue;
        };
        if other.read_only() {
            continue;
        }
        if rewrite_manifest(&mut other, &rename) {
            space.write_module(&other)?;
        }
        for path in files::files_under(&space.module_dir(&id)) {
            if is_source(&path) && path.extension().is_some_and(|extension| extension != "sql") {
                rewrite_file(&space.module_dir(&id).join(&path), |text| {
                    replace_literals(text, &function_moves)
                })?;
            }
        }
    }
    for path in files::files_under(&source_dir) {
        if is_source(&path) && path.extension().is_some_and(|extension| extension != "sql") {
            rewrite_file(&source_dir.join(&path), |text| {
                replace_literals(text, &function_moves)
            })?;
        }
    }
    let needs: Vec<String> = target.clients.iter().map(|need| need.id.clone()).collect();
    rewrite_layout(
        space,
        &rename,
        &|need| {
            need.strip_prefix(&format!("{module_id}/"))
                .filter(|id| needs.iter().any(|wanted| wanted == id))
                .map(|id| vec![format!("{created}/{id}")])
                .unwrap_or_default()
        },
        true,
    )?;
    let module_functions = format!("function:{module_id}/*");
    carry_grants(state, space, &|key| {
        if key == module_functions {
            return Some((format!("function:{created}/*"), true));
        }
        if let Some(reference) = key.strip_prefix("page:") {
            return moving
                .get(reference)
                .map(|next| (format!("page:{next}"), false));
        }
        if let Some(reference) = key.strip_prefix("function:") {
            return moving
                .get(reference)
                .map(|next| (format!("function:{next}"), false));
        }
        None
    })?;
    state.port::<dyn PageFollowers>().carry_page_conversations(state, space, &|page| moving.get(page).cloned())?;
    Ok(created)
}
