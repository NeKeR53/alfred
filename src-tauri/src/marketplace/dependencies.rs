//! Les dépendances d’un module : quoi installer ou mettre à jour avec lui, et ce qu’une version casserait.

use std::path::Path;
use serde::Serialize;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::space::api::ModuleManifest;
use crate::kernel::space::Space;
use super::manifests::{catalog_manifest, display_name};
use super::sources::{Marketplace, same_url};
use super::versions::{is_newer, same_major};

/// Ce que l’installation ou la mise à jour d’un module fait d’une de ses dépendances.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct DependencyStep {
    pub(super) module: String,
    pub(super) name: String,
    /// `install` (absente : installée et masquée du menu) ou `update` (trop ancienne : mise à jour).
    pub(super) action: &'static str,
    pub(super) version: String,
}

/// Dépendances à installer ou à mettre à jour, depuis le même marketplace, avant `manifest` : les plus profondes
/// d’abord. Une dépendance déjà là est amenée à la dernière version du marketplace quand celle-ci reste dans sa
/// version majeure (mineure ou correctif) ; jamais au-delà, car une nouvelle majeure casserait ce qui en dépend.
/// L’erreur dit ce qui empêche l’opération (dépendance introuvable, d’une autre majeure, figée, locale…).
pub(super) fn dependency_plan(
    space: Option<&Space>,
    clone: &Path,
    marketplace: &Marketplace,
    manifest: &ModuleManifest,
) -> AppResult<Vec<DependencyStep>> {
    fn visit(
        space: Option<&Space>,
        clone: &Path,
        marketplace: &Marketplace,
        manifest: &ModuleManifest,
        path: &mut Vec<String>,
        steps: &mut Vec<DependencyStep>,
    ) -> AppResult<()> {
        path.push(manifest.id.clone());
        for requirement in &manifest.requires {
            let wanted = requirement.module.as_str();
            if path.iter().any(|id| id == wanted) {
                return Err(AppError::new(format!("Dépendances en boucle : {} → {wanted}.", path.join(" → "))));
            }
            if steps.iter().any(|step| step.module == wanted) {
                continue;
            }
            let who = display_name(manifest).to_string();
            let local = space.and_then(|space| space.module(wanted).ok());
            let available = catalog_manifest(clone, wanted).ok();
            let action = match &local {
                Some(local) => {
                    let from_here = local
                        .origin
                        .as_ref()
                        .is_some_and(|origin| !origin.detached && same_url(&origin.marketplace, &marketplace.url));
                    let pinned = local.origin.as_ref().is_some_and(|origin| origin.pinned);
                    let edited = local.origin.as_ref().is_some_and(|origin| origin.edited);
                    if requirement.accepts(&local.version) {
                        // Déjà compatible : mise à niveau seulement si elle reste dans la même majeure, sans casser
                        // un autre module de l’espace de travail ; sinon la dépendance reste telle quelle.
                        let refresh = available.as_ref().is_some_and(|available| {
                            from_here
                                && !pinned
                                && !edited
                                && is_newer(&available.version, &local.version)
                                && same_major(&available.version, &local.version)
                                && requirement.accepts(&available.version)
                                && breaking_dependents(space, wanted, &available.version, path).is_empty()
                        });
                        if !refresh {
                            continue;
                        }
                    } else {
                        if !from_here {
                            return Err(AppError::new(format!(
                                "« {who} » demande le module {}, mais celui de l’espace de travail est en v{} et ne vient pas de cette source : le mettre à jour d’abord.",
                                requirement.describe(),
                                local.version
                            )));
                        }
                        if edited {
                            return Err(AppError::new(format!(
                                "« {who} » demande le module {}, modifié sur place en v{} : le mettre à jour d’abord, depuis sa fiche, pour choisir le sort de ses changements.",
                                requirement.describe(),
                                local.version
                            )));
                        }
                        if pinned {
                            return Err(AppError::new(format!(
                                "« {who} » demande le module {}, figé en v{} : le libérer pour qu’il soit mis à jour.",
                                requirement.describe(),
                                local.version
                            )));
                        }
                    }
                    "update"
                }
                None => "install",
            };
            let available = available.ok_or_else(|| {
                AppError::new(format!(
                    "« {who} » dépend du module {}, que la source « {} » ne propose pas.",
                    requirement.describe(),
                    marketplace.name
                ))
            })?;
            if !requirement.accepts(&available.version) {
                return Err(AppError::new(format!(
                    "« {who} » dépend du module {}, mais la source « {} » propose la v{}.",
                    requirement.describe(),
                    marketplace.name,
                    available.version
                )));
            }
            if action == "update" {
                let broken = breaking_dependents(space, wanted, &available.version, path);
                if let Some(message) = broken_message(space, wanted, &available.version, &broken) {
                    return Err(AppError::new(message));
                }
            }
            visit(space, clone, marketplace, &available, path, steps)?;
            steps.push(DependencyStep {
                module: wanted.to_string(),
                name: display_name(&available).to_string(),
                action,
                version: available.version.clone(),
            });
        }
        path.pop();
        Ok(())
    }
    let mut steps = Vec::new();
    visit(space, clone, marketplace, manifest, &mut Vec::new(), &mut steps)?;
    Ok(steps)
}

/// Modules de l’espace de travail (hors `except`, ceux que l’opération remplace) dont la dépendance envers
/// `module` n’accepterait pas la version `version`.
pub(super) fn breaking_dependents(space: Option<&Space>, module: &str, version: &str, except: &[String]) -> Vec<ModuleManifest> {
    let Some(space) = space else { return Vec::new() };
    space
        .dependents(module)
        .into_iter()
        .filter(|id| !except.contains(id))
        .filter_map(|id| space.module(&id).ok())
        .filter(|dependent| {
            dependent.requires.iter().any(|requirement| requirement.module == module && !requirement.accepts(version))
        })
        .collect()
}

/// Pourquoi `module` ne passe pas en `version` : les modules qui demandent une autre version majeure.
pub(super) fn broken_message(space: Option<&Space>, module: &str, version: &str, broken: &[ModuleManifest]) -> Option<String> {
    if broken.is_empty() {
        return None;
    }
    let name = space
        .and_then(|space| space.module(module).ok())
        .map(|manifest| display_name(&manifest).to_string())
        .unwrap_or_else(|| module.to_string());
    let who: Vec<String> = broken
        .iter()
        .map(|dependent| {
            let wanted = dependent
                .requires
                .iter()
                .find(|requirement| requirement.module == module)
                .map(|requirement| requirement.describe())
                .unwrap_or_default();
            crate::kernel::i18n::fr(format!("« {} » demande {wanted}", display_name(dependent)))
        })
        .collect();
    Some(crate::kernel::i18n::fr(format!(
        "{name} v{version} est une nouvelle version majeure : {}. Mettre d’abord à jour {} vers une version qui accepte la v{version}.",
        who.join(", "),
        if broken.len() > 1 { crate::kernel::i18n::fr("ces modules") } else { crate::kernel::i18n::fr("ce module") }
    )))
}

pub(super) fn steps_summary(steps: &[DependencyStep]) -> String {
    if steps.is_empty() {
        return String::new();
    }
    let items: Vec<String> = steps.iter().map(|step| format!("{} v{}", step.name, step.version)).collect();
    crate::kernel::i18n::fr(format!(" (avec {})", items.join(", ")))
}
