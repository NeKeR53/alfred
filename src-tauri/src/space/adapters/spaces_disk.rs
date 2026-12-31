//! Les dossiers d’espace sur le disque.

use std::path::Path;

use crate::kernel::space::SPACE_FILE;

/// Les deux chemins désignent-ils le même dossier ?
pub(in crate::space) fn same_folder(left: &Path, right: &Path) -> bool {
    let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical(left) == canonical(right)
}

/// Le dossier porte-t-il un `alfred.json` ?
pub(in crate::space) fn holds_space(path: &Path) -> bool {
    path.join(SPACE_FILE).is_file()
}

pub(in crate::space) fn move_to_trash(path: &Path) -> Result<(), trash::Error> {
    trash::delete(path)
}
