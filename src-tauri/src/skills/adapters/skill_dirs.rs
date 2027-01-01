//! Les dossiers de skills sur le disque : les trouver, lire leurs fichiers, en importer un et le retirer.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::kernel::error::{AppError, AppResult};
use crate::skills::folders::SKILL_FILE;

/// Début d’un fichier texte : assez pour son en-tête YAML.
pub(in crate::skills) fn head(path: &Path, limit: u64) -> Option<String> {
    let mut text = Vec::new();
    fs::File::open(path).ok()?.take(limit).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// `SKILL.md` d’un dossier, s’il est un vrai fichier (pas un lien symbolique).
pub(in crate::skills) fn own_card(dir: &Path) -> Option<PathBuf> {
    let file = dir.join(SKILL_FILE);
    fs::symlink_metadata(&file).ok()?.is_file().then_some(file)
}

/// Le dossier a un `SKILL.md`, liens suivis.
pub(in crate::skills) fn has_card(dir: &Path) -> bool {
    dir.join(SKILL_FILE).is_file()
}

/// Le texte du `SKILL.md` d’un dossier.
pub(in crate::skills) fn card(dir: &Path) -> std::io::Result<String> {
    fs::read_to_string(dir.join(SKILL_FILE))
}

/// Le `pyproject.toml` d’un skill.
pub(in crate::skills) fn project(dir: &Path) -> std::io::Result<String> {
    fs::read_to_string(dir.join("pyproject.toml"))
}

/// Le texte d’un script.
pub(in crate::skills) fn source(script: &Path) -> std::io::Result<String> {
    fs::read_to_string(script)
}

/// Le `module.json` d’un dossier de module.
pub(in crate::skills) fn module_manifest(module: &Path) -> std::io::Result<String> {
    fs::read_to_string(module.join("module.json"))
}

pub(in crate::skills) fn has_file(path: &Path) -> bool {
    path.is_file()
}

pub(in crate::skills) fn has_folder(path: &Path) -> bool {
    path.is_dir()
}

/// Quelque chose porte déjà ce chemin.
pub(in crate::skills) fn taken(path: &Path) -> bool {
    path.exists()
}

/// Retire un dossier resté vide.
pub(in crate::skills) fn remove_if_empty(dir: &Path) {
    if fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none()) {
        crate::kernel::adapters::best_effort::remove_empty_dir(dir);
    }
}

/// Le texte d’un fichier, `None` s’il n’existe pas.
pub(in crate::skills) fn text_if_exists(file: &Path) -> AppResult<Option<String>> {
    Ok(crate::kernel::adapters::best_effort::read_if_exists(file)?)
}

/// Le chemin réel, liens résolus, ou tel quel s’il n’existe pas.
pub(in crate::skills) fn real(path: &Path) -> PathBuf {
    crate::platform::programs::real(path)
}

pub(in crate::skills) fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize()
}

pub(in crate::skills) fn size(file: &Path) -> std::io::Result<u64> {
    Ok(fs::metadata(file)?.len())
}

/// Naissance d’un dossier (ms) ; `None` quand le système ne la donne pas.
pub(in crate::skills) fn born(dir: &Path) -> Option<i64> {
    let created = fs::metadata(dir).ok()?.created().ok()?;
    created.duration_since(std::time::UNIX_EPOCH).ok().and_then(|since| i64::try_from(since.as_millis()).ok())
}

/// Sous-dossiers d’un dossier, liens symboliques écartés.
pub(in crate::skills) fn folders(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect()
}

/// Skills d’un dossier que lit un harnais, parmi ses `limit` premières entrées : (dossier, `SKILL.md`), liens suivis.
pub(in crate::skills) fn linked_skills(root: &Path, limit: usize) -> Vec<(PathBuf, PathBuf)> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .take(limit)
        .map(|entry| entry.path())
        .filter(|dir| dir.is_dir())
        .filter_map(|dir| {
            let file = dir.join(SKILL_FILE);
            file.is_file().then_some((dir, file))
        })
        .collect()
}

/// L’erreur de lecture d’un dossier, s’il y en a une.
pub(in crate::skills) fn listing_error(dir: &Path) -> Option<std::io::Error> {
    fs::read_dir(dir).err()
}

/// Fichiers d’un dossier (chemin relatif en `/`, taille), sans liens symboliques ni noms de `skipped`, `max` au plus.
/// Rend aussi `false` quand il en reste.
pub(in crate::skills) fn files(dir: &Path, skipped: &[&str], max: usize) -> (Vec<(String, u64)>, bool) {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name();
            if skipped.iter().any(|skipped| name == *skipped) {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                if found.len() >= max {
                    return (found, false);
                }
                let path = entry.path();
                let relative = path.strip_prefix(dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                found.push((relative, entry.metadata().map(|meta| meta.len()).unwrap_or(0)));
            }
        }
    }
    (found, true)
}

/// Copie `from` dans `to`, sans liens symboliques ni noms de `skipped`. `admit` reçoit la taille de chaque fichier avant
/// sa copie, et peut l’arrêter.
fn copy(from: &Path, to: &Path, skipped: &[&str], admit: &mut dyn FnMut(u64) -> AppResult<()>) -> AppResult<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if skipped.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy(&entry.path(), &to.join(&name), skipped, admit)?;
        } else if kind.is_file() {
            admit(entry.metadata()?.len())?;
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// Copie un skill à côté de `target`, puis lui donne son nom : un échec ne laisse pas de skill à moitié.
pub(in crate::skills) fn install_copy(from: &Path, skills: &Path, target: &Path, skipped: &[&str], admit: &mut dyn FnMut(u64) -> AppResult<()>) -> AppResult<()> {
    fs::create_dir_all(skills)?;
    let staging = skills.join(format!(".import-{}", uuid::Uuid::new_v4().simple()));
    let copied: Result<(), AppError> = copy(from, &staging, skipped, admit).and_then(|()| Ok(fs::rename(&staging, target)?));
    if copied.is_err() {
        crate::kernel::adapters::best_effort::remove_dir_all(&staging);
    }
    copied
}

/// Met un dossier à la corbeille du système.
pub(in crate::skills) fn to_trash(dir: &Path) -> Result<(), trash::Error> {
    trash::delete(dir)
}
