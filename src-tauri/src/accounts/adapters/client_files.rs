//! Les fichiers des clients, dans l’espace.

use serde::Serialize;

use crate::kernel::error::AppResult;
use crate::kernel::space::{client_path, clients_dir, Space};
use crate::platform::files::write_json;

pub(in crate::accounts) fn exists(space: &Space, id: &str) -> bool {
    client_path(space, id).is_file()
}

/// Le contenu du fichier d’un client ; `None` s’il n’existe pas.
pub(in crate::accounts) fn read(space: &Space, id: &str) -> AppResult<Option<String>> {
    let path = client_path(space, id);
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(std::fs::read_to_string(&path)?))
}

/// Les noms des fichiers de clients, sans leur extension.
pub(in crate::accounts) fn names(space: &Space) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(clients_dir(space)) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| name.strip_suffix(".json").map(str::to_string))
        .collect()
}

pub(in crate::accounts) fn save(space: &Space, id: &str, client: &impl Serialize) -> AppResult<()> {
    std::fs::create_dir_all(clients_dir(space))?;
    write_json(&client_path(space, id), client)
}

pub(in crate::accounts) fn remove(space: &Space, id: &str) -> AppResult<()> {
    std::fs::remove_file(client_path(space, id))?;
    Ok(())
}
