//! Les manifestes d’un dépôt de modules : quels dossiers en portent un, comment les lire et les nommer.

use std::path::Path;

use serde_json::{Map, Value};

use super::adapters::module_files;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space as types;
use crate::space::api::ModuleManifest;

/// Manifeste brut d’un dossier de module. Les copies passent par lui plutôt que par `ModuleManifest` pour ne
/// perdre aucun champ qu’une version plus récente d’Alfred aurait ajouté.
pub(super) fn read_manifest_map(dir: &Path) -> AppResult<Map<String, Value>> {
    let text = module_files::manifest_text(dir)
        .map_err(|_| AppError::new("Le manifeste du module (module.json) est introuvable."))?;
    serde_json::from_str(&text)
        .map_err(|error| AppError::new(format!("Le manifeste du module (module.json) est illisible : {error}")))
}

pub(super) fn typed_manifest(map: &Map<String, Value>, id: &str) -> AppResult<ModuleManifest> {
    let mut manifest: ModuleManifest = serde_json::from_value(Value::Object(map.clone()))
        .map_err(|error| AppError::new(format!("Le manifeste du module « {id} » est illisible : {error}")))?;
    // Le dossier fait foi, comme dans l’espace.
    manifest.id = id.to_string();
    Ok(manifest)
}

pub(super) fn display_name(manifest: &ModuleManifest) -> &str {
    if manifest.name.trim().is_empty() {
        &manifest.id
    } else {
        manifest.name.trim()
    }
}

pub(super) fn check_module_id(id: &str) -> AppResult<()> {
    if types::valid_id(id) {
        Ok(())
    } else {
        Err(AppError::new(format!("Identifiant de module invalide : « {id} ».")))
    }
}

/// Modules proposés par un marketplace : chaque dossier de la racine du dépôt qui contient un `module.json`.
pub(super) fn catalog_ids(clone: &Path) -> Vec<String> {
    let mut ids: Vec<String> = module_files::with_manifest(clone).into_iter().filter(|id| types::valid_id(id)).collect();
    ids.sort();
    ids
}

pub(super) fn catalog_manifest(clone: &Path, id: &str) -> AppResult<ModuleManifest> {
    typed_manifest(&read_manifest_map(&clone.join(id))?, id)
}
