//! Le projet APM de l’espace : ses paquets, la version suivie, installer et retirer un skill.

use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Projet APM de l’espace
// ---------------------------------------------------------------------------------------------------------------

pub use crate::skills::api::apm_skills_root as skills_root;

pub fn project_dir(space: &Space) -> PathBuf {
    space.local_dir().join(PROJECT)
}

/// Dossier d’un skill APM de l’espace, s’il existe.
pub fn skill_dir(root: &Path, name: &str) -> Option<PathBuf> {
    let dir = skills_root(root).join(name);
    (valid_id(name) && skill_dirs::own_card(&dir).is_some()).then_some(dir)
}

/// `apm.yml` du projet, créé au premier usage : la cible `agent-skills` donne des dossiers de skills simples.
pub(super) fn ensure_project(dir: &Path) -> AppResult<()> {
    apm_files::folder(dir)?;
    let manifest = dir.join("apm.yml");
    if !skill_dirs::has_file(&manifest) {
        apm_files::write(&manifest, "name: alfred-skills\nversion: 0.0.0\ntargets:\n  - agent-skills\ndependencies:\n  apm: []\n")?;
    }
    Ok(())
}

/// Un paquet du verrou d’APM.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    /// Clé du paquet pour APM (`owner/repo`, ou `owner/repo/<sous-dossier>`).
    pub key: String,
    pub commit: String,
    /// Marketplace et plugin d’origine, si le paquet en vient.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marketplace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// Skills posés par ce paquet.
    pub skills: Vec<String>,
    /// Version sémantique résolue sur un tag (`1.2.0`), si le paquet en a ; sinon il suit une branche.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Référence demandée dans `apm.yml` : une plage (`^1.2.0`), un tag exact (`v1.2.0`), ou rien (branche).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Tag qui a donné la version (`v1.2.0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Référence écrite au verrou : la plage qui a choisi la version, sinon le tag exact.
    #[serde(skip)]
    pub locked: Option<String>,
    /// Empreinte de chaque fichier posé (chemin relatif au projet → `sha256:…`).
    #[serde(skip)]
    pub hashes: BTreeMap<String, String>,
}

pub(super) fn text(value: &serde_yaml_ng::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|value| value.as_str()).map(str::to_string)
}

/// Paquets du verrou d’un projet APM (vide sans verrou).
pub fn packages(dir: &Path) -> AppResult<Vec<Package>> {
    let Ok(source) = apm_files::text(&dir.join("apm.lock.yaml")) else { return Ok(Vec::new()) };
    let lock: serde_yaml_ng::Value = serde_yaml_ng::from_str(&source)
        .map_err(|error| AppError::new(format!("Verrou d’APM illisible (apm.lock.yaml) : {error}")))?;
    let mut found = Vec::new();
    for dependency in lock.get("dependencies").and_then(|value| value.as_sequence()).into_iter().flatten() {
        let Some(repo) = text(dependency, "repo_url") else { continue };
        let key = match text(dependency, "virtual_path") {
            Some(path) if !path.is_empty() => format!("{repo}/{path}"),
            _ => repo,
        };
        let files: Vec<String> = dependency
            .get("deployed_files")
            .and_then(|value| value.as_sequence())
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_str().map(str::to_string))
            .collect();
        let skills: BTreeSet<String> = files
            .iter()
            .filter_map(|file| file.strip_prefix(".agents/skills/"))
            .filter_map(|rest| rest.split('/').next())
            .filter(|name| valid_id(name))
            .map(str::to_string)
            .collect();
        let hashes = dependency
            .get("deployed_file_hashes")
            .and_then(|value| value.as_mapping())
            .into_iter()
            .flatten()
            .filter_map(|(path, hash)| Some((path.as_str()?.to_string(), hash.as_str()?.to_string())))
            .collect();
        let locked = text(dependency, "constraint").or_else(|| text(dependency, "resolved_ref")).filter(|text| !text.is_empty());
        found.push(Package {
            key,
            commit: text(dependency, "resolved_commit").unwrap_or_default(),
            marketplace: text(dependency, "discovered_via"),
            plugin: text(dependency, "marketplace_plugin_name"),
            skills: skills.into_iter().collect(),
            // `version` du verrou n’est la version du tag que pour une plage (`constraint`) ; sinon c’est celle
            // qu’écrit le paquet dans son propre `apm.yml` (vérifié avec APM 0.40.1). La version vient donc du tag.
            version: tag_of(dependency).as_deref().and_then(semver).map(|[major, minor, patch]| format!("{major}.{minor}.{patch}")),
            reference: locked.clone(),
            locked,
            tag: tag_of(dependency),
            hashes,
        });
    }
    // La référence suivie est celle d’apm.yml : une plage réécrite (changement de politique) n’arrive au verrou
    // qu’à la prochaine installation.
    let wanted = manifest_refs(&dir.join("apm.yml"));
    for package in &mut found {
        if let Some(reference) = wanted.get(&package.key) {
            package.reference = reference.clone();
        }
    }
    Ok(found)
}

