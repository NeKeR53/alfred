//! Les paquets du verrou d’APM.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::{Space, valid_id};
use crate::skills::adapters::apm_files;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use super::manifest::{manifest_refs, text};
use super::places::project_dir;
use super::versions::semver;

/// Un paquet du verrou d’APM.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    /// Clé du paquet pour APM (`owner/repo`, ou `owner/repo/<sous-dossier>`).
    pub key: String,
    pub commit: String,
    /// Marketplace et plugin d’origine, si le paquet en vient.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marketplace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// Skills posés par ce paquet.
    pub skills: Vec<String>,
    /// Version sémantique résolue sur un tag (`1.2.0`), si le paquet en a ; sinon il suit une branche.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Référence demandée dans `apm.yml` : une plage (`^1.2.0`), un tag exact (`v1.2.0`), ou rien (branche).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Tag qui a donné la version (`v1.2.0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Référence écrite au verrou : la plage qui a choisi la version, sinon le tag exact.
    #[serde(skip)]
    pub locked: Option<String>,
    /// Empreinte de chaque fichier posé (chemin relatif au projet → `sha256:…`).
    #[serde(skip)]
    pub hashes: BTreeMap<String, String>,
}

/// Paquets du verrou d’un projet APM (vide sans verrou).
pub fn packages(dir: &Path) -> AppResult<Vec<Package>> {
    let Ok(source) = apm_files::text(&dir.join("apm.lock.yaml")) else { return Ok(Vec::new()) };
    let lock: serde_yaml_ng::Value = serde_yaml_ng::from_str(&source)
        .map_err(|error| AppError::new(format!("Verrou d’APM illisible (apm.lock.yaml) : {error}")))?;
    let mut found = Vec::new();
    for dependency in lock.get("dependencies").and_then(|value| value.as_sequence()).into_iter().flatten() {
        let Some(repo) = text(dependency, "repo_url") else { continue };
        let key = match text(dependency, "virtual_path") {
            Some(path) if !path.is_empty() => format!("{repo}/{path}"),
            _ => repo,
        };
        let files: Vec<String> = dependency
            .get("deployed_files")
            .and_then(|value| value.as_sequence())
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_str().map(str::to_string))
            .collect();
        let skills: BTreeSet<String> = files
            .iter()
            .filter_map(|file| file.strip_prefix(".agents/skills/"))
            .filter_map(|rest| rest.split('/').next())
            .filter(|name| valid_id(name))
            .map(str::to_string)
            .collect();
        let hashes = dependency
            .get("deployed_file_hashes")
            .and_then(|value| value.as_mapping())
            .into_iter()
            .flatten()
            .filter_map(|(path, hash)| Some((path.as_str()?.to_string(), hash.as_str()?.to_string())))
            .collect();
        let locked = text(dependency, "constraint").or_else(|| text(dependency, "resolved_ref")).filter(|text| !text.is_empty());
        found.push(Package {
            key,
            commit: text(dependency, "resolved_commit").unwrap_or_default(),
            marketplace: text(dependency, "discovered_via"),
            plugin: text(dependency, "marketplace_plugin_name"),
            skills: skills.into_iter().collect(),
            // `version` du verrou n’est la version du tag que pour une plage (`constraint`) ; sinon c’est celle
            // qu’écrit le paquet dans son propre `apm.yml` (vérifié avec APM 0.40.1). La version vient donc du tag.
            version: tag_of(dependency).as_deref().and_then(semver).map(|[major, minor, patch]| format!("{major}.{minor}.{patch}")),
            reference: locked.clone(),
            locked,
            tag: tag_of(dependency),
            hashes,
        });
    }
    // La référence suivie est celle d’apm.yml : une plage réécrite (changement de politique) n’arrive au verrou
    // qu’à la prochaine installation.
    let wanted = manifest_refs(&dir.join("apm.yml"));
    for package in &mut found {
        if let Some(reference) = wanted.get(&package.key) {
            package.reference = reference.clone();
        }
    }
    Ok(found)
}

/// Tag installé : celui qu’a choisi une plage (`resolved_tag`), ou la référence demandée si c’est un tag de version
/// (`v1.2.0`) ; une branche ou un commit n’en est pas un.
pub(super) fn tag_of(dependency: &serde_yaml_ng::Value) -> Option<String> {
    text(dependency, "resolved_tag")
        .filter(|tag| !tag.is_empty())
        .or_else(|| text(dependency, "resolved_ref").filter(|reference| semver(reference).is_some()))
}

/// Paquet qui a posé ce skill.
pub fn package_of(space: &Space, name: &str) -> Option<Package> {
    packages(&project_dir(space)).ok()?.into_iter().find(|package| package.skills.iter().any(|skill| skill == name))
}
