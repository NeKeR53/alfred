//! Ce que le disque dit des dossiers : un dossier existe, contient un skill, a des sous-dossiers.

use std::path::{Path, PathBuf};

/// Dossier temporaire du poste.
pub(in crate::agents) fn temp() -> PathBuf {
    std::env::temp_dir()
}

/// Crée ce dossier et ses parents.
pub(in crate::agents) async fn create(dir: &Path) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dir).await
}

/// La même chose, sur le fil appelant.
pub(in crate::agents) fn create_now(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

pub(in crate::agents) fn is_folder(path: impl AsRef<Path>) -> bool {
    path.as_ref().is_dir()
}

/// Le chemin tel quel s’il existe ; sinon, fichier à créer, le vrai chemin de son dossier suivi de son nom.
pub(in crate::agents) fn real_of_new(path: &Path) -> PathBuf {
    match (path.exists(), path.parent(), path.file_name()) {
        (false, Some(parent), Some(name)) => super::programs::real(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// Vrai chemin d’un fichier, même à créer : celui du premier dossier qui existe au-dessus, puis le reste.
pub(in crate::agents) fn real_of_any(path: &Path) -> PathBuf {
    if path.exists() {
        return super::programs::real(path);
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real_of_any(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// Le dossier que nomme cette variable d’environnement.
pub(in crate::agents) fn named_by(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from)
}

/// Ce dossier a un `SKILL.md`.
pub(in crate::agents) fn holds_skill(dir: &Path) -> bool {
    dir.join("SKILL.md").is_file()
}

/// Texte du `SKILL.md` de ce dossier ; vide s’il est absent ou illisible.
pub(in crate::agents) fn skill_head(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default()
}

/// Sous-dossiers non cachés, triés ; `None` si le dossier ne se lit pas.
pub(in crate::agents) fn visible_folders(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut children: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|child| child.is_dir())
        .collect();
    children.sort();
    Some(children)
}

/// Dossiers de skills sous `root`, sur `depth` niveaux.
pub(in crate::agents) fn skills_under(root: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for dir in entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()) {
        if holds_skill(&dir) {
            found.push(dir);
        } else if depth > 1 {
            skills_under(&dir, depth - 1, found);
        }
    }
}
