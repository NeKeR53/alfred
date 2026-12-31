//! Ouvrir le dossier de travail d’une conversation dans l’éditeur choisi ou dans l’explorateur, sans rien décider.

use std::path::Path;

use crate::platform::editor_command::text_editor_command;

/// Lance l’éditeur dans le dossier. Erreur dehors : la commande n’est pas acceptable ; dedans : il n’a pas démarré.
pub(in crate::agents) fn editor(command: &str, directory: &Path) -> Result<std::io::Result<()>, String> {
    let mut editor = text_editor_command(command, directory)?;
    editor.current_dir(directory);
    Ok(editor.spawn().map(|_| ()))
}

pub(in crate::agents) fn explorer(directory: &Path) -> Result<(), String> {
    crate::platform::host_open::path(directory).map(|_| ())
}