/// Référence de chaque paquet dans `apm.yml` (`None` : la branche par défaut).
pub(super) fn manifest_refs(manifest: &Path) -> BTreeMap<String, Option<String>> {
    let Some(value) = apm_files::text(manifest).ok().and_then(|text| serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&text).ok())
    else {
        return BTreeMap::new();
    };
    value
        .get("dependencies")
        .and_then(|deps| deps.get("apm"))
        .and_then(|apm| apm.as_sequence())
        .into_iter()
        .flatten()
        .map(|entry| {
            let inline = entry.as_str().or_else(|| entry.get("git").and_then(|git| git.as_str())).and_then(|raw| raw.split_once('#')).map(|(_, reference)| reference.to_string());
            (entry_key(entry), inline.or_else(|| text(entry, "ref")).filter(|reference| !reference.is_empty()))
        })
        .collect()
}

/// Paquet qui a posé ce skill.
pub fn package_of(space: &Space, name: &str) -> Option<Package> {
    packages(&project_dir(space)).ok()?.into_iter().find(|package| package.skills.iter().any(|skill| skill == name))
}

// ---------------------------------------------------------------------------------------------------------------
// Versions sémantiques
// ---------------------------------------------------------------------------------------------------------------

/// Tag installé : celui qu’a choisi une plage (`resolved_tag`), ou la référence demandée si c’est un tag de version
/// (`v1.2.0`) ; une branche ou un commit n’en est pas un.
pub(super) fn tag_of(dependency: &serde_yaml_ng::Value) -> Option<String> {
    text(dependency, "resolved_tag")
        .filter(|tag| !tag.is_empty())
        .or_else(|| text(dependency, "resolved_ref").filter(|reference| semver(reference).is_some()))
}

/// `v1.2.3`, `1.2.3` ou `paquet-v1.2.3` → [1, 2, 3]. Une branche ou un commit (sans point) n’en est pas une.
pub fn semver(text: &str) -> Option<[u64; 3]> {
    if !text.contains('.') {
        return None;
    }
    let text = text.rsplit(['v', '-']).next().unwrap_or(text);
    let mut parts = text.split('.').map(|part| part.parse::<u64>().ok());
    let version = [parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)];
    Some(version)
}

/// Ce que garde une plage `^` : la version majeure, ou la mineure tant que la majeure vaut 0 (`^0.39.0` exclut
/// 0.40.0, comme APM le résout). Changer de compatibilité, c’est une nouvelle version majeure.
pub fn compatibility(version: &str) -> Option<(u64, u64)> {
    semver(version).map(|[major, minor, _]| if major == 0 { (0, minor) } else { (major, 0) })
}

/// Référence à écrire dans `apm.yml` selon la politique : Bloquée, la version exacte (son tag) ; sinon la plage de
/// sa version majeure (`^1.2.0`), dont APM prend le tag le plus haut.
pub(super) fn wanted_ref(package: &Package, policy: Policy) -> Option<String> {
    let version = package.version.as_deref()?;
    Some(match policy {
        Policy::Blocked => package.tag.clone().unwrap_or_else(|| format!("v{version}")),
        _ => format!("^{version}"),
    })
}

/// Clé d’une entrée de `apm.yml` (sans sa référence) et l’entrée elle-même.
pub(super) fn entry_key(entry: &serde_yaml_ng::Value) -> String {
    let raw = entry.as_str().map(str::to_string).or_else(|| text(entry, "git")).unwrap_or_default();
    let bare = raw.split('#').next().unwrap_or_default().to_string();
    match text(entry, "path") {
        Some(path) if !path.is_empty() => format!("{bare}/{path}"),
        _ => bare,
    }
}

