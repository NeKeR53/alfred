//! Skills : des dossiers au format standard des agents (`SKILL.md` avec un en-tête YAML `name` et `description`, puis
//! `scripts/`, `references/`, `assets/`…). Un skill est une notion à part entière, distincte d’un module : il vit dans
//! `<espace>/skills/<nom>/`, et on l’active ou non pour l’espace. Les agents reçoivent dans leurs consignes la liste
//! des skills actifs (nom, description, chemin du `SKILL.md`) ; rien n’est copié dans `.claude/skills` ni ailleurs.
//!
//! Les skills que les harnais trouvent déjà sur le poste (`~/.claude/skills`, `~/.agents/skills`, `~/.codex/skills`,
//! OpenCode, et ceux du dossier de l’espace) sont listés en lecture seule, avec leur origine ; « Importer » en fait une
//! copie dans l’espace. Alfred ne modifie jamais un skill : un module en dépend (`skill`, `skills`), sans jamais le
//! livrer ni l’écrire. Toutes les lectures et écritures passent hors des fils d’exécution (`spawn_blocking`).

pub mod api;
pub mod provide;

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde_json::{json, Value};

use crate::composer::{header_description, header_name, skill_roots};
use crate::error::{arg, AppError, AppResult};
use crate::module_lock::SKIPPED;
use crate::space::{slug, valid_id, Space};
use crate::state::AppState;

/// Dossier des skills de l’espace.
pub const SKILLS_DIR: &str = "skills";
const SKILL_FILE: &str = "SKILL.md";
/// Événement émis après un import, une activation ou un retrait.
pub const CHANGED: &str = "skills:changed";
/// Début du `SKILL.md` lu pour son en-tête.
const HEAD_BYTES: u64 = 32 * 1024;
/// `SKILL.md` montré dans la fiche : au-delà, il est coupé.
const BODY_BYTES: u64 = 256 * 1024;
const MAX_LISTED: usize = 2_000;
const MAX_FILES_SHOWN: usize = 500;
const MAX_IMPORT_FILES: usize = 5_000;
const MAX_IMPORT_BYTES: u64 = 1024 * 1024 * 1024;
/// Skills actifs repris dans les consignes d’un agent, au plus.
const MAX_IN_INSTRUCTIONS: usize = 50;

#[derive(Debug, Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    /// Nom du dossier du skill.
    pub name: String,
    pub description: Option<String>,
    /// Dossier du skill, absolu.
    pub dir: String,
    /// Chemin absolu de son `SKILL.md`.
    pub path: String,
    /// Actif pour l’espace : un skill de l’espace (par son nom) ou du poste (par son dossier, sans import).
    pub active: bool,
    /// Skill du poste : le harnais qui le lit (« Claude Code », « Codex », « Agents », « OpenCode »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Skill du poste : son dossier parent, raccourci par `~` sous le dossier personnel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Skill du poste : un skill de ce nom est déjà dans l’espace.
    pub in_space: bool,
    /// Skill de l’espace : les modules qui s’appuient sur lui (`skill` de leur `module.json`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<String>,
    /// Skill de l’espace venu d’APM : « APM », et le paquet qui l’a posé (`.alfred/apm/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marketplace: Option<String>,
    /// Skill APM : sa version sémantique (son tag), et la référence suivie dans `apm.yml` (`^1.2.0`, `v1.2.0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("skills.") {
        return None;
    }
    let result = async {
        let space = state.space()?;
        let args = args.clone();
        let command = command.to_string();
        let home = crate::layout::home_dir();
        let created = command == "skills.createModule";
        if created {
            crate::creator_access::require(state).await?;
        }
        let state2 = state.clone();
        let (value, changed) = tokio::task::spawn_blocking(move || -> AppResult<(Value, bool)> {
            match command.as_str() {
                "skills.list" => Ok((
                    json!({ "space": space_skills(&space)?, "local": local_skills(&space, &home) }),
                    false,
                )),
                "skills.read" => Ok((read(&space, &home, &PathBuf::from(arg::<String>(&args, "dir")?))?, false)),
                "skills.import" => {
                    Ok((serde_json::to_value(import(&space, &PathBuf::from(arg::<String>(&args, "path")?))?)?, true))
                }
                "skills.setActive" => {
                    set_active(&space, &arg::<String>(&args, "name")?, arg(&args, "active")?)?;
                    Ok((Value::Null, true))
                }
                "skills.setLocalActive" => {
                    let dir = PathBuf::from(arg::<String>(&args, "dir")?);
                    set_local_active(&space, &home, &dir, arg(&args, "active")?)?;
                    Ok((Value::Null, true))
                }
                "skills.remove" => {
                    remove(&state2, &space, &arg::<String>(&args, "name")?)?;
                    Ok((Value::Null, true))
                }
                "skills.createModule" => {
                    let id = crate::skill_modules::create_module(&space, &arg::<String>(&args, "name")?)?;
                    Ok((json!({ "module": id }), true))
                }
                _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
            }
        })
        .await
        .map_err(|_| AppError::new("La lecture des skills a été interrompue."))??;
        if changed {
            state.emit(CHANGED, Value::Null);
        }
        if created {
            // Un module de plus : la coquille relit l’espace (menus, page Plugins).
            state.emit("space:changed", Value::Null);
        }
        Ok(value)
    }
    .await;
    Some(result)
}

