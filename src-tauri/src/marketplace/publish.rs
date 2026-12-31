//! Publier un module sur une source.

use super::adapters::{clones, lock_store, module_files};
use std::path::Path;
use serde_json::Value;
use serde_json::json;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::marketplace::module_lock;
use crate::space::api as space_api;
use crate::space::api::ModuleManifest;
use crate::kernel::space as types;
use crate::kernel::space::Space;
use crate::kernel::space::MODULE_FILE;
use crate::kernel::state::AppState;
use super::catalog::{catalog_manifest, display_name, read_manifest_map};
use super::local_changes::{changed_files_since, changed_since_publication, locally_modified};
use super::placement::journal;
use super::publish_checks::{Problem, translated_problems, verify};
use super::sources::{Marketplace, clone_dir, find, fresh, load, same_url, sync_clone};
use super::versions::{format_version, notes_since, parse_version, release_changelog};

/// Ce qui part dans le marketplace pour une publication.
pub(super) struct Release<'a> {
    /// Dossier du module dans l’espace.
    pub(super) source: &'a Path,
    pub(super) id: &'a str,
    pub(super) name: &'a str,
    pub(super) version: [u64; 3],
    /// Manifeste publié : sans origine, à la nouvelle version.
    pub(super) manifest: &'a str,
    pub(super) notes: &'a str,
}

/// Écrit la publication dans le clone (déjà aligné sur le distant), la commite et la pousse. Si le distant a
/// avancé entre-temps, le clone est réaligné et la publication rejouée une fois par-dessus. Rend le commit et le
/// journal des versions publié. `before_push` n’existe que pour reproduire cette course dans les tests.
pub(super) fn publish_into_clone(clone: &Path, release: &Release<'_>, before_push: &mut dyn FnMut()) -> AppResult<(String, String)> {
    let version = format_version(release.version);
    for attempt in 0..2 {
        let target = clone.join(release.id);
        if let Ok(published) = catalog_manifest(clone, release.id) {
            if parse_version(&published.version).is_some_and(|published| release.version <= published) {
                return Err(AppError::new(format!(
                    "La version {version} n’est pas publiable : la source propose déjà la v{}. Choisir un numéro strictement supérieur.",
                    published.version
                )));
            }
        }
        // Sans historique local, la version part seule ; illisible, la publication s’arrête au lieu de le perdre.
        let local_history = module_files::changelog(release.source)?.unwrap_or_default();
        let changelog = release_changelog(module_files::changelog(&target).ok().flatten(), &local_history, &version, release.notes);
        module_files::remove(&target)?;
        module_files::copy(release.source, &target)?;
        module_files::write_manifest(&target, release.manifest)?;
        module_files::write_changelog(&target, &changelog)?;
        // Le skill est une dépendance : il ne part jamais avec le module. Une ancienne copie livrée est retirée.
        crate::skills::api::drop_bundle(&target)?;
        let commit = clones::commit(clone, &format!("Publication du module {} v{version}", release.name))?
            .ok_or_else(|| AppError::new("Rien à publier : la source contient déjà exactement ce contenu."))?;

        before_push();
        match clones::push(clone) {
            Ok(()) => return Ok((commit, changelog)),
            Err(error) if attempt == 0 && clones::remote_has_advanced(&error) => clones::fetch_and_align(clone)?,
            Err(error) if clones::remote_has_advanced(&error) => {
                return Err(AppError::with_detail(
                    "La source a reçu d’autres publications pendant l’envoi. Réessayer.",
                    json!({ "stderr": clones::output_of(&error) }),
                ))
            }
            Err(error) => return Err(clones::explain(error, "publication")),
        }
    }
    Err(AppError::new("La publication n’a pas abouti."))
}

