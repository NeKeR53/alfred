//! La liste des skills : ceux de l’espace, ceux d’APM et ceux du poste, et lequel un dossier désigne.

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::{Space, slug, valid_id};
use crate::skills::adapters::skill_dirs;
use crate::skills::api::{SKILLS_DIR, Skill};
use crate::skills::api::skill_files::{header_description, header_name, skill_roots};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Début du `SKILL.md` lu pour son en-tête.
const HEAD_BYTES: u64 = 32 * 1024;

const MAX_LISTED: usize = 2_000;

pub(super) fn describe(dir: &Path, file: &Path) -> Skill {
    Skill {
        name: dir.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        description: skill_dirs::head(file, HEAD_BYTES).as_deref().and_then(header_description),
        dir: dir.to_string_lossy().into_owned(),
        path: file.to_string_lossy().into_owned(),
        active: false,
        origin: None,
        folder: None,
        in_space: false,
        modules: Vec::new(),
        source: None,
        package: None,
        marketplace: None,
        version: None,
        range: None,
    }
}

/// Les dossiers de `root` dont le nom est celui d’un skill.
fn named_folders(root: &Path) -> Vec<PathBuf> {
    skill_dirs::folders(root).into_iter().filter(|dir| dir.file_name().and_then(|name| name.to_str()).is_some_and(valid_id)).collect()
}

/// Skills de l’espace (`skills/<nom>/SKILL.md`), puis ceux posés par APM (`.alfred/apm/.agents/skills/`) dont le nom
/// n’est pas déjà pris, avec leur activation, par ordre de nom.
pub fn space_skills(space: &Space) -> AppResult<Vec<Skill>> {
    let active: HashSet<String> = space.manifest()?.active_skills.into_iter().collect();
    let mut modules = crate::skills::skill_modules::modules_by_skill(space);
    let mut skills: Vec<Skill> = named_folders(&space.root.join(SKILLS_DIR))
        .into_iter()
        .filter_map(|dir| {
            let file = skill_dirs::own_card(&dir)?;
            Some(describe(&dir, &file))
        })
        .take(MAX_LISTED)
        .collect();
    let taken: HashSet<String> = skills.iter().map(|skill| skill.name.clone()).collect();
    let apm_dirs = named_folders(&crate::skills::skills_apm::skills_root(&space.root));
    if !apm_dirs.is_empty() {
        let packages = crate::skills::skills_apm::packages(&crate::skills::skills_apm::project_dir(space)).unwrap_or_default();
        for dir in apm_dirs.into_iter().take(MAX_LISTED.saturating_sub(skills.len())) {
            let Some(file) = skill_dirs::own_card(&dir) else { continue };
            let mut skill = describe(&dir, &file);
            if taken.contains(&skill.name) {
                continue;
            }
            let package = packages.iter().find(|package| package.skills.contains(&skill.name));
            skill.source = Some("APM".into());
            skill.package = package.map(|package| package.key.clone());
            skill.marketplace = package.and_then(|package| package.marketplace.clone());
            skill.version = package.and_then(|package| package.version.clone());
            skill.range = package.and_then(|package| package.reference.clone());
            skills.push(skill);
        }
    }
    for skill in &mut skills {
        skill.active = active.contains(&skill.name);
        skill.modules = modules.remove(&skill.name).unwrap_or_default();
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(skills)
}

/// Harnais qui lit un dossier de skills, d’après son chemin.
pub(super) fn origin_of(root: &Path, codex_home: Option<&Path>) -> &'static str {
    let text = root.to_string_lossy().replace('\\', "/");
    if text.contains("/.claude/") {
        "Claude Code"
    } else if text.contains("/.codex/") || codex_home.is_some_and(|codex| root.starts_with(codex)) {
        "Codex"
    } else if text.contains("/.agents/") {
        "Agents"
    } else {
        "OpenCode"
    }
}

/// Dossier montré à l’utilisateur : `~` pour le dossier personnel.
fn shown_folder(root: &Path, home: &Option<PathBuf>) -> String {
    match home.as_ref().and_then(|home| root.strip_prefix(home).ok()) {
        Some(relative) => format!("~/{}", relative.to_string_lossy().replace('\\', "/")),
        None => root.to_string_lossy().into_owned(),
    }
}

