//! Écrire un fichier d’un seul geste : un fichier temporaire au nom unique, sur le disque, puis un renommage. Un arrêt au
//! milieu laisse l’ancien fichier entier, et un lecteur n’en voit jamais la moitié. Et renommer ou retirer un dossier
//! qu’un autre programme tient un instant.

use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

use crate::kernel::error::AppResult;

/// Écrit `bytes` à la place de `path`, dont le dossier existe. `private` : lisible du seul utilisateur.
pub fn write(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
    write_through(&path.with_file_name(temporary_name(&name)), path, bytes, private)
}

/// Nom d’un fichier temporaire de `name`. La surveillance des dossiers accordés le reconnaît et le tait.
pub fn temporary_name(name: &str) -> String {
    format!(".{name}.alfred-{}.tmp", uuid::Uuid::new_v4().simple())
}

/// [`write`], avec un fichier temporaire choisi par l’appelant, sur le même disque que `path`.
pub fn write_through(temporary: &Path, path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        let mut file = options.open(temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        retrying(held_by_windows, || std::fs::rename(temporary, path))
    })();
    if written.is_err() {
        crate::kernel::best_effort::remove_file(temporary);
    }
    written
}

/// Sous Windows, un antivirus ou un éditeur qui tient le fichier fait échouer un renommage un instant.
pub fn held_by_windows(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32))
}

/// Reprend `operation` une seconde au plus, tant que `transient` dit que son erreur passe.
pub fn retrying<T>(transient: impl Fn(&io::Error) -> bool, mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut attempt = 0;
    loop {
        match operation() {
            Err(error) if attempt < 10 && transient(&error) => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

/// Sous Windows, un antivirus, l’indexeur ou un éditeur qui tient encore un fichier fait échouer un renommage ou
/// une suppression pendant un instant (accès refusé, violation de partage, dossier « pas vide » en attente de
/// suppression) : l’opération est retentée quelques fois avant d’abandonner.
fn windows_transient(error: &std::io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 145))
}

pub(crate) fn rename_dir(from: &Path, to: &Path) -> AppResult<()> {
    Ok(retrying(windows_transient, || std::fs::rename(from, to))?)
}

/// [`remove_tree`] pour un nettoyage dont l’échec ne change pas le résultat : il est noté au journal.
pub(crate) fn remove_tree_or_log(path: &Path) {
    if let Err(error) = remove_tree(path) {
        log::warn!("dossier non supprimé ({}) : {}", path.display(), error.message);
    }
}

pub(crate) fn remove_tree(path: &Path) -> AppResult<()> {
    match retrying(windows_transient, || std::fs::remove_dir_all(path)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => {
            // Sous Windows, les objets git sont en lecture seule et résistent à la suppression ; ailleurs, un dossier
            // en lecture seule garde son contenu.
            make_writable(path);
            if std::fs::remove_dir_all(path).is_ok() {
                return Ok(());
            }
            Err(error.into())
        }
    }
}

fn make_writable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::symlink_metadata(path) {
            if metadata.is_dir() {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(metadata.permissions().mode() | 0o700));
            }
        }
    }
    let Ok(entries) = std::fs::read_dir(path) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            make_writable(&path);
        } else if cfg!(windows) {
            if let Ok(metadata) = std::fs::metadata(&path) {
                let mut permissions = metadata.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = std::fs::set_permissions(&path, permissions);
            }
        }
    }
}

/// Écrit un fichier en entier, par un fichier temporaire : une coupure ne laisse jamais un fichier à moitié écrit.
pub fn write_atomic(path: &Path, content: &str) -> crate::kernel::error::AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write(path, content.as_bytes(), false)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_whole_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        write(&path, b"un", true).unwrap();
        write(&path, b"deux", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"deux");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(write(dir.path(), b"x", false).is_err(), "un dossier ne se remplace pas");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
