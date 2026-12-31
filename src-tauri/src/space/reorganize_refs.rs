//! Ce qu’une fusion ou une scission réécrit : noms de tables, références entre modules, navigation et accords.

use std::collections::BTreeMap;
use std::path::Path;

use super::adapters::reorganize_files as files;
use super::adapters::reorganize_store as store;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::space::{ModuleManifest, Placement, Space};
use crate::space::space_db::table_prefix;

pub(super) fn refuse(action: &str, problems: &[String]) -> AppError {
    AppError::new(format!("{action} : {}", problems.join(" ")))
}

pub(super) fn writable(space: &Space, id: &str) -> AppResult<ModuleManifest> {
    let module = space.module(id)?;
    if module.imported() {
        return Err(AppError::new(format!(
            "Le module « {} » est importé d’une source : il est en lecture seule et ne se fusionne ni ne se scinde. Le détacher d’abord pour en faire un module local.",
            module.name
        )));
    }
    Ok(module)
}

// ---------------------------------------------------------------------------------------------------------------
// Textes : noms de tables et références de fonctions
// ---------------------------------------------------------------------------------------------------------------

pub(super) fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// Remplace les mots entiers `ancien` → `nouveau` : un nom de table n’est pas modifié à l’intérieur d’un autre nom.
pub(super) fn replace_words(text: &str, renames: &[(String, String)]) -> String {
    if renames.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    'scan: while index < text.len() {
        let starts_word = text[..index]
            .chars()
            .next_back()
            .is_none_or(|before| !is_word(before));
        if starts_word {
            for (old, new) in renames {
                if text[index..].starts_with(old.as_str()) {
                    let end = index + old.len();
                    if text[end..]
                        .chars()
                        .next()
                        .is_none_or(|after| !is_word(after))
                    {
                        out.push_str(new);
                        index = end;
                        continue 'scan;
                    }
                }
            }
        }
        let character = text[index..].chars().next().unwrap_or_default();
        out.push(character);
        index += character.len_utf8().max(1);
    }
    out
}

pub(super) fn mentions_word(text: &str, word: &str) -> bool {
    replace_words(text, &[(word.to_string(), String::new())]).len() != text.len()
}

pub(super) const QUOTES: [char; 3] = ['"', '\'', '`'];

/// Remplace une chaîne littérale exacte (`"ventes/exporter"`, `'…'`, `` `…` ``) : c’est ainsi que le code appelle une
/// fonction par `functions.call(…)`.
pub(super) fn replace_literals(text: &str, renames: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (old, new) in renames {
        for quote in QUOTES {
            out = out.replace(
                &format!("{quote}{old}{quote}"),
                &format!("{quote}{new}{quote}"),
            );
        }
    }
    out
}

pub(super) fn mentions_literal(text: &str, value: &str) -> bool {
    QUOTES
        .iter()
        .any(|quote| text.contains(&format!("{quote}{value}{quote}")))
}

pub(super) fn is_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|extension| extension.to_str()),
        Some("ts" | "tsx" | "js" | "jsx" | "sql")
    )
}

/// Le code d’un fichier ; absent (page agent sans TSX), vide. Illisible : une erreur, jamais un fichier vide qui serait
/// réécrit ou analysé comme tel.
pub(super) fn read_source(path: &Path) -> AppResult<String> {
    Ok(crate::kernel::best_effort::read_if_exists(path)?.unwrap_or_default())
}

/// Réécrit un fichier source du module s’il change.
pub(super) fn rewrite_file(path: &Path, rewrite: impl Fn(&str) -> String) -> AppResult<()> {
    let Some(text) = files::source(path) else {
        return Ok(());
    };
    let next = rewrite(&text);
    if next != text {
        files::write(path, &next)?;
    }
    Ok(())
}

pub(super) fn migrations_of(dir: &Path) -> Vec<String> {
    let mut files: Vec<String> = crate::space::adapters::space_db_store::file_names(&dir.join("migrations"))
        .unwrap_or_default()
        .into_iter()
        .filter(|name| name.ends_with(".sql"))
        .collect();
    files.sort();
    files
}

/// Numéro de la prochaine migration d’un module : un de plus que le plus grand numéro en tête de ses fichiers.
pub(super) fn next_migration(dir: &Path) -> u32 {
    migrations_of(dir)
        .iter()
        .filter_map(|name| {
            name.split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|digits| digits.parse::<u32>().ok())
        })
        .max()
        .unwrap_or(0)
        + 1
}

/// `0003_taches.sql` → `taches.sql` : le nom sans son numéro.
pub(super) fn without_number(name: &str) -> &str {
    let trimmed = name.trim_start_matches(|c: char| c.is_ascii_digit());
    trimmed
        .strip_prefix('_')
        .unwrap_or(if trimmed.is_empty() { name } else { trimmed })
}

// ---------------------------------------------------------------------------------------------------------------
// Références entre modules (manifestes et navigation de l’espace)
// ---------------------------------------------------------------------------------------------------------------

/// Applique `rename` aux références qualifiées (`module/x`) d’un manifeste : emplacements et `uses.functions`.
pub(super) fn rewrite_manifest(
    manifest: &mut ModuleManifest,
    rename: &dyn Fn(&str) -> Option<String>,
) -> bool {
    let mut changed = false;
    let mut swap = |value: &mut String| {
        if let Some(next) = rename(value) {
            *value = next;
            changed = true;
        }
    };
    for page in &mut manifest.pages {
        match &mut page.placement {
            Placement::Tab { section } => swap(section),
            Placement::Panel { page, .. } => swap(page),
            Placement::Settings | Placement::Conversation => {}
        }
        page.uses.functions.iter_mut().for_each(&mut swap);
        if let Some(agent) = &mut page.agent {
            agent.functions.iter_mut().for_each(|offered| swap(offered.name_mut()));
        }
    }
    for function in &mut manifest.functions {
        function.uses.functions.iter_mut().for_each(&mut swap);
    }
    changed
}

