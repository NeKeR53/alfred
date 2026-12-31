//! Une empreinte de voix effacée quitte aussi le fichier de la base, pas seulement sa colonne.
//!
//! SQLite ne rend pas les octets d’une valeur effacée. Quand une table grandit, il déplace des lignes d’une page à
//! l’autre et laisse l’ancienne copie dans la place libre ; `secure_delete` ne voit pas ces copies. Seul `VACUUM` réécrit
//! le fichier avec ce qui existe, et rien d’autre.
//!
//! Chaque effacement (fin d’une réunion, voix oubliée, réunion supprimée, réunions d’avant) pose une marque dans la même
//! écriture ([`mark`]). Le démarrage suivant nettoie la base sur place, avant qu’Alfred l’ouvre ([`at_start`]) : `VACUUM`
//! tient le verrou d’écriture jusqu’au bout, et personne n’écrit encore. La fenêtre n’attend pas (`lib.rs`). Coupure,
//! disque plein, base prise par un autre programme : la base reste telle quelle, la marque aussi, et le démarrage d’après
//! recommence. Rien n’est dit fait avant la fin.
//!
//! La base n’est jamais remplacée par un autre fichier : un programme qui l’ouvrirait à ce moment garderait l’ancien
//! fichier avec le journal du neuf, et l’abîmerait.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde_json::{json, Value};

use super::adapters::scrub_store;
use crate::kernel::app_db::{get_setting, now, set_setting};
use crate::kernel::error::{AppError, AppResult};

const TO_CLEAN: &str = "meetings.printsToClean";
/// Posé quand les empreintes des réunions d’avant ont quitté la base et son fichier.
pub const OLD_DONE: &str = "meetings.oldPrintsErased";
/// Attente d’un autre programme qui tient la base : Alfred ne s’ouvre pas plus tard pour lui.
const PATIENCE: Duration = Duration::from_secs(1);
/// Place à laisser au poste pendant le nettoyage.
const SPARE: u64 = 64_000_000;

/// Le fichier est à nettoyer au prochain démarrage. S’écrit avec l’effacement, dans la même transaction.
pub fn mark(db: &Connection) -> AppResult<()> {
    set_setting(db, TO_CLEAN, &json!(true))
}

/// Un effacement attend-il son nettoyage ? Une base absente, neuve ou abîmée : non, `assembly::open_database` s’en occupe.
pub fn needed(path: &Path) -> bool {
    path.exists() && scrub_store::open(path, PATIENCE).is_ok_and(|db| matches!(get_setting(&db, TO_CLEAN), Ok(Some(_))))
}

/// Nettoie la base, avant qu’Alfred l’ouvre. Rend `true` si c’est fait. Bloquant : hors du fil principal.
pub fn at_start(path: &Path) -> bool {
    let start = Instant::now();
    match clean(path) {
        Ok(true) => {
            log::info!("Voix effacées : le fichier de la base est nettoyé, en {} ms", start.elapsed().as_millis());
            true
        }
        Ok(false) => {
            log::warn!("Voix effacées : un autre programme tient la base, Alfred nettoiera son fichier au prochain démarrage");
            false
        }
        Err(error) => {
            log::warn!("Voix effacées : le fichier de la base n’est pas nettoyé, Alfred réessaiera au prochain démarrage ({})", error.message);
            false
        }
    }
}

/// Place libre pour Alfred sur le disque de ce dossier, en octets.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // Les largeurs de `statvfs` changent d’un système à l’autre.
fn free(folder: &Path) -> std::io::Result<u64> {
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
fn free(folder: &Path) -> std::io::Result<u64> {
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

fn clean(path: &Path) -> AppResult<bool> {
    // Le journal reçoit toute la base, et le dossier temporaire aussi. Un disque rempli en route empêcherait Alfred de
    // s’ouvrir juste après : sans la place, rien ne commence.
    let size = std::fs::metadata(path)?.len();
    for (folder, copies) in [(path.parent().unwrap_or(path), 2), (std::env::temp_dir().as_path(), 1)] {
        if free(folder)? < size * copies + SPARE {
            return Err(AppError::new("Il n’y a pas assez de place sur le disque."));
        }
    }
    let db = scrub_store::open(path, PATIENCE)?;
    if !scrub_store::rewrite(&db)? {
        return Ok(false);
    }
    let tx = db.unchecked_transaction()?;
    set_setting(&tx, TO_CLEAN, &Value::Null)?;
    let old_left = scrub_store::old_prints_left(&tx)?;
    if !old_left && get_setting(&tx, OLD_DONE)?.is_none() {
        set_setting(&tx, OLD_DONE, &json!(now()))?;
    }
    tx.commit()?;
    Ok(true)
}
