//! Le disque autour de la base : ce qu’elle pèse, la place qui reste, le dossier temporaire.

use std::path::{Path, PathBuf};

pub(in crate::meetings) fn exists(path: &Path) -> bool {
    path.exists()
}

pub(in crate::meetings) fn size(path: &Path) -> std::io::Result<u64> {
    Ok(std::fs::metadata(path)?.len())
}

pub(in crate::meetings) fn temporary_folder() -> PathBuf {
    std::env::temp_dir()
}

/// Place libre pour Alfred sur le disque de ce dossier, en octets.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // Les largeurs de `statvfs` changent d’un système à l’autre.
pub(in crate::meetings) fn free(folder: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let folder = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
    let mut told = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY : chemin terminé par un zéro, et place réservée pour la réponse, lue seulement en cas de réussite.
    if unsafe { libc::statvfs(folder.as_ptr(), told.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let told = unsafe { told.assume_init() };
    Ok(told.f_bavail as u64 * told.f_frsize as u64)
}

#[cfg(windows)]
pub(in crate::meetings) fn free(folder: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    let folder: Vec<u16> = folder.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY : chemin terminé par un zéro ; les deux réponses inutiles sont facultatives.
    let told = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(folder.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    };
    if told == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(free)
}
