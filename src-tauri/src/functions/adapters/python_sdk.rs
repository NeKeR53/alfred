//! Le paquet Python `alfred`, posé sur le disque.

use std::path::Path;

/// Pourquoi le paquet n’est pas posé.
pub(in crate::functions) enum Failure {
    /// Un fichier du paquet sans dossier parent.
    NoParent,
    Disk(std::io::Error),
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::Disk(error)
    }
}

/// Écrit sous `folder` les fichiers qui n’y ont pas déjà ce contenu.
pub(in crate::functions) fn install(folder: &Path, package: &[(&str, &str)]) -> Result<(), Failure> {
    for (path, content) in package {
        let file = folder.join(path);
        if std::fs::read_to_string(&file).ok().as_deref() == Some(*content) {
            continue;
        }
        let parent = file.parent().ok_or(Failure::NoParent)?;
        std::fs::create_dir_all(parent)?;
        // Écrit à côté puis renommé : un autre processus ne lit jamais un fichier à moitié écrit.
        let partial = parent.join(format!(".{}.{}", std::process::id(), file.file_name().unwrap_or_default().to_string_lossy()));
        std::fs::write(&partial, content)?;
        std::fs::rename(&partial, &file)?;
    }
    Ok(())
}
