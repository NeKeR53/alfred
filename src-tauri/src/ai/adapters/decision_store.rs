//! Les fichiers d’une décision apprise sur le disque.

use std::io::Write;
use std::path::Path;

pub(in crate::ai) fn make_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

pub(in crate::ai) fn write_if_missing(path: &Path, content: &str) -> std::io::Result<()> {
    if !path.exists() {
        std::fs::write(path, content)?;
    }
    Ok(())
}

/// Remplace le fichier d’un coup.
pub(in crate::ai) fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::kernel::adapters::atomic::write(path, bytes, false)
}

pub(in crate::ai) fn bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

pub(in crate::ai) fn text(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

pub(in crate::ai) fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

pub(in crate::ai) fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}
