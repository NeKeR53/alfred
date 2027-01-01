//! La fiche d’un skill, son import dans l’espace, son activation et son retrait.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::skills::adapters::skill_dirs;
use crate::skills::api::{SKILLS_DIR, SKIPPED, Skill};
use crate::skills::folders::{SKILL_FILE, space_skill_dir};
use crate::skills::inventory::{describe, import_name, readable_dir};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// `SKILL.md` montré dans la fiche : au-delà, il est coupé.
const BODY_BYTES: u64 = 256 * 1024;

const MAX_FILES_SHOWN: usize = 500;

const MAX_IMPORT_FILES: usize = 5_000;

const MAX_IMPORT_BYTES: u64 = 1024 * 1024 * 1024;

/// Fiche d’un skill : son `SKILL.md` (coupé au-delà de 256 Kio) et ses fichiers (500 au plus), sans liens symboliques.
pub(super) fn read(space: &Space, home: &Option<PathBuf>, dir: &Path) -> AppResult<Value> {
    let dir = readable_dir(space, home, dir)?;
    let file = dir.join(SKILL_FILE);
    let size = skill_dirs::size(&file)?;
    let body = skill_dirs::head(&file, BODY_BYTES).ok_or_else(|| AppError::new("Le fichier SKILL.md est illisible."))?;
    let (found, complete) = skill_dirs::files(&dir, &SKIPPED, MAX_FILES_SHOWN);
    let mut files: Vec<Value> = found.into_iter().map(|(path, size)| json!({ "path": path, "size": size })).collect();
    files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(json!({ "body": body, "truncated": size > BODY_BYTES, "files": files, "complete": complete }))
}

/// Compte un fichier de plus à importer, et refuse au-delà des limites.
fn within_import(files: &mut usize, bytes: &mut u64, size: u64) -> AppResult<()> {
    *files += 1;
    *bytes += size;
    if *files > MAX_IMPORT_FILES || *bytes > MAX_IMPORT_BYTES {
        return Err(AppError::new(format!("Ce skill est trop gros pour être importé : {MAX_IMPORT_FILES} fichiers et 1 Go au plus.")));
    }
    Ok(())
}

/// Importe le skill du dossier `from` dans `<espace>/skills/<nom>/`. Refuse un dossier sans `SKILL.md`, un nom déjà
/// pris, un dossier qui contient l’espace. Les liens symboliques ne sont pas copiés. La copie se fait à côté, puis
/// prend son nom : un échec ne laisse pas de skill à moitié. Le skill importé est inactif.
pub fn import(space: &Space, from: &Path) -> AppResult<Skill> {
    if !from.is_absolute() || !skill_dirs::has_folder(from) {
        return Err(AppError::new("Le dossier du skill est introuvable."));
    }
    let Some(file) = skill_dirs::own_card(from) else {
        return Err(AppError::new(
            "Ce dossier n’est pas un skill : il n’a pas de fichier SKILL.md (avec un en-tête name et description).",
        ));
    };
    let source = skill_dirs::canonical(from)?;
    let root = skill_dirs::canonical(&space.root)?;
    if root.starts_with(&source) {
        return Err(AppError::new("Ce dossier contient l’espace de travail : il ne peut pas être importé comme skill."));
    }
    let skills = space.root.join(SKILLS_DIR);
    if source.parent().is_some_and(|parent| skill_dirs::canonical(&skills).is_ok_and(|skills| skills == parent)) {
        return Err(AppError::new("Ce skill est déjà dans l’espace de travail."));
    }
    let name = import_name(from, &file);
    let target = skills.join(&name);
    if skill_dirs::taken(&target) {
        return Err(AppError::new(format!("Un skill « {name} » est déjà dans l’espace de travail.")));
    }
    let (mut files, mut bytes) = (0, 0);
    skill_dirs::install_copy(from, &skills, &target, &SKIPPED, &mut |size| within_import(&mut files, &mut bytes, size))?;
    let file = target.join(SKILL_FILE);
    Ok(describe(&target, &file))
}

fn existing(space: &Space, name: &str) -> AppResult<PathBuf> {
    crate::skills::skill_modules::skill_dir(&space.root, name)
        .ok_or_else(|| AppError::new(format!("Le skill « {name} » n’est pas dans l’espace de travail.")))
}

/// Active ou désactive un skill de l’espace.
pub fn set_active(space: &Space, name: &str, active: bool) -> AppResult<()> {
    existing(space, name)?;
    let mut manifest = space.manifest()?;
    let present = manifest.active_skills.iter().any(|skill| skill == name);
    if present == active {
        return Ok(());
    }
    if active {
        manifest.active_skills.push(name.to_string());
        manifest.active_skills.sort();
    } else {
        manifest.active_skills.retain(|skill| skill != name);
    }
    space.write_manifest(&manifest)
}

/// Active ou désactive un skill du poste pour l’espace, sans l’importer : il reste dans son dossier (celui d’un
/// harnais), et les agents d’Alfred le reçoivent dans leurs consignes comme un skill de l’espace.
pub fn set_local_active(space: &Space, home: &Option<PathBuf>, dir: &Path, active: bool) -> AppResult<()> {
    let dir = readable_dir(space, home, dir)?;
    if dir.parent().and_then(|parent| skill_dirs::canonical(parent).ok()) == skill_dirs::canonical(&space.root.join(SKILLS_DIR)).ok() {
        return Err(AppError::new("Ce skill est dans l’espace : il s’active par son nom."));
    }
    let key = dir.to_string_lossy().into_owned();
    let mut manifest = space.manifest()?;
    let present = manifest.active_local_skills.contains(&key);
    if present == active {
        return Ok(());
    }
    if active {
        manifest.active_local_skills.push(key);
        manifest.active_local_skills.sort();
    } else {
        manifest.active_local_skills.retain(|skill| *skill != key);
    }
    space.write_manifest(&manifest)
}

/// Retire un skill de l’espace : son dossier part à la corbeille du système, d’où il se récupère. Un skill APM se
/// retire par APM (`skills_apm::remove`).
pub fn remove(state: &AppState, space: &Space, name: &str) -> AppResult<()> {
    let dir = existing(space, name)?;
    // Un module s’appuie sur lui : le retirer casserait ses fonctions.
    let modules = crate::skills::skill_modules::modules_of(space, name);
    if !modules.is_empty() {
        return Err(AppError::new(format!(
            "Le skill « {name} » sert au module « {} » : retirez d’abord le module, ou son champ `skill`.",
            modules.join(" », « ")
        )));
    }
    if space_skill_dir(&space.root, name).is_some() {
        skill_dirs::to_trash(&dir)
            .map_err(|error| AppError::new(format!("Le skill « {name} » n’a pas pu aller à la corbeille : {error}")))?;
    } else {
        crate::skills::skills_apm::remove(state, space, name)?;
    }
    let mut manifest = space.manifest()?;
    if manifest.active_skills.iter().any(|skill| skill == name) {
        manifest.active_skills.retain(|skill| skill != name);
        space.write_manifest(&manifest)?;
    }
    Ok(())
}
