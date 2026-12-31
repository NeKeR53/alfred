//! Ce que le disque répond d’un dossier. Peut ne pas répondre : l’appelant borne l’attente (`reach`).

use std::path::{Path, PathBuf};

use crate::kernel::reach::Answer;

pub(in crate::kernel) fn real_prefix(path: &Path) -> PathBuf {
    let mut existing = path;
    while std::fs::symlink_metadata(existing).is_err() {
        match existing.parent() {
            Some(parent) => existing = parent,
            None => break,
        }
    }
    existing.canonicalize().unwrap_or_else(|_| existing.to_path_buf())
}

/// Ce qui surveille un dossier ; le lâcher arrête la surveillance.
pub type Watcher = notify::RecommendedWatcher;

pub(in crate::kernel) fn probe(path: &Path) -> Answer {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return Answer::Refused,
        Err(_) => return Answer::Absent,
    };
    // Un lecteur monté par certains logiciels se lit sans savoir dire son vrai chemin.
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let read = !metadata.is_dir() || std::fs::read_dir(path).is_ok();
    Answer::Found { real, dir: metadata.is_dir(), read, write: writes(path) }
}

/// Le système laisse-t-il Alfred, donc ses agents, écrire dans ce dossier ?
#[cfg(unix)]
fn writes(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY : chaîne terminée par un zéro, lue seulement.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// Windows ne le dit pas sans écrire : le harnais l’apprendra en écrivant.
#[cfg(not(unix))]
fn writes(_path: &Path) -> bool {
    true
}

/// La lettre (`Z:`) d’un lecteur réseau.
#[cfg(windows)]
pub(in crate::kernel) fn remote_drive(drive: &str) -> bool {
    let root: Vec<u16> = format!("{drive}\\").encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY : chaîne terminée par un zéro, lue seulement.
    let kind = unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) };
    // DRIVE_REMOTE (4) : windows-sys ne l’exporte pas dans `Storage::FileSystem`.
    kind == 4
}
