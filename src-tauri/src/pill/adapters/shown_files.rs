//! Les fichiers que la pastille montre, lit et envoie.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::kernel::error::AppResult;

pub(in crate::pill) struct Facts {
    pub folder: bool,
    pub len: u64,
    /// Dernière écriture, en millisecondes ; 0 : inconnue.
    pub stamp: u128,
}

pub(in crate::pill) fn facts(path: &Path) -> std::io::Result<Facts> {
    let metadata = std::fs::metadata(path)?;
    let stamp = metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| time.as_millis());
    Ok(Facts { folder: metadata.is_dir(), len: metadata.len(), stamp })
}

/// Un fichier ou un dossier est là.
pub(in crate::pill) fn present(path: &Path) -> bool {
    path.exists()
}

pub(in crate::pill) fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::pill) fn bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Le texte en UTF-8, sinon une erreur.
pub(in crate::pill) fn utf8(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

/// Les huit premiers octets : ils disent le format.
pub(in crate::pill) fn signature(path: &Path) -> Option<[u8; 8]> {
    let mut start = [0u8; 8];
    File::open(path).and_then(|mut file| file.read_exact(&mut start)).ok().map(|()| start)
}

/// Un fichier ouvert, à donner en entier ou par morceaux.
pub(in crate::pill) struct Opened {
    file: File,
    pub size: u64,
}

pub(in crate::pill) fn open(path: &Path) -> std::io::Result<Opened> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    Ok(Opened { file, size })
}

impl Opened {
    pub fn whole(mut self) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(self.size as usize);
        self.file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Du premier au dernier octet, compris.
    pub fn part(mut self, start: u64, end: u64) -> std::io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::with_capacity((end - start + 1) as usize);
        self.file.take(end - start + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// Écrit le corps d’un envoi, avec son dossier.
pub(in crate::pill) fn write_body(file: &Path, body: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, body)
}

pub(in crate::pill) fn forget(file: &Path) {
    drop(std::fs::remove_file(file));
}

pub(in crate::pill) fn open_with_system(path: &Path) -> AppResult<()> {
    crate::platform::host_open::open_with_system(path, false)
}

/// Le montre dans le Finder ou l’Explorateur.
pub(in crate::pill) fn reveal(path: &Path) -> AppResult<()> {
    crate::platform::host_open::open_with_system(path, true)
}