/// Skills que les harnais trouvent déjà sur le poste pour le dossier de l’espace, en lecture seule. Un nom déjà vu
/// dans un dossier lu avant n’est pas repris, comme pour le harnais.
pub fn local_skills(space: &Space, home: &Option<PathBuf>) -> Vec<Skill> {
    let in_space: HashSet<String> =
        space_skills(space).unwrap_or_default().into_iter().map(|skill| skill.name).collect();
    let active: HashSet<String> =
        space.manifest().map(|manifest| manifest.active_local_skills).unwrap_or_default().into_iter().collect();
    let mut seen = HashSet::new();
    let mut skills = Vec::new();
    for root in skill_roots(&space.root, home) {
        // Un skill installé par lien symbolique (gestionnaire de paquets) reste un skill du poste.
        for (dir, file) in skill_dirs::linked_skills(&root, MAX_LISTED) {
            let mut skill = describe(&dir, &file);
            if !seen.insert(skill.name.clone()) {
                continue;
            }
            skill.origin = Some(origin_of(&root, crate::kernel::layout::codex_home().as_deref()).to_string());
            skill.folder = Some(shown_folder(&root, home));
            skill.in_space = in_space.contains(&import_name(&dir, &file));
            skill.active = active.contains(&skill.dir);
            skills.push(skill);
            if skills.len() >= MAX_LISTED {
                return skills;
            }
        }
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// Skills de ces noms qu’un agent à fiche peut recevoir : ceux de l’espace d’abord, puis ceux du poste, sans import. Le
/// skill de l’espace l’emporte sur un skill du poste du même nom ; le poste n’est lu que s’il manque un nom.
pub fn skills_named(space: &Space, home: &Option<PathBuf>, names: &[String]) -> Vec<Skill> {
    named_among(space_skills(space).unwrap_or_default(), space, home, names)
}

/// Les mêmes, pour les montrer à l’utilisateur : un dossier de skills illisible est une erreur, pas une absence.
pub fn read_skills_named(space: &Space, home: &Option<PathBuf>, names: &[String]) -> AppResult<Vec<Skill>> {
    for root in [space.root.join(SKILLS_DIR), crate::skills::skills_apm::skills_root(&space.root)] {
        match skill_dirs::listing_error(&root) {
            Some(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(AppError::new(format!("Le dossier de skills « {} » est illisible : {error}", root.display())));
            }
            _ => {}
        }
    }
    Ok(named_among(space_skills(space)?, space, home, names))
}

fn named_among(mut found: Vec<Skill>, space: &Space, home: &Option<PathBuf>, names: &[String]) -> Vec<Skill> {
    found.retain(|skill| names.contains(&skill.name));
    if names.iter().any(|name| !found.iter().any(|skill| skill.name == *name)) {
        let known: HashSet<String> = found.iter().map(|skill| skill.name.clone()).collect();
        found.extend(
            local_skills(space, home)
                .into_iter()
                .filter(|skill| names.contains(&skill.name) && !known.contains(&skill.name)),
        );
    }
    found
}

/// Le dossier d’un skill connu (de l’espace, d’APM ou du poste), tel que la liste le donne.
pub fn known_dir(space: &Space, home: &Option<PathBuf>, dir: &Path) -> AppResult<PathBuf> {
    let wanted = skill_dirs::real(dir);
    space_skills(space)?
        .into_iter()
        .chain(local_skills(space, home))
        .map(|skill| PathBuf::from(skill.dir))
        .find(|known| skill_dirs::real(known) == wanted)
        .ok_or_else(|| AppError::new("Ce dossier n’est pas un skill connu d’Alfred."))
}

/// Un dossier de skill que l’interface peut lire : un skill de l’espace, ou un skill d’un dossier que lit un harnais.
pub(super) fn readable_dir(space: &Space, home: &Option<PathBuf>, dir: &Path) -> AppResult<PathBuf> {
    let refused = || AppError::new("Ce dossier n’est pas un skill connu d’Alfred.");
    let parent = dir.parent().ok_or_else(refused)?;
    let parent = skill_dirs::canonical(parent).map_err(|_| refused())?;
    // Le chemin rendu est celui que donne la liste (`racine/nom`) : sous Windows, un chemin reçu peut mêler « / » et
    // « \ » et ne serait pas reconnu comme le même skill.
    let root = std::iter::once(space.root.join(SKILLS_DIR))
        .chain(skill_roots(&space.root, home))
        .find(|root| skill_dirs::canonical(root).is_ok_and(|root| root == parent));
    let (Some(root), Some(name)) = (root, dir.file_name()) else { return Err(refused()) };
    if !skill_dirs::has_card(dir) {
        return Err(refused());
    }
    Ok(root.join(name))
}

/// Nom du skill une fois dans l’espace : le `name` de son en-tête s’il est un identifiant valable, sinon le nom de
/// son dossier, mis en minuscules et en tirets.
pub(super) fn import_name(dir: &Path, file: &Path) -> String {
    skill_dirs::head(file, HEAD_BYTES)
        .as_deref()
        .and_then(header_name)
        .filter(|name| valid_id(name))
        .unwrap_or_else(|| slug(&dir.file_name().unwrap_or_default().to_string_lossy()))
}

/// Skills actifs pour l’espace : ceux de l’espace, puis ceux du poste activés sans import (un nom déjà dans
/// l’espace n’est pas repris).
pub(super) fn active_skills(space: &Space) -> AppResult<Vec<Skill>> {
    let mut active: Vec<Skill> = space_skills(space)?.into_iter().filter(|skill| skill.active).collect();
    let names: HashSet<String> = active.iter().map(|skill| skill.name.clone()).collect();
    let home = crate::kernel::layout::home_dir();
    active.extend(
        local_skills(space, &home).into_iter().filter(|skill| skill.active && !names.contains(&skill.name)),
    );
    Ok(active)
}