pub(super) fn publish(state: &AppState, module_id: &str, marketplace_id: &str, version: &str, notes: &str) -> AppResult<Value> {
    let space = state.space()?;
    let manifest = space.module(module_id)?;
    let name = display_name(&manifest).to_string();
    if manifest.read_only() {
        return Err(AppError::new(format!(
            "Le module « {name} » est importé d’une source et en lecture seule : autoriser d’abord sa modification sur place (« Modifier sur place… » sur sa page), puis publier une version supérieure."
        )));
    }
    let wanted = parse_version(version)
        .ok_or_else(|| AppError::new(format!("Numéro de version invalide : « {version} ». Utiliser la forme 1.2.3.")))?;
    let version = format_version(wanted);
    let marketplace = find(state, marketplace_id)?;

    let source = space.module_dir(module_id);
    let mut local_map = read_manifest_map(&source)?;
    // Une dépendance sans version minimale part avec celle présente ici : qui importe le module reçoit une version
    // de la même majeure, celle avec laquelle il a été testé.
    let pinned_requires = pin_requirements(&space, &manifest);
    if let Some(requires) = &pinned_requires {
        local_map.insert("requires".to_string(), requires.clone());
    }
    let mut published = local_map.clone();
    // Ancien format : l’origine et les publications décrivent ce poste, pas le module ; elles ne se publient pas.
    published.remove("origin");
    published.remove("published");
    published.insert("id".to_string(), json!(module_id));
    published.insert("version".to_string(), json!(version));
    let mut published_manifest = serde_json::to_string_pretty(&Value::Object(published))?;
    published_manifest.push('\n');

    let problems = verify(state, &space, &manifest, &published_manifest, notes);
    if !problems.is_empty() {
        let count = problems.len();
        return Err(AppError::with_detail(
            // Deux messages et pas un « s » ajouté : chaque langue a sa règle du pluriel (`i18n`).
            if count > 1 {
                format!("Publication bloquée : {count} problèmes à corriger avant de partager ce module.")
            } else {
                "Publication bloquée : un problème à corriger avant de partager ce module.".to_string()
            },
            json!({ "problems": translated_problems(&problems) }),
        ));
    }

    let clone = clone_dir(state, &marketplace.id);
    fresh(state, &marketplace, crate::kernel::i18n::fr("Publication"))?;
    // Qui installe le module doit pouvoir installer ses dépendances depuis le même marketplace.
    let requires: Vec<space_api::Requirement> = match &pinned_requires {
        Some(requires) => serde_json::from_value(requires.clone()).unwrap_or_else(|_| manifest.requires.clone()),
        None => manifest.requires.clone(),
    };
    let missing: Vec<Problem> = requires
        .iter()
        .filter(|requirement| {
            requirement.module != module_id
                && !catalog_manifest(&clone, &requirement.module).is_ok_and(|found| requirement.accepts(&found.version))
        })
        .map(|requirement| Problem {
            file: MODULE_FILE.to_string(),
            line: None,
            column: None,
            message: crate::kernel::i18n::fr(format!(
                "Dépendance {} absente de la source « {} » (ou en version trop ancienne) : la publier d’abord.",
                requirement.describe(),
                marketplace.name
            )),
        })
        .collect();
    if !missing.is_empty() {
        let count = missing.len();
        return Err(AppError::with_detail(
            if count > 1 {
                format!("Publication bloquée : {count} dépendances à publier d’abord.")
            } else {
                "Publication bloquée : une dépendance à publier d’abord.".to_string()
            },
            json!({ "problems": translated_problems(&missing) }),
        ));
    }
    let release =
        Release { source: &source, id: module_id, name: &name, version: wanted, manifest: &published_manifest, notes };
    let (commit, changelog) = match publish_into_clone(&clone, &release, &mut || {}) {
        Ok(published) => published,
        Err(error) => {
            // Rien ne doit rester dans le clone d’une publication qui n’est pas partie.
            let _ = clones::align(&clone);
            return Err(error);
        }
    };

    // Le module local devient exactement ce qui est parti (manifeste à la nouvelle version, journal des versions) :
    // la prochaine publication proposera la suivante, et son empreinte dit s’il a changé depuis.
    module_files::write_manifest(&source, &published_manifest)?;
    module_files::write_changelog(&source, &changelog)?;
    let fingerprint = module_lock::dir_fingerprint(&source);
    let imported_here =
        manifest.origin.clone().filter(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url));
    module_lock::update(&space.root, |lock| {
        let entry = lock.modules.entry(module_id.to_string()).or_default();
        match imported_here {
            // Module importé, modifié sur place puis republié sur son marketplace : il en suit de nouveau la version
            // publiée, sans changement en attente, et redevient en lecture seule.
            Some(mut origin) => {
                origin.version = version.clone();
                origin.commit = commit.clone();
                origin.edited = false;
                origin.fingerprint = fingerprint.clone();
                entry.origin = Some(origin);
            }
            // L’espace de travail sait que ce module est le sien, publié.
            None => {
                entry.published.retain(|publication| !same_url(&publication.marketplace, &marketplace.url));
                entry.published.push(types::Publication {
                    marketplace: marketplace.url.clone(),
                    version: version.clone(),
                    commit: commit.clone(),
                    fingerprint: fingerprint.clone(),
                });
            }
        }
    })?;
    // Le seul commit d’Alfred dans l’espace : le fichier verrouillé, rien d’autre, pour que l’équipe sache quelle
    // version est publiée.
    let message = crate::kernel::i18n::fr(format!("Publication du module {name} v{version} sur {}", marketplace.name));
    lock_store::commit(&space.root, &message)?;
    journal(state, &space, module_id, &message);
    state.emit("space:changed", Value::Null);
    Ok(json!({ "version": version, "commit": commit }))
}

