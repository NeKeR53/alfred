//! Ce que la saisie lit sur le disque : un parcours du dossier de travail, les fichiers de commandes et de skills.

use std::path::{Path, PathBuf};

/// Une entrée rencontrée, hors liens symboliques.
pub(in crate::agents) struct Found {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
}

/// Ce que le parcours fait après une entrée.
pub(in crate::agents) enum Step {
    Pass,
    /// Ce dossier sera lu à son tour.
    Enter,
    Stop,
}

/// Parcourt `root`, et les dossiers que `visit` demande à lire. `visit` voit chaque entrée ; un lien symbolique ou une
/// entrée illisible y passe vide. `false` : `root` ne se lit pas.
pub(in crate::agents) fn walk(root: &Path, mut visit: impl FnMut(Option<&Found>) -> Step) -> bool {
    let mut pending = vec![(root.to_path_buf(), 0)];
    while let Some((directory, depth)) = pending.pop() {
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) if directory == root => return false,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let found = entry.file_type().ok().filter(|kind| !kind.is_symlink()).map(|kind| Found {
                path: entry.path(),
                name: entry.file_name().to_string_lossy().into_owned(),
                is_dir: kind.is_dir(),
                depth,
            });
            match visit(found.as_ref()) {
                Step::Pass => {}
                Step::Enter => pending.extend(found.map(|found| (found.path, depth + 1))),
                Step::Stop => return true,
            }
        }
    }
    true
}

/// Vrai chemin du dossier ; `None` s’il n’est pas accessible.
pub(in crate::agents) fn resolved_folder(root: &Path) -> Option<PathBuf> {
    root.canonicalize().ok()
}

/// Les `max` premières entrées d’un dossier de commandes ou de skills ; vide s’il ne se lit pas.
pub(in crate::agents) fn listed(root: &Path, max: usize) -> Vec<PathBuf> {
    std::fs::read_dir(root).into_iter().flatten().flatten().take(max).map(|entry| entry.path()).collect()
}

pub(in crate::agents) fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Texte d’un fichier Markdown ; `None` s’il ne se lit pas.
pub(in crate::agents) fn markdown(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}