/// Change la référence d’un paquet dans `apm.yml` (`None` : plus de référence, la branche par défaut). Rien ne
/// change s’il n’y est pas.
pub(super) fn set_ref(manifest: &Path, key: &str, reference: Option<&str>) -> AppResult<bool> {
    let source = apm_files::text(manifest)?;
    let mut value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&source).map_err(|error| AppError::new(format!("apm.yml illisible : {error}")))?;
    let mut changed = false;
    if let Some(list) = value.get_mut("dependencies").and_then(|deps| deps.get_mut("apm")).and_then(|apm| apm.as_sequence_mut()) {
        for entry in list.iter_mut() {
            if entry_key(entry) != key {
                continue;
            }
            if let Some(raw) = entry.as_str().map(str::to_string) {
                let bare = raw.split('#').next().unwrap_or_default();
                *entry = serde_yaml_ng::Value::String(match reference {
                    Some(reference) => format!("{bare}#{reference}"),
                    None => bare.to_string(),
                });
            } else if let Some(map) = entry.as_mapping_mut() {
                if let Some(git) = map.get("git").and_then(|git| git.as_str()).map(str::to_string) {
                    map.insert("git".into(), git.split('#').next().unwrap_or_default().into());
                }
                match reference {
                    Some(reference) => map.insert("ref".into(), reference.into()),
                    None => map.remove("ref"),
                };
            }
            changed = true;
        }
    }
    if changed {
        apm_files::write(manifest, serde_yaml_ng::to_string(&value).map_err(|error| AppError::new(error.to_string()))?)?;
    }
    Ok(changed)
}

/// Politique d’un paquet : la plus stricte de celles de ses skills.
pub(super) fn package_policy(policies: &dyn UpdatePolicies, space: &Space, package: &Package) -> Policy {
    package
        .skills
        .iter()
        .map(|skill| policies.of_skill(space, skill, package.marketplace.as_deref()))
        .min()
        .unwrap_or_else(|| policies.of_marketplace(space, "skills", package.marketplace.as_deref()))
}

/// Réécrit la référence de chaque paquet versionné selon sa politique (après un changement de politique). Le
/// verrou ne bouge pas : la version installée reste ; seule la plage suivie change.
pub fn retarget(state: &AppState, space: &Space) -> AppResult<()> {
    let policies = state.port::<dyn UpdatePolicies>();
    let _work = exclusive();
    let project = project_dir(space);
    for package in packages(&project)? {
        // Comparée à apm.yml, pas au verrou : une plage réécrite n’y apparaît qu’à la prochaine installation.
        if let Some(reference) = wanted_ref(&package, package_policy(&*policies, space, &package)) {
            set_ref(&project.join("apm.yml"), &package.key, Some(&reference))?;
        }
    }
    Ok(())
}

/// `apm install` complet, où les paquets autres que `moving` restent à la version du verrou. APM résout de nouveau un
/// paquet dont le verrou tient un tag exact et apm.yml une plage : sa référence du verrou reprend donc sa place dans
/// apm.yml le temps de l’installation.
pub(super) fn install_locked(state: &AppState, project: &Path, moving: Option<&str>) -> AppResult<Run> {
    let manifest = project.join("apm.yml");
    let held: Vec<Package> = packages(project)?
        .into_iter()
        .filter(|package| Some(package.key.as_str()) != moving && package.version.is_some() && package.reference != package.locked)
        .collect();
    for package in &held {
        set_ref(&manifest, &package.key, package.locked.as_deref())?;
    }
    let result = run(state, project, &["install", "--no-frozen"]);
    for package in &held {
        set_ref(&manifest, &package.key, package.reference.as_deref())?;
    }
    result
}

/// Après l’installation d’un paquet : il vise son dernier tag sémantique, s’il en a, puis la plage que demande sa
/// politique (Bloquée : ce tag exact ; sinon `^<version>`). Sans tag, il reste sur la branche par défaut.
///
/// La version se résout dans un projet à part : dans le projet, APM refuse d’écraser les fichiers qu’il vient de poser
/// depuis la branche dès qu’ils diffèrent du tag (« conflicts with unmanaged file », APM 0.40.1). Un échec ne touche
/// donc pas au projet.
pub(super) fn pin_to_latest_tag(state: &AppState, space: &Space, key: &str) -> AppResult<()> {
    let staged = space.local_dir().join(STAGE);
    let pinned = pin_in(state, space, &staged, key).and_then(|pinned| {
        if !pinned {
            return Ok(());
        }
        carry_skills(&project_dir(space), &staged, key)?;
        // Une installation n’est pas une mise à jour : la version d’avant reste celle d’avant.
        swap_in(space, &staged, REPLACED)?;
        apm_files::discard(&space.local_dir().join(REPLACED));
        Ok(())
    });
    if skill_dirs::taken(&staged) {
        apm_files::discard(&staged);
    }
    pinned
}

