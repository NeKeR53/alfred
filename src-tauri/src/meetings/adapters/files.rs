//! Les fichiers d’une réunion sur ce poste : son dossier, le son gardé, les extraits de voix, l’export et le journal.

use std::io::Write as _;
use std::path::{Path, PathBuf};

pub(in crate::meetings) async fn create_meeting_folder(folder: PathBuf) -> std::io::Result<()> {
    tokio::fs::create_dir_all(folder).await
}

pub(in crate::meetings) fn has_folder(folder: &Path) -> bool {
    folder.exists()
}

/// À la corbeille du système : le son reste récupérable.
pub(in crate::meetings) fn trash_folder(folder: &Path) -> Result<(), trash::Error> {
    trash::delete(folder)
}

pub(in crate::meetings) fn has_any_sound(files: &[PathBuf]) -> bool {
    files.iter().any(|file| file.exists())
}

pub(in crate::meetings) fn remove_sound(file: &Path) {
    crate::kernel::adapters::best_effort::remove_file(file);
}

pub(in crate::meetings) fn remove_voice_clip(file: &Path) {
    crate::kernel::adapters::best_effort::remove_file(file);
}

pub(in crate::meetings) fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::meetings) fn write_export(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

pub(in crate::meetings) fn create_voices_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)
}

/// Écrit à côté puis renomme : l’ancien extrait reste entier tant que le neuf n’est pas écrit.
pub(in crate::meetings) fn replace_voice_clip(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("pcm.tmp");
    std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, path))
}

pub(in crate::meetings) fn read_voice_clip(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Ajoute une ligne au fichier, créé au besoin.
pub(in crate::meetings) fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut file| writeln!(file, "{line}"))
}