/// Début d’un fichier texte : assez pour son en-tête YAML.
fn read_head(path: &Path, limit: u64) -> Option<String> {
    let mut text = Vec::new();
    fs::File::open(path).ok()?.take(limit).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// `SKILL.md` d’un dossier, s’il est un vrai fichier (pas un lien symbolique).
fn skill_file(dir: &Path) -> Option<PathBuf> {
    let file = dir.join(SKILL_FILE);
    fs::symlink_metadata(&file).ok()?.is_file().then_some(file)
}

fn describe(dir: &Path, file: &Path) -> Skill {
    Skill {
        name: dir.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        description: read_head(file, HEAD_BYTES).as_deref().and_then(header_description),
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

/// Dossier d’un skill de `skills/`, s’il existe (un `SKILL.md`, vrai fichier).
pub fn space_skill_dir(root: &Path, name: &str) -> Option<PathBuf> {
    let dir = root.join(SKILLS_DIR).join(name);
    (valid_id(name) && skill_file(&dir).is_some()).then_some(dir)
}

fn skill_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| entry.file_name().to_str().is_some_and(valid_id))
        .map(|entry| entry.path())
        .collect()
}

/// Skills de l’espace (`skills/<nom>/SKILL.md`), puis ceux posés par APM (`.alfred/apm/.agents/skills/`) dont le nom
/// n’est pas déjà pris, avec leur activation, par ordre de nom.
pub fn space_skills(space: &Space) -> AppResult<Vec<Skill>> {
    let active: HashSet<String> = space.manifest()?.active_skills.into_iter().collect();
    let mut modules = crate::skill_modules::modules_by_skill(space);
    let mut skills: Vec<Skill> = skill_dirs(&space.root.join(SKILLS_DIR))
        .into_iter()
        .filter_map(|dir| {
            let file = skill_file(&dir)?;
            Some(describe(&dir, &file))
        })
        .take(MAX_LISTED)
        .collect();
    let taken: HashSet<String> = skills.iter().map(|skill| skill.name.clone()).collect();
    let apm_dirs = skill_dirs(&crate::skills_apm::skills_root(&space.root));
    if !apm_dirs.is_empty() {
        let packages = crate::skills_apm::packages(&crate::skills_apm::project_dir(space)).unwrap_or_default();
        for dir in apm_dirs.into_iter().take(MAX_LISTED.saturating_sub(skills.len())) {
            let Some(file) = skill_file(&dir) else { continue };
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
fn origin_of(root: &Path) -> &'static str {
    let text = root.to_string_lossy().replace('\\', "/");
    if text.contains("/.claude/") {
        "Claude Code"
    } else if text.contains("/.codex/") || std::env::var_os("CODEX_HOME").is_some_and(|codex| root.starts_with(codex)) {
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
        let Ok(entries) = fs::read_dir(&root) else { continue };
        for entry in entries.flatten().take(MAX_LISTED) {
            // Un skill installé par lien symbolique (gestionnaire de paquets) reste un skill du poste.
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let file = dir.join(SKILL_FILE);
            if !file.is_file() {
                continue;
            }
            let mut skill = describe(&dir, &file);
            if !seen.insert(skill.name.clone()) {
                continue;
            }
            skill.origin = Some(origin_of(&root).to_string());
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
    for root in [space.root.join(SKILLS_DIR), crate::skills_apm::skills_root(&space.root)] {
        match fs::read_dir(&root) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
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
    let wanted = crate::agents::real(dir);
    space_skills(space)?
        .into_iter()
        .chain(local_skills(space, home))
        .map(|skill| PathBuf::from(skill.dir))
        .find(|known| crate::agents::real(known) == wanted)
        .ok_or_else(|| AppError::new("Ce dossier n’est pas un skill connu d’Alfred."))
}

/// Un dossier de skill que l’interface peut lire : un skill de l’espace, ou un skill d’un dossier que lit un harnais.
fn readable_dir(space: &Space, home: &Option<PathBuf>, dir: &Path) -> AppResult<PathBuf> {
    let refused = || AppError::new("Ce dossier n’est pas un skill connu d’Alfred.");
    let parent = dir.parent().ok_or_else(refused)?;
    let parent = parent.canonicalize().map_err(|_| refused())?;
    // Le chemin rendu est celui que donne la liste (`racine/nom`) : sous Windows, un chemin reçu peut mêler « / » et
    // « \ » et ne serait pas reconnu comme le même skill.
    let root = std::iter::once(space.root.join(SKILLS_DIR))
        .chain(skill_roots(&space.root, home))
        .find(|root| root.canonicalize().is_ok_and(|root| root == parent));
    let (Some(root), Some(name)) = (root, dir.file_name()) else { return Err(refused()) };
    if !dir.join(SKILL_FILE).is_file() {
        return Err(refused());
    }
    Ok(root.join(name))
}

/// Fiche d’un skill : son `SKILL.md` (coupé au-delà de 256 Kio) et ses fichiers (500 au plus), sans liens symboliques.
fn read(space: &Space, home: &Option<PathBuf>, dir: &Path) -> AppResult<Value> {
    let dir = readable_dir(space, home, dir)?;
    let file = dir.join(SKILL_FILE);
    let size = fs::metadata(&file)?.len();
    let body = read_head(&file, BODY_BYTES).ok_or_else(|| AppError::new("Le fichier SKILL.md est illisible."))?;
    let mut files = Vec::new();
    let mut pending = vec![dir.clone()];
    let mut complete = true;
    'walk: while let Some(folder) = pending.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name();
            if SKIPPED.iter().any(|skipped| name == *skipped) {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                if files.len() >= MAX_FILES_SHOWN {
                    complete = false;
                    break 'walk;
                }
                let path = entry.path();
                let relative = path.strip_prefix(&dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                files.push(json!({ "path": relative, "size": entry.metadata().map(|meta| meta.len()).unwrap_or(0) }));
            }
        }
    }
    files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(json!({ "body": body, "truncated": size > BODY_BYTES, "files": files, "complete": complete }))
}

/// Nom du skill une fois dans l’espace : le `name` de son en-tête s’il est un identifiant valable, sinon le nom de
/// son dossier, mis en minuscules et en tirets.
fn import_name(dir: &Path, file: &Path) -> String {
    read_head(file, HEAD_BYTES)
        .as_deref()
        .and_then(header_name)
        .filter(|name| valid_id(name))
        .unwrap_or_else(|| slug(&dir.file_name().unwrap_or_default().to_string_lossy()))
}

/// Copie `from` dans `to`, sans liens symboliques ni fichiers système, dans les limites de l’import.
fn copy_bounded(from: &Path, to: &Path, files: &mut usize, bytes: &mut u64) -> AppResult<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if SKIPPED.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_bounded(&entry.path(), &to.join(&name), files, bytes)?;
        } else if kind.is_file() {
            *files += 1;
            *bytes += entry.metadata()?.len();
            if *files > MAX_IMPORT_FILES || *bytes > MAX_IMPORT_BYTES {
                return Err(AppError::new(format!(
                    "Ce skill est trop gros pour être importé : {MAX_IMPORT_FILES} fichiers et 1 Go au plus."
                )));
            }
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// Importe le skill du dossier `from` dans `<espace>/skills/<nom>/`. Refuse un dossier sans `SKILL.md`, un nom déjà
/// pris, un dossier qui contient l’espace. Les liens symboliques ne sont pas copiés. La copie se fait à côté, puis
/// prend son nom : un échec ne laisse pas de skill à moitié. Le skill importé est inactif.
pub fn import(space: &Space, from: &Path) -> AppResult<Skill> {
    if !from.is_absolute() || !from.is_dir() {
        return Err(AppError::new("Le dossier du skill est introuvable."));
    }
    let Some(file) = skill_file(from) else {
        return Err(AppError::new(
            "Ce dossier n’est pas un skill : il n’a pas de fichier SKILL.md (avec un en-tête name et description).",
        ));
    };
    let source = from.canonicalize()?;
    let root = space.root.canonicalize()?;
    if root.starts_with(&source) {
        return Err(AppError::new("Ce dossier contient l’espace de travail : il ne peut pas être importé comme skill."));
    }
    let skills = space.root.join(SKILLS_DIR);
    if source.parent().is_some_and(|parent| skills.canonicalize().is_ok_and(|skills| skills == parent)) {
        return Err(AppError::new("Ce skill est déjà dans l’espace de travail."));
    }
    let name = import_name(from, &file);
    let target = skills.join(&name);
    if target.exists() {
        return Err(AppError::new(format!("Un skill « {name} » est déjà dans l’espace de travail.")));
    }
    fs::create_dir_all(&skills)?;
    let staging = skills.join(format!(".import-{}", uuid::Uuid::new_v4().simple()));
    let copied = copy_bounded(from, &staging, &mut 0, &mut 0).and_then(|()| Ok(fs::rename(&staging, &target)?));
    if let Err(error) = copied {
        crate::best_effort::remove_dir_all(&staging);
        return Err(error);
    }
    let file = target.join(SKILL_FILE);
    Ok(describe(&target, &file))
}

fn existing(space: &Space, name: &str) -> AppResult<PathBuf> {
    crate::skill_modules::skill_dir(&space.root, name)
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
    if dir.parent().and_then(|parent| parent.canonicalize().ok()) == space.root.join(SKILLS_DIR).canonicalize().ok() {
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

/// Skills actifs pour l’espace : ceux de l’espace, puis ceux du poste activés sans import (un nom déjà dans
/// l’espace n’est pas repris).
fn active_skills(space: &Space) -> AppResult<Vec<Skill>> {
    let mut active: Vec<Skill> = space_skills(space)?.into_iter().filter(|skill| skill.active).collect();
    let names: HashSet<String> = active.iter().map(|skill| skill.name.clone()).collect();
    let home = crate::layout::home_dir();
    active.extend(
        local_skills(space, &home).into_iter().filter(|skill| skill.active && !names.contains(&skill.name)),
    );
    Ok(active)
}

/// Retire un skill de l’espace : son dossier part à la corbeille du système, d’où il se récupère. Un skill APM se
/// retire par APM (`skills_apm::remove`).
pub fn remove(state: &AppState, space: &Space, name: &str) -> AppResult<()> {
    let dir = existing(space, name)?;
    // Un module s’appuie sur lui : le retirer casserait ses fonctions.
    let modules = crate::skill_modules::modules_of(space, name);
    if !modules.is_empty() {
        return Err(AppError::new(format!(
            "Le skill « {name} » sert au module « {} » : retirez d’abord le module, ou son champ `skill`.",
            modules.join(" », « ")
        )));
    }
    if space_skill_dir(&space.root, name).is_some() {
        trash::delete(&dir)
            .map_err(|error| AppError::new(format!("Le skill « {name} » n’a pas pu aller à la corbeille : {error}")))?;
    } else {
        crate::skills_apm::remove(state, space, name)?;
    }
    let mut manifest = space.manifest()?;
    if manifest.active_skills.iter().any(|skill| skill == name) {
        manifest.active_skills.retain(|skill| skill != name);
        space.write_manifest(&manifest)?;
    }
    Ok(())
}

/// Consignes à ajouter à celles d’un agent qui travaille pour l’espace `space_dir` : la liste des skills actifs, avec
/// le chemin de leur `SKILL.md`. `None` quand aucun n’est actif (ou que l’espace est illisible).
///
/// Un skill classique (sans module) s’utilise comme partout : l’agent lit son `SKILL.md` et lance ses scripts. Un skill
/// avec un module passe par lui : ses fonctions s’appellent par Alfred (`alfred run`, `api.<module>.<fonction>`), qui
/// garde les comptes, les accords et le journal ; l’agent ne lance pas ses scripts.
///
/// `entrusted` : skills confiés à un agent (nom, agent), pour Alfred et ses workers (AP-82) : nommés avec leur agent, sans
/// chemin. `brief` : descriptions courtes, pour Alfred, qui confie le plus souvent.
pub fn instructions(space_dir: &Path, entrusted: &[(String, String)], brief: bool) -> Option<String> {
    let space = Space { root: space_dir.to_path_buf() };
    let mut active: Vec<Skill> = active_skills(&space).ok()?;
    active.retain(|skill| !entrusted.iter().any(|(name, _)| *name == skill.name));
    active.truncate(MAX_IN_INSTRUCTIONS);
    let theirs = (!entrusted.is_empty()).then(|| {
        let lines: Vec<String> = entrusted.iter().map(|(skill, agent)| format!("- {skill} → {agent}")).collect();
        format!(
            "Skills confiés à un agent : leur travail lui revient, même court. Confie-le-lui plutôt que de lancer leurs commandes.\n{}",
            lines.join("\n")
        )
    });
    if active.is_empty() {
        return theirs;
    }
    let described = |description: &str| {
        if brief && description.chars().count() > 120 {
            format!("{}…", description.chars().take(120).collect::<String>().trim_end())
        } else {
            description.to_string()
        }
    };
    let lines: Vec<String> = active
        .iter()
        .map(|skill| {
            let head = match &skill.description {
                Some(description) => format!("- {} : {} ({})", skill.name, described(description), skill.path),
                None => format!("- {} ({})", skill.name, skill.path),
            };
            match skill.modules.first() {
                None => head,
                Some(module) => format!("{head}{}", module_line(&space, module)),
            }
        })
        .collect();
    let through_module = if active.iter().any(|skill| !skill.modules.is_empty()) {
        " Un skill marqué « module » passe par son module : appelle ses fonctions par Alfred (`alfred run`, `return await api.<module>.<fonction>({…})`), qui joint ses comptes et note l’appel au journal ; ne lance pas ses scripts toi-même. Les autres skills s’utilisent comme d’habitude."
    } else {
        ""
    };
    let usable = format!(
        "Skills actifs de l’espace de travail. Chacun est un dossier : des consignes (SKILL.md), des scripts, des références, des fichiers. Quand une demande correspond à l’un d’eux, lis d’abord son SKILL.md en entier, une seule fois dans la conversation, puis suis-le ; ses chemins relatifs partent de son dossier. Ne modifie jamais un skill (ni son SKILL.md, ni ses fichiers) : il appartient à son auteur, et ce qu’Alfred y ajoute va dans le module. Une page faite à partir d’un skill va dans le module de ce skill, créé au besoin : `alfred place_page \"…\" --skill <nom>`.{through_module}\n{}",
        lines.join("\n")
    );
    Some(theirs.map_or(usable.clone(), |theirs| format!("{usable}\n\n{theirs}")))
}

/// « module » d’un skill dans les consignes : le module et les fonctions qu’il apporte au skill.
fn module_line(space: &Space, module: &str) -> String {
    let functions: Vec<String> = space
        .module(module)
        .ok()
        .and_then(|manifest| {
            let link = manifest.skill_link.as_ref()?;
            Some(manifest.functions.iter().filter(|function| link.files.contains_key(&function.id)).map(|function| function.id.clone()).collect())
        })
        .unwrap_or_default();
    if functions.is_empty() {
        format!(" — module « {module} » : passe par Alfred, pas par ses scripts.")
    } else {
        format!(" — module « {module} » : `api.{module}.<fonction>` ({}), pas ses scripts.", functions.join(", "))
    }
}

/// Plafonds des scripts de skills classiques permis sans carte : par skill, et pour l’espace.
const MAX_SCRIPTS_PER_SKILL: usize = 100;
const MAX_SCRIPTS: usize = 300;
/// Profondeur parcourue dans le dossier d’un skill.
const SCRIPT_DEPTH: usize = 4;

/// Scripts des skills actifs SANS module (chemins absolus) : un agent de l’espace les lance sans carte d’accord,
/// comme un skill classique. Un skill avec module n’y est pas : l’agent passe par le module. Seuls les fichiers déjà
/// là au lancement de la session comptent (`.py`, `.sh`, `.ps1`), pas un dossier entier.
fn classic_scripts(skills: &[Skill]) -> Vec<String> {
    let mut scripts = Vec::new();
    for skill in skills {
        let mut found = Vec::new();
        collect_scripts(Path::new(&skill.dir), 0, &mut found);
        found.sort();
        scripts.extend(found.into_iter().take(MAX_SCRIPTS_PER_SKILL).map(|path| path.to_string_lossy().to_string()));
        if scripts.len() >= MAX_SCRIPTS {
            scripts.truncate(MAX_SCRIPTS);
            break;
        }
    }
    scripts
}

/// Scripts d’un dossier de skill (`harness_commands::SCRIPT_EXTENSIONS`), triés, au plus `MAX_SCRIPTS_PER_SKILL`.
pub fn scripts_of(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    collect_scripts(dir, 0, &mut found);
    found.sort();
    found.truncate(MAX_SCRIPTS_PER_SKILL);
    found
}

fn collect_scripts(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "node_modules" || name == "__pycache__" {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() && depth < SCRIPT_DEPTH {
            collect_scripts(&path, depth + 1, found);
        } else if kind.is_file() && script_interpreters(&path).is_some() {
            found.push(path);
        }
    }
}

/// Façons permises de lancer un script de skill, selon son extension (la dernière : le lancer directement).
fn script_interpreters(path: &Path) -> Option<&'static [&'static str]> {
    match path.extension()?.to_str()? {
        "py" => Some(&["python3", "python", "uv run"]),
        "sh" => Some(&["bash", "sh", ""]),
        "ps1" => Some(&["pwsh", "pwsh -File", "powershell -File"]),
        "js" | "mjs" | "cjs" => Some(&["node"]),
        "bat" | "cmd" => Some(&["", "cmd /c"]),
        _ => None,
    }
}

/// Le script tel que l’agent l’écrit : absolu, ou relatif à son dossier de travail s’il y est. Sous Windows, l’agent
/// écrit aussi bien `C:/x/a.py` et `skills/x/a.py` (Git Bash, où une barre oblique inverse non citée disparaît) que
/// `C:\x\a.py` et `.\skills\x\a.py` (PowerShell, cmd). Ailleurs, `\` fait partie d’un nom : il reste tel quel.
fn script_spellings(script: &str, cwd: &Path) -> Vec<String> {
    let slashed = |text: &str| if cfg!(windows) { text.replace('\\', "/") } else { text.to_string() };
    let mut spellings = vec![script.to_string()];
    // Un skill est souvent un lien : le harnais annonce alors le chemin réel de son dossier.
    let resolved = crate::agents::real(Path::new(script)).to_string_lossy().into_owned();
    if resolved != script {
        spellings.push(resolved);
    }
    for spelling in spellings.clone() {
        if slashed(&spelling) != spelling {
            spellings.push(slashed(&spelling));
        }
    }
    if let Ok(relative) = Path::new(script).strip_prefix(cwd) {
        let native = relative.to_string_lossy().to_string();
        let forward = slashed(&native);
        spellings.push(format!("./{forward}"));
        spellings.push(forward.clone());
        if native != forward {
            spellings.push(format!(".\\{native}"));
            spellings.push(native);
        }
    }
    spellings
}

/// Commandes permises pour ces scripts : `<interpréteur> <script>`, seules ou suivies d’arguments (` *`). Pour les
/// règles des harnais (Claude Code `Bash(…)`, OpenCode `shell`).
pub fn script_commands(scripts: &[String], cwd: &Path) -> Vec<String> {
    let mut commands = Vec::new();
    for script in scripts {
        let Some(interpreters) = script_interpreters(Path::new(script)) else { continue };
        for spelling in script_spellings(script, cwd) {
            // Le modèle écrit le chemin nu ou entre guillemets, et Claude Code compare la commande telle quelle (AP-102) :
            // sans la bonne forme, le script d’un skill coché resterait dans le bac à sable.
            let bare = (!spelling.contains(' ')).then(|| spelling.clone());
            for quoted in bare.into_iter().chain([format!("\"{spelling}\""), format!("'{spelling}'")]) {
                for interpreter in interpreters.iter() {
                    let base = if interpreter.is_empty() { quoted.clone() } else { format!("{interpreter} {quoted}") };
                    commands.push(format!("{base} *"));
                    commands.push(base);
                }
            }
        }
    }
    commands
}

/// Commandes propres d’un skill (AP-67) : son nom, le nom de ses scripts, celles que son en-tête déclare
/// (`allowed-tools: Bash(olk:*)`) et celles de son projet Python (`[project.scripts]`). Jamais un outil général.
pub fn programs_of(name: &str, dir: &Path) -> Vec<String> {
    let mut found = vec![name.to_string()];
    for script in scripts_of(dir) {
        let stem = script.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
        if !stem.starts_with(['_', '.']) {
            found.push(stem.to_string());
        }
    }
    let card = fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default();
    let header = card.strip_prefix("---").and_then(|text| text.split("\n---").next()).unwrap_or_default();
    if let Some((_, tools)) = header.split_once("allowed-tools:") {
        found.extend(tools.split("Bash(").skip(1).filter_map(|rule| rule.split([':', ' ', ')', '*']).next()).map(str::to_string));
    }
    let project = fs::read_to_string(dir.join("pyproject.toml")).unwrap_or_default();
    let declared = project.lines().map(str::trim).skip_while(|line| *line != "[project.scripts]").skip(1).take_while(|line| !line.starts_with('['));
    found.extend(declared.filter_map(|line| line.split_once('=')).map(|(name, _)| name.trim().trim_matches('"').to_string()));
    found.retain(|name| crate::harness_commands::names_a_program(name));
    found.sort();
    found.dedup();
    found
}

/// Ce qu’ouvrent les skills actifs sans module à une conversation sans fiche : scripts, commandes et dossiers. Ceux qui
/// sont confiés à un agent n’ouvrent rien (AP-82).
pub fn classic_grants(space_dir: &Path, entrusted: &[(String, String)]) -> crate::harness_commands::Granted {
    let space = Space { root: space_dir.to_path_buf() };
    let classic: Vec<Skill> = active_skills(&space).unwrap_or_default().into_iter().filter(|skill| skill.modules.is_empty() && !entrusted.iter().any(|(name, _)| *name == skill.name)).collect();
    crate::harness_commands::Granted {
        scripts: classic_scripts(&classic),
        programs: classic.iter().flat_map(|skill| programs_of(&skill.name, Path::new(&skill.dir))).collect(),
        homes: classic.into_iter().map(|skill| skill.dir).collect(),
    }
}

/// Entrées lues au plus pour trouver les scripts de l’espace : une session n’attend pas un gros dossier.
const MAX_SPACE_ENTRIES: usize = 5_000;

/// Scripts rangés dans l’espace, là où l’agent n’écrit pas (AP-67) : il les lance hors de son bac à sable, comme ceux d’un
/// skill. Ceux qu’il a écrits lui-même (`closed` : ses dossiers) y restent ; `modules/` et `skills/` ont leurs règles.
pub fn space_scripts(space_dir: &Path, closed: &[PathBuf]) -> Vec<String> {
    let mut left = MAX_SPACE_ENTRIES;
    let mut found = Vec::new();
    let mut waiting = vec![(space_dir.to_path_buf(), 0)];
    while let Some((dir, depth)) = waiting.pop() {
        if closed.iter().any(|closed| dir.starts_with(closed)) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            if left == 0 || found.len() >= MAX_SCRIPTS_PER_SKILL {
                return found;
            }
            left -= 1;
            let name = entry.file_name().to_string_lossy().to_string();
            let reserved = depth == 0 && matches!(name.as_str(), crate::space::MODULES_DIR | SKILLS_DIR);
            if reserved || name.starts_with('.') || name == "node_modules" || name == "__pycache__" {
                continue;
            }
            let (Ok(kind), path) = (entry.file_type(), entry.path()) else { continue };
            if kind.is_dir() && depth < SCRIPT_DEPTH {
                waiting.push((path, depth + 1));
            } else if kind.is_file() && script_interpreters(&path).is_some() {
                found.push(path.to_string_lossy().to_string());
            }
        }
    }
    found
}

/// Commandes permises pour les programmes des skills, pour les règles des harnais.
pub fn program_commands(programs: &[String], homes: &[String]) -> Vec<String> {
    let projects = homes.iter().map(|home| if home.contains(' ') { format!("--project \"{home}\" ") } else { format!("--project {home} ") });
    let ways: Vec<String> = ["".to_string(), "uv run ".to_string()].into_iter().chain(projects.map(|project| format!("uv run {project}"))).collect();
    let bases: Vec<String> = programs.iter().flat_map(|program| ways.iter().map(move |way| format!("{way}{program}"))).collect();
    prefix_commands(&bases)
}

/// La commande lance un script ou un programme accordé, sans rien d’autre qu’un filtre : ni enchaînement, ni redirection
/// vers un fichier, ni substitution. Pour les harnais qui posent la question commande par commande (Codex).
pub fn is_granted_command(command: &str, granted: &crate::harness_commands::Granted, cwd: &Path) -> bool {
    use crate::harness_commands::{is_granted_command, Shell};
    // Sans enveloppe, Codex lance la commande dans le shell du système : sous Windows, `\` y est un caractère du chemin.
    let shell = if cfg!(windows) { Shell::PowerShell } else { Shell::Posix };
    is_granted_command(command, shell, granted, cwd)
}

/// Règles « commande » et « commande * » d’une liste de préfixes (outils en ligne de commande d’un module).
pub fn prefix_commands(prefixes: &[String]) -> Vec<String> {
    prefixes.iter().flat_map(|prefix| [format!("{prefix} *"), prefix.clone()]).collect()
}

/// La commande est l’une de ces règles (« x » exactement, ou « x * » suivi d’arguments), sans rien d’autre : ni
/// enchaînement, ni redirection, ni substitution.
pub fn is_allowed_command(command: &str, rules: &[String]) -> bool {
    let command = command.trim();
    let (shell, command) = crate::harness_commands::unwrapped(command, crate::harness_commands::Shell::Posix);
    // PowerShell exécute aussi `(…)`, `{…}`, `@(…)` et lit ses variables.
    if shell == crate::harness_commands::Shell::PowerShell && command.contains(['(', ')', '{', '}', '$', '@']) {
        return false;
    }
    let command = command.as_str();
    if ["&&", "||", ";", "|", "`", "$(", "${", ">", "<", "&", "\n", "\r"].iter().any(|danger| command.contains(danger)) {
        return false;
    }
    matches_rules(command, rules)
}

fn matches_rules(command: &str, allowed: &[String]) -> bool {
    allowed.iter().any(|rule| match rule.strip_suffix(" *") {
        Some(base) => command.strip_prefix(base).is_some_and(|rest| rest.starts_with(' ')),
        None => command == rule,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_of_a_module_pass_only_with_their_allowed_commands() {
        let rules = prefix_commands(&["gws gmail".to_string(), "gh".to_string()]);
        assert_eq!(rules, ["gws gmail *", "gws gmail", "gh *", "gh"]);
        assert!(is_allowed_command("gws gmail list --max 10", &rules));
        assert!(is_allowed_command("bash -lc 'gws gmail list'", &rules));
        assert!(is_allowed_command("gh pr list", &rules));
        assert!(!is_allowed_command("gws drive list", &rules));
        assert!(!is_allowed_command("gws gmailx", &rules));
        assert!(!is_allowed_command("gws gmail list; rm -rf ~", &rules));
        assert!(!is_allowed_command("gws gmail list | sh", &rules));
        assert!(!is_allowed_command("gws gmail $(whoami)", &rules));
        assert!(!is_allowed_command("ghx", &rules));
    }

    fn write_skill(dir: &Path, name: &str, description: &str) {
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join(SKILL_FILE), format!("---\nname: {name}\ndescription: {description}\n---\n# {name}\nCorps")).unwrap();
        fs::write(dir.join("scripts/run.sh"), "echo ok").unwrap();
    }

    fn space() -> (tempfile::TempDir, Space) {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        (dir, space)
    }

    #[test]
    fn the_header_gives_the_name_and_the_description() {
        let text = "---\nname: \"pptx-maison\"\ndescription: >\n  Crée des présentations\n  au format maison.\n---\nCorps";
        assert_eq!(header_name(text).as_deref(), Some("pptx-maison"));
        assert_eq!(header_description(text).as_deref(), Some("Crée des présentations au format maison."));
        assert_eq!(header_name("Pas d’en-tête"), None);
    }

    #[test]
    fn a_skill_is_imported_inactive_with_its_files_and_without_symlinks() {
        let (dir, space) = space();
        let source = dir.path().join("Mes Présentations");
        write_skill(&source, "pptx-maison", "Crée des présentations");
        fs::create_dir_all(source.join(".git")).unwrap();
        fs::write(source.join(".git/HEAD"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hosts", source.join("lien")).unwrap();

        let skill = import(&space, &source).unwrap();
        assert_eq!(skill.name, "pptx-maison", "le nom de l’en-tête l’emporte sur celui du dossier");
        assert!(!skill.active);
        let target = space.root.join("skills/pptx-maison");
        assert!(target.join("scripts/run.sh").is_file());
        assert!(!target.join(".git").exists());
        assert!(fs::symlink_metadata(target.join("lien")).is_err(), "un lien symbolique n’est pas copié");
        assert!(
            !fs::read_dir(space.root.join("skills")).unwrap().flatten().any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with(".import")),
            "la copie de travail a pris son nom"
        );

        let listed = space_skills(&space).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].description.as_deref(), Some("Crée des présentations"));
        assert!(import(&space, &source).unwrap_err().message.contains("déjà"), "un nom pris est refusé");
    }

    #[test]
    fn a_folder_without_skill_md_is_refused() {
        let (dir, space) = space();
        let source = dir.path().join("vide");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("README.md"), "Pas un skill").unwrap();
        assert!(import(&space, &source).unwrap_err().message.contains("SKILL.md"));
        assert!(!space.root.join("skills").join("vide").exists());
        // L’espace lui-même, ou un dossier qui le contient, n’est jamais importé.
        fs::write(dir.path().join(SKILL_FILE), "---\nname: tout\n---\n").unwrap();
        assert!(import(&space, dir.path()).is_err());
    }

    #[test]
    fn activation_is_kept_in_the_space_and_removal_forgets_it() {
        let (_dir, space) = space();
        write_skill(&space.root.join("skills/relire"), "relire", "Relit un texte");
        set_active(&space, "relire", true).unwrap();
        assert_eq!(space.manifest().unwrap().active_skills, ["relire"]);
        assert!(space_skills(&space).unwrap()[0].active);
        set_active(&space, "relire", false).unwrap();
        assert!(space.manifest().unwrap().active_skills.is_empty());
        assert!(set_active(&space, "absent", true).is_err());
        assert!(set_active(&space, "../relire", true).is_err());
    }

    #[test]
    fn instructions_list_only_the_active_skills() {
        let (_dir, space) = space();
        assert_eq!(instructions(&space.root, &[], false), None, "aucun skill : rien");
        write_skill(&space.root.join("skills/relire"), "relire", "Relit un texte");
        write_skill(&space.root.join("skills/pptx"), "pptx", "Crée des présentations");
        assert_eq!(instructions(&space.root, &[], false), None, "aucun skill actif : rien");
        set_active(&space, "pptx", true).unwrap();
        let text = instructions(&space.root, &[], false).unwrap();
        let path = space.root.join("skills").join("pptx").join(SKILL_FILE);
        assert!(text.contains(&format!("- pptx : Crée des présentations ({})", path.display())), "{text}");
        assert!(!text.contains("relire"));
        assert!(text.contains("lis d’abord son SKILL.md"));
    }

    #[test]
    fn a_skill_with_a_module_is_called_through_it_and_only_classic_scripts_are_allowed() {
        let (_dir, space) = space();
        write_skill(&space.root.join("skills/relire"), "relire", "Relit un texte");
        write_skill(&space.root.join("skills/carnet"), "carnet", "Tient un carnet");
        fs::write(space.root.join("skills/relire/scripts/relire.py"), "print(1)").unwrap();
        fs::create_dir_all(space.root.join("skills/relire/scripts/.cache")).unwrap();
        fs::write(space.root.join("skills/relire/scripts/.cache/x.py"), "").unwrap();
        fs::write(space.root.join("skills/relire/notes.md"), "").unwrap();
        fs::write(space.root.join("skills/carnet/scripts/ajouter.py"), "def main(entree):\n    return 1\n").unwrap();
        fs::write(
            space.root.join("skills/carnet/alfred.skill.json"),
            json!({ "functions": [{ "id": "ajouter", "runtime": "python", "kernel": true }] }).to_string(),
        )
        .unwrap();
        set_active(&space, "relire", true).unwrap();
        set_active(&space, "carnet", true).unwrap();
        crate::skill_modules::create_module(&space, "carnet").unwrap();

        let text = instructions(&space.root, &[], false).unwrap();
        assert!(text.contains("lis d’abord son SKILL.md"), "{text}");
        assert!(text.contains("module « carnet » : `api.carnet.<fonction>` (ajouter, run), pas ses scripts."), "{text}");
        assert!(text.contains("ne lance pas ses scripts toi-même"), "{text}");
        assert!(!text.lines().find(|line| line.starts_with("- relire")).unwrap().contains("module"), "{text}");

        // Seuls les scripts des skills sans module se lancent sans carte ; ni un dossier caché, ni un autre fichier.
        let scripts = classic_grants(&space.root, &[]).scripts;
        let scripts_dir = space.root.join("skills").join("relire").join("scripts");
        let relire = scripts_dir.join("relire.py").to_string_lossy().to_string();
        let run = scripts_dir.join("run.sh").to_string_lossy().to_string();
        assert_eq!(scripts, vec![relire.clone(), run.clone()]);
        let commands = script_commands(&scripts, &space.root);
        assert!(commands.contains(&format!("python3 {relire} *")), "{commands:?}");
        assert!(commands.contains(&"python3 skills/relire/scripts/relire.py".to_string()), "{commands:?}");
        assert!(commands.contains(&format!("bash {run}")), "{commands:?}");
        assert!(!commands.iter().any(|command| command.contains("carnet")), "{commands:?}");

        let cwd = space.root.as_path();
        let is_script_command = |command: &str, scripts: &[String], cwd: &Path| {
            is_granted_command(command, &crate::harness_commands::Granted { scripts: scripts.to_vec(), ..Default::default() }, cwd)
        };
        assert!(is_script_command(&format!("python3 {relire} --texte bonjour"), &scripts, cwd));
        assert!(is_script_command("bash -lc 'python3 skills/relire/scripts/relire.py'", &scripts, cwd));
        assert!(!is_script_command(&format!("python3 {relire}; rm -rf ~"), &scripts, cwd));
        assert!(!is_script_command(&format!("python3 {relire} $(cat ~/.ssh/id_rsa)"), &scripts, cwd));
        assert!(!is_script_command(&format!("python3 {relire}x"), &scripts, cwd));
        assert!(!is_script_command("python3 skills/carnet/scripts/ajouter.py", &scripts, cwd));
        assert!(!is_script_command("python3 -c 'print(1)'", &scripts, cwd));
    }

    /// AP-67 : un skill ouvre ses commandes propres ; l’espace, ses scripts, sauf ceux des dossiers de l’agent.
    #[test]
    fn a_skill_opens_its_commands_and_the_space_its_scripts() {
        let (_tmp, space) = space();
        let dir = space.root.join("skills/courrier");
        write_skill(&dir, "courrier", "Lit le courrier");
        fs::write(dir.join("SKILL.md"), "---\nname: courrier\nallowed-tools: Read, Bash(olk:*), Bash(python3:*)\n---\n").unwrap();
        fs::write(dir.join("pyproject.toml"), "[project]\nname = \"x\"\n[project.scripts]\nboite = \"x:main\"\n[tool.uv]\nautre = 1\n").unwrap();
        let programs = programs_of("courrier", &dir);
        assert!(["courrier", "olk", "boite"].iter().all(|name| programs.iter().any(|known| known == name)), "{programs:?}");
        assert!(!programs.iter().any(|name| name == "python3" || name == "autre"), "{programs:?}");
        assert!(program_commands(&["olk".into()], &["/skills/olk".into()]).contains(&"uv run --project /skills/olk olk *".to_string()));
        for file in ["outils/trier.py", "modules/m/x.py", ".alfred/agents/mails/a.py", "sorties/b.py"] {
            let path = space.root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "print(1)\n").unwrap();
        }
        let found = space_scripts(&space.root, &[space.root.join("sorties")]);
        assert_eq!(found, vec![space.root.join("outils").join("trier.py").to_string_lossy().to_string()]);
        assert!(space_scripts(&space.root, &[space.root.clone()]).is_empty(), "l’agent écrit partout : tout reste dans le bac à sable");
    }

    #[test]
    fn a_skill_of_the_machine_is_activated_without_import_and_reaches_the_instructions() {
        let (_tmp, space) = space();
        let home = Some(space.root.join("maison"));
        write_skill(&space.root.join("maison/.claude/skills/relire"), "relire", "Relit un texte");
        let dir = space.root.join("maison/.claude/skills/relire");
        assert!(!local_skills(&space, &home)[0].active);
        set_local_active(&space, &home, &dir, true).unwrap();
        assert!(local_skills(&space, &home)[0].active);
        assert_eq!(space.manifest().unwrap().active_local_skills.len(), 1);
        // Un dossier qu’aucun harnais ne lit est refusé.
        write_skill(&space.root.join("ailleurs/relire"), "relire", "Ailleurs");
        assert!(set_local_active(&space, &home, &space.root.join("ailleurs/relire"), true).is_err());
        set_local_active(&space, &home, &dir, false).unwrap();
        assert!(!local_skills(&space, &home)[0].active);
        assert!(space.manifest().unwrap().active_local_skills.is_empty());
    }

    #[test]
    fn local_skills_come_from_the_harness_folders_with_their_origin() {
        let (dir, space) = space();
        let home = Some(dir.path().join("maison"));
        write_skill(&dir.path().join("maison/.claude/skills/relire"), "relire", "Relit");
        write_skill(&dir.path().join("maison/.agents/skills/pptx"), "pptx", "Présente");
        write_skill(&space.root.join(".claude/skills/local"), "local", "Du dossier");
        write_skill(&space.root.join("skills/pptx"), "pptx", "Déjà là");
        let local = local_skills(&space, &home);
        let find = |name: &str| local.iter().find(|skill| skill.name == name).unwrap();
        assert_eq!(find("relire").origin.as_deref(), Some("Claude Code"));
        assert_eq!(find("relire").folder.as_deref(), Some("~/.claude/skills"));
        assert_eq!(find("pptx").origin.as_deref(), Some("Agents"));
        assert!(find("pptx").in_space);
        assert!(!find("relire").in_space);
        assert!(local.iter().any(|skill| skill.name == "local"));

        // La fiche se lit pour un skill connu, jamais pour un dossier quelconque.
        let card = read(&space, &home, Path::new(&find("relire").dir)).unwrap();
        assert!(card["body"].as_str().unwrap().contains("Corps"));
        assert_eq!(card["files"].as_array().unwrap().len(), 2);
        let other = dir.path().join("ailleurs/skill");
        write_skill(&other, "ailleurs", "Hors des dossiers");
        assert!(read(&space, &home, &other).is_err());
    }
}