/// Modules développés dans l’espace de travail et publiés : sur quel marketplace, en quelle version, et s’ils ont
/// changé depuis.
pub(crate) fn publications(state: &AppState) -> AppResult<Value> {
    let Some(space) = state.try_space() else { return Ok(json!([])) };
    let marketplaces = load(state)?;
    let mut entries = Vec::new();
    for module_id in space.module_ids() {
        let Ok(manifest) = space.module(&module_id) else { continue };
        if manifest.read_only() {
            continue;
        }
        for publication in &manifest.published {
            let marketplace = marketplaces.iter().find(|candidate| same_url(&candidate.url, &publication.marketplace));
            entries.push(json!({
                "module": module_id,
                "marketplace": marketplace.map(|marketplace| marketplace.id.clone()),
                "marketplaceName": marketplace.map(|marketplace| marketplace.name.clone()),
                "source": publication.marketplace,
                "version": publication.version,
                "modified": changed_since_publication(&space, &module_id, publication),
            }));
        }
    }
    Ok(Value::Array(entries))
}

/// `requires` du manifeste où chaque dépendance sans version minimale reçoit celle présente dans l’espace de
/// travail ; `None` quand il n’y a rien à compléter.
pub(super) fn pin_requirements(space: &Space, manifest: &ModuleManifest) -> Option<Value> {
    let mut changed = false;
    let requires: Vec<space_api::Requirement> = manifest
        .requires
        .iter()
        .map(|requirement| {
            let mut requirement = requirement.clone();
            if requirement.min_version.as_deref().is_none_or(|min| min.trim().is_empty()) {
                if let Ok(local) = space.module(&requirement.module) {
                    if parse_version(&local.version).is_some() {
                        requirement.min_version = Some(local.version);
                        changed = true;
                    }
                }
            }
            requirement
        })
        .collect();
    if changed {
        serde_json::to_value(requires).ok()
    } else {
        None
    }
}

/// Ce qu’il faut savoir pour publier un module sur un marketplace : version proposée (la version locale pour une
/// première publication, sinon le correctif suivant la plus haute des versions locale et publiée), notes pré-remplies
/// avec les entrées de son `CHANGELOG.md` plus récentes que la version publiée, et fichiers changés depuis la
/// dernière publication (`null` si inconnus ou jamais publié).
pub(super) fn publish_info(state: &AppState, space: &Space, manifest: &ModuleManifest, marketplace: &Marketplace) -> Value {
    let clone = clone_dir(state, &marketplace.id);
    let module_id = manifest.id.as_str();
    let local = parse_version(&manifest.version);
    let published = catalog_manifest(&clone, module_id).ok().map(|published| published.version);
    let version = match published.as_deref().map(parse_version) {
        None => local.unwrap_or([0, 1, 0]),
        Some(published) => {
            let highest = local.max(published).unwrap_or([0, 1, 0]);
            [highest[0], highest[1], highest[2] + 1]
        }
    };
    // Dernière publication d’ici sur ce marketplace : celle du module développé ici, ou l’origine d’un module importé
    // de ce marketplace et modifié sur place.
    let last = manifest
        .published
        .iter()
        .find(|publication| same_url(&publication.marketplace, &marketplace.url))
        .map(|publication| (publication.commit.clone(), changed_since_publication(space, module_id, publication)))
        .or_else(|| {
            manifest
                .origin
                .as_ref()
                .filter(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url))
                .map(|origin| (origin.commit.clone(), locally_modified(space, module_id, origin)))
        });
    let changed_files = last
        .as_ref()
        .and_then(|(commit, _)| changed_files_since(state, space, module_id, &marketplace.url, commit));
    let requires: Vec<&str> = manifest.requires.iter().map(|requirement| requirement.module.as_str()).collect();
    json!({
        "module": module_id,
        "name": display_name(manifest),
        "local": manifest.version,
        "published": published,
        "version": format_version(version),
        "notes": notes_since(&space.module_dir(module_id), published.as_deref()),
        "changedFiles": changed_files,
        "modified": last.as_ref().is_none_or(|(_, modified)| *modified),
        "publishedHere": last.is_some(),
        "requires": requires,
    })
}

pub(super) fn suggest_version(state: &AppState, module_id: &str, marketplace_id: &str, fresh: bool) -> AppResult<Value> {
    let space = state.space()?;
    let manifest = space.module(module_id)?;
    let marketplace = find(state, marketplace_id)?;
    if fresh {
        // Sans réseau, la proposition repose sur le dernier état connu ; la publication revérifiera.
        let _ = sync_clone(&clone_dir(state, &marketplace.id), &marketplace.url);
    }
    Ok(publish_info(state, &space, &manifest, &marketplace))
}
