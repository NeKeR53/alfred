//! Les fichiers d’un script : le code que l’agent donne à lancer, et la fonction qu’Alfred en garde.

use std::path::Path;

pub(in crate::skills) fn text(file: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(file)
}

pub(in crate::skills) fn bytes(file: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(file)
}

pub(in crate::skills) fn write(file: &Path, content: impl AsRef<[u8]>) -> std::io::Result<()> {
    std::fs::write(file, content)
}