/// Le manifeste vise-t-il une référence que `rename` déplacerait ?
pub(super) fn references(manifest: &ModuleManifest, rename: &dyn Fn(&str) -> Option<String>) -> bool {
    let mut copy = manifest.clone();
    rewrite_manifest(&mut copy, rename)
}

/// Navigation réorganisée par l’utilisateur (`alfred.json`) et liaisons de clients.
pub(super) fn rewrite_layout(
    space: &Space,
    rename: &dyn Fn(&str) -> Option<String>,
    bindings: &dyn Fn(&str) -> Vec<String>,
    keep_bindings: bool,
) -> AppResult<()> {
    let mut manifest = space.manifest()?;
    let map = |value: &str| rename(value).unwrap_or_else(|| value.to_string());
    let layout = &mut manifest.layout;
    layout.sections = layout.sections.iter().map(|id| map(id)).collect();
    layout.settings = layout.settings.iter().map(|id| map(id)).collect();
    layout.tabs = std::mem::take(&mut layout.tabs)
        .into_iter()
        .map(|(section, pages)| (map(&section), pages.iter().map(|page| map(page)).collect()))
        .collect();
    layout.overrides = std::mem::take(&mut layout.overrides)
        .into_iter()
        .map(|(key, mut value)| {
            let key = match key.split_once(':') {
                Some((kind, reference)) => format!("{kind}:{}", map(reference)),
                None => key,
            };
            match &mut value.placement {
                Some(Placement::Tab { section }) => *section = map(section),
                Some(Placement::Panel { page, .. }) => *page = map(page),
                _ => {}
            }
            (key, value)
        })
        .collect();
    crate::space::menu::rewrite(&mut manifest, &map);
    let mut next = BTreeMap::new();
    for (need, client) in &manifest.bindings {
        let targets = bindings(need);
        if targets.is_empty() || keep_bindings {
            next.insert(need.clone(), client.clone());
        }
        for target in targets {
            next.entry(target).or_insert_with(|| client.clone());
        }
    }
    manifest.bindings = next;
    space.write_manifest(&manifest)
}

/// Accords mémorisés (hors de l’espace) : ceux d’une page ou d’une fonction suivent leur nouveau module. `rename`
/// reçoit une clé (`page:module/page`, `function:module/*`, `function:module/fonction`) et dit sa nouvelle valeur et
/// si l’ancienne reste valable.
pub(super) fn carry_grants(
    state: &AppState,
    space: &Space,
    rename: &dyn Fn(&str) -> Option<(String, bool)>,
) -> AppResult<()> {
    let key = space.root.to_string_lossy().to_string();
    let db = state
        .app_db()?;
    let rows = store::grants(&db, &key)?;
    for (subject, resource, granted_at) in rows {
        let next_subject = rename(&subject);
        let next_resource = rename(&resource);
        if next_subject.is_none() && next_resource.is_none() {
            continue;
        }
        let keep = next_subject.as_ref().is_none_or(|(_, keep)| *keep)
            && next_resource.as_ref().is_none_or(|(_, keep)| *keep);
        let new_subject = next_subject
            .map(|(value, _)| value)
            .unwrap_or_else(|| subject.clone());
        let new_resource = next_resource
            .map(|(value, _)| value)
            .unwrap_or_else(|| resource.clone());
        store::add_grant(&db, &key, &new_subject, &new_resource, &granted_at)?;
        if !keep {
            store::remove_grant(&db, &key, &subject, &resource)?;
        }
    }
    Ok(())
}

pub(super) fn qualified_rename(from: &str, to: &str) -> impl Fn(&str) -> Option<String> {
    let from = format!("{from}/");
    let to = format!("{to}/");
    move |value: &str| value.strip_prefix(&from).map(|rest| format!("{to}{rest}"))
}

pub(super) fn table_renames(tables: &[String], from: &str, to: &str) -> Vec<(String, String)> {
    let (from, to) = (table_prefix(from), table_prefix(to));
    tables
        .iter()
        .map(|table| (table.clone(), format!("{to}{}", &table[from.len()..])))
        .collect()
}

/// Un nouveau nom de table ne doit ni exister déjà ni tomber sous le préfixe d’un module plus précis (une table
/// `suivi_notes_x` appartiendrait au module `suivi-notes`, pas à `suivi`).
pub(super) fn table_conflicts(
    db: &store::Db,
    space: &Space,
    owner: &str,
    renames: &[(String, String)],
    ignored: &[&str],
) -> AppResult<Vec<String>> {
    let existing = store::lowercase_names(db)?;
    let own = table_prefix(owner);
    let longer: Vec<String> = space
        .module_ids()
        .iter()
        .filter(|id| id.as_str() != owner && !ignored.contains(&id.as_str()))
        .map(|id| table_prefix(id))
        .filter(|prefix| prefix.len() > own.len() && prefix.starts_with(&own))
        .collect();
    let mut problems = Vec::new();
    for (_, new) in renames {
        if existing.contains(&new.to_lowercase()) {
            problems.push(format!("La table « {new} » existe déjà."));
        } else if let Some(prefix) = longer
            .iter()
            .find(|prefix| new.starts_with(prefix.as_str()))
        {
            problems.push(format!("La table « {new} » appartiendrait au module dont les tables commencent par « {prefix} »."));
        }
    }
    Ok(problems)
}
