//! Le fichier d’une capture d’écran.

use std::path::Path;

/// Le nom est déjà pris.
pub(in crate::desk) fn taken(path: &Path) -> bool {
    path.exists()
}

/// Le fichier est bien là.
pub(in crate::desk) fn written(path: &Path) -> bool {
    path.is_file()
}