/// Fixe le paquet dans le projet à part `staged`. Rend `false` s’il n’a pas de tag sémantique.
pub(super) fn pin_in(state: &AppState, space: &Space, staged: &Path, key: &str) -> AppResult<bool> {
    prepare(&project_dir(space), staged, Some(key))?;
    let manifest = staged.join("apm.yml");
    if !set_ref(&manifest, key, Some(">=0.0.0"))? {
        return Ok(false);
    }
    let latest = install_locked(state, staged, Some(key))?;
    let package = packages(staged)?.into_iter().find(|package| package.key == key);
    let Some(package) = package.filter(|package| latest.ok && package.version.is_some()) else {
        // Pas de tag sémantique : la branche par défaut, telle qu’installée. Une autre cause se lit dans le journal.
        log::info!("« {key} » reste sur sa branche : {}", plain(&latest.output));
        return Ok(false);
    };
    let reference = wanted_ref(&package, package_policy(&*state.port::<dyn UpdatePolicies>(), space, &package)).unwrap_or_default();
    set_ref(&manifest, key, Some(&reference))?;
    let pinned = install_locked(state, staged, Some(key))?;
    if !pinned.ok {
        return Err(failure(&format!("« {key} » : la version {} n’a pas pu être fixée", package.version.unwrap_or_default()), &pinned));
    }
    Ok(true)
}

/// Un projet refait à part repose chaque skill depuis sa source. Ceux des autres paquets que `key` y reprennent leur
/// dossier du projet, avec ce que l’utilisateur a changé ou ajouté sur place.
pub(super) fn carry_skills(project: &Path, staged: &Path, key: &str) -> AppResult<()> {
    let own: BTreeSet<String> = packages(project)?
        .into_iter()
        .chain(packages(staged)?)
        .filter(|package| package.key == key)
        .flat_map(|package| package.skills)
        .collect();
    let (from, to) = (skills_root_of(project), skills_root_of(staged));
    if !skill_dirs::has_folder(&from) {
        return Ok(());
    }
    for (name, dir) in apm_files::folders(&from)? {
        if name.to_str().is_some_and(|name| own.contains(name)) {
            continue;
        }
        let target = to.join(name);
        apm_files::clear(&target)?;
        crate::space::api::copy_dir(&dir, &target)?;
    }
    Ok(())
}

/// Source donnée par l’utilisateur : `plugin@marketplace`, `owner/repo`, `owner/repo/sous/dossier`, une adresse git.
/// Jamais une option d’APM ni un espace.
pub(super) fn checked_source(source: &str) -> AppResult<String> {
    let source = source.trim().trim_end_matches('/');
    let source = source.strip_prefix("https://github.com/").unwrap_or(source);
    let source = source.strip_suffix(".git").unwrap_or(source);
    let source = source.replace("/tree/main/", "/").replace("/tree/master/", "/");
    let allowed = |c: char| c.is_ascii_alphanumeric() || "-_./@:#~+".contains(c);
    if source.is_empty() || source.starts_with('-') || !source.chars().all(allowed) || source.contains("..") {
        return Err(AppError::new(
            "Source inconnue. Exemples : « document-skills@anthropic-agent-skills », « anthropics/skills », « anthropics/skills/skills/pdf », ou l’adresse https du dépôt.",
        ));
    }
    Ok(source)
}

pub(super) fn checked_skill(name: &str) -> AppResult<&str> {
    if valid_id(name) {
        Ok(name)
    } else {
        Err(AppError::new(format!("Nom de skill invalide : « {name} ».")))
    }
}

