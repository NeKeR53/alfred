//! `apm.yml`, le fichier du projet : le créer, lire et changer les références de ses paquets.

use crate::kernel::error::{AppError, AppResult};
use crate::skills::adapters::{apm_files, skill_dirs};
use std::collections::BTreeMap;
use std::path::Path;

/// `apm.yml` du projet, créé au premier usage : la cible `agent-skills` donne des dossiers de skills simples.
pub(super) fn ensure_project(dir: &Path) -> AppResult<()> {
    apm_files::folder(dir)?;
    let manifest = dir.join("apm.yml");
    if !skill_dirs::has_file(&manifest) {
        apm_files::write(&manifest, "name: alfred-skills\nversion: 0.0.0\ntargets:\n  - agent-skills\ndependencies:\n  apm: []\n")?;
    }
    Ok(())
}

pub(super) fn text(value: &serde_yaml_ng::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|value| value.as_str()).map(str::to_string)
}

/// Référence de chaque paquet dans `apm.yml` (`None` : la branche par défaut).
pub(super) fn manifest_refs(manifest: &Path) -> BTreeMap<String, Option<String>> {
    let Some(value) = apm_files::text(manifest).ok().and_then(|text| serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&text).ok())
    else {
        return BTreeMap::new();
    };
    value
        .get("dependencies")
        .and_then(|deps| deps.get("apm"))
        .and_then(|apm| apm.as_sequence())
        .into_iter()
        .flatten()
        .map(|entry| {
            let inline = entry.as_str().or_else(|| entry.get("git").and_then(|git| git.as_str())).and_then(|raw| raw.split_once('#')).map(|(_, reference)| reference.to_string());
            (entry_key(entry), inline.or_else(|| text(entry, "ref")).filter(|reference| !reference.is_empty()))
        })
        .collect()
}

/// Clé d’une entrée de `apm.yml` (sans sa référence) et l’entrée elle-même.
pub(super) fn entry_key(entry: &serde_yaml_ng::Value) -> String {
    let raw = entry.as_str().map(str::to_string).or_else(|| text(entry, "git")).unwrap_or_default();
    let bare = raw.split('#').next().unwrap_or_default().to_string();
    match text(entry, "path") {
        Some(path) if !path.is_empty() => format!("{bare}/{path}"),
        _ => bare,
    }
}

/// Change la référence d’un paquet dans `apm.yml` (`None` : plus de référence, la branche par défaut). Rien ne
/// change s’il n’y est pas.
pub(super) fn set_ref(manifest: &Path, key: &str, reference: Option<&str>) -> AppResult<bool> {
    let source = apm_files::text(manifest)?;
    let mut value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&source).map_err(|error| AppError::new(format!("apm.yml illisible : {error}")))?;
    let mut changed = false;
    if let Some(list) = value.get_mut("dependencies").and_then(|deps| deps.get_mut("apm")).and_then(|apm| apm.as_sequence_mut()) {
        for entry in list.iter_mut() {
            if entry_key(entry) != key {
                continue;
            }
            if let Some(raw) = entry.as_str().map(str::to_string) {
                let bare = raw.split('#').next().unwrap_or_default();
                *entry = serde_yaml_ng::Value::String(match reference {
                    Some(reference) => format!("{bare}#{reference}"),
                    None => bare.to_string(),
                });
            } else if let Some(map) = entry.as_mapping_mut() {
                if let Some(git) = map.get("git").and_then(|git| git.as_str()).map(str::to_string) {
                    map.insert("git".into(), git.split('#').next().unwrap_or_default().into());
                }
                match reference {
                    Some(reference) => map.insert("ref".into(), reference.into()),
                    None => map.remove("ref"),
                };
            }
            changed = true;
        }
    }
    if changed {
        apm_files::write(manifest, serde_yaml_ng::to_string(&value).map_err(|error| AppError::new(error.to_string()))?)?;
    }
    Ok(changed)
}

/// Retire un skill de la liste `skills` du paquet `key` dans `apm.yml`.
pub(super) fn drop_skill(manifest: &Path, key: &str, name: &str) -> AppResult<()> {
    let source = apm_files::text(manifest)?;
    let mut value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&source).map_err(|error| AppError::new(format!("apm.yml illisible : {error}")))?;
    let mut changed = false;
    if let Some(list) = value.get_mut("dependencies").and_then(|deps| deps.get_mut("apm")).and_then(|apm| apm.as_sequence_mut()) {
        for entry in list.iter_mut() {
            let entry_key = entry.as_str().map(str::to_string).or_else(|| text(entry, "git")).unwrap_or_default();
            let bare = entry_key.split('#').next().unwrap_or_default();
            if bare != key {
                continue;
            }
            if let Some(skills) = entry.get_mut("skills").and_then(|skills| skills.as_sequence_mut()) {
                let before = skills.len();
                skills.retain(|skill| skill.as_str() != Some(name));
                changed |= skills.len() != before;
            }
        }
    }
    if !changed {
        return Err(AppError::new(format!("« {name} » n’est pas nommé dans apm.yml : retirez le paquet « {key} » entier.")));
    }
    apm_files::write(manifest, serde_yaml_ng::to_string(&value).map_err(|error| AppError::new(error.to_string()))?)?;
    Ok(())
}