/// Installe des skills : `apm install <source> [--skill <nom>]…`. Les skills arrivent inactifs. Rend les skills
/// nouveaux, et ceux que masque un skill de `skills/` du même nom.
pub(super) fn install(state: &AppState, space: &Space, source: &str, skills: &[String]) -> AppResult<Value> {
    let source = checked_source(source)?;
    let dir = project_dir(space);
    ensure_project(&dir)?;
    receipt_or_log(valid_receipt(&space_home(space), &dir).map(|_| ()));
    let before: BTreeSet<String> = installed_names(space);
    let packages_before: BTreeSet<String> = packages(&dir)?.into_iter().map(|package| package.key).collect();
    let mut args = vec!["install", source.as_str()];
    for skill in skills {
        args.extend(["--skill", checked_skill(skill)?]);
    }
    let result = run(state, &dir, &args)?;
    if !result.ok {
        let error = failure(&format!("Installation de « {source} » impossible"), &result);
        crate::skills::journal(state, "skills", &format!("apm/{source}"), false, None, &error.message, None);
        return Err(error);
    }
    let new_packages: Vec<String> = packages(&dir)?
        .into_iter()
        .map(|package| package.key)
        .filter(|key| !packages_before.contains(key))
        .collect();
    for key in &new_packages {
        if let Err(error) = pin_to_latest_tag(state, space, key) {
            log::warn!("{}", error.message);
        }
    }
    let added: Vec<String> = installed_names(space).difference(&before).cloned().collect();
    let hidden: Vec<String> =
        added.iter().filter(|name| crate::skills::space_skill_dir(&space.root, name).is_some()).cloned().collect();
    let summary = if added.is_empty() {
        format!("« {source} » : déjà installé, rien de nouveau")
    } else {
        format!("« {source} » installé : {}", added.join(", "))
    };
    crate::skills::journal(state, "skills", &format!("apm/{source}"), true, None, &summary, Some(&json!({ "skills": added })));
    Ok(json!({ "skills": added, "hidden": hidden, "scan": "ok", "output": result.output }))
}

pub(super) fn installed_names(space: &Space) -> BTreeSet<String> {
    apm_files::names(&skills_root(&space.root)).into_iter().filter(|name| skill_dir(&space.root, name).is_some()).collect()
}

/// Retire un skill APM : le paquet entier s’il n’a que lui (`apm uninstall`), sinon le skill seul de la liste
/// `skills` du paquet dans `apm.yml`, puis `apm install`, qui efface ses fichiers.
pub fn remove(state: &AppState, space: &Space, name: &str) -> AppResult<()> {
    let _work = exclusive();
    let package = package_of(space, name).ok_or_else(|| AppError::new(format!("Le skill « {name} » ne vient pas d’APM.")))?;
    let dir = project_dir(space);
    receipt_or_log(valid_receipt(&space_home(space), &dir).map(|_| ()));
    let result = if package.skills.len() <= 1 {
        run(state, &dir, &["uninstall", &package.key])?
    } else {
        drop_skill(&dir.join("apm.yml"), &package.key, name)?;
        install_locked(state, &dir, None)?
    };
    if !result.ok {
        return Err(failure(&format!("Retrait de « {name} » impossible"), &result));
    }
    crate::skills::journal(state, "skills", &format!("apm/{}", package.key), true, None, &format!("Skill « {name} » retiré"), None);
    Ok(())
}

/// Retire un skill de la liste `skills` du paquet `key` dans `apm.yml`.
pub(super) fn drop_skill(manifest: &Path, key: &str, name: &str) -> AppResult<()> {
    let source = apm_files::text(manifest)?;
    let mut value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&source).map_err(|error| AppError::new(format!("apm.yml illisible : {error}")))?;
    let mut changed = false;
    if let Some(list) = value.get_mut("dependencies").and_then(|deps| deps.get_mut("apm")).and_then(|apm| apm.as_sequence_mut()) {
        for entry in list.iter_mut() {
            let entry_key = entry.as_str().map(str::to_string).or_else(|| text(entry, "git")).unwrap_or_default();
            let bare = entry_key.split('#').next().unwrap_or_default();
            if bare != key {
                continue;
            }
            if let Some(skills) = entry.get_mut("skills").and_then(|skills| skills.as_sequence_mut()) {
                let before = skills.len();
                skills.retain(|skill| skill.as_str() != Some(name));
                changed |= skills.len() != before;
            }
        }
    }
    if !changed {
        return Err(AppError::new(format!("« {name} » n’est pas nommé dans apm.yml : retirez le paquet « {key} » entier.")));
    }
    apm_files::write(manifest, serde_yaml_ng::to_string(&value).map_err(|error| AppError::new(error.to_string()))?)?;
    Ok(())
}
