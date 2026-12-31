//! Les mises à jour : ce qu’elles changent, les appliquer, revenir à la version d’avant.

use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Mises à jour
// ---------------------------------------------------------------------------------------------------------------

/// Ce que change la mise à jour d’un paquet.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub package: String,
    pub skills: Vec<String>,
    pub from: String,
    pub to: String,
    /// Fonctions ajoutées ou changées (`<skill>/<fonction>`), et scripts ajoutés, changés ou retirés.
    pub functions: Vec<String>,
    pub scripts: Vec<String>,
    /// Fichiers changés sur place depuis l’installation : la mise à jour ne passe pas.
    pub modified: Vec<String>,
    /// Politique du paquet : la plus stricte de celles de ses skills (`update_policy`).
    pub policy: Option<Policy>,
    /// Versions sémantiques, quand le paquet en a (sinon `from` et `to` sont des commits).
    pub from_version: Option<String>,
    pub to_version: Option<String>,
    /// Nouvelle version majeure, hors de la plage suivie : toujours l’accord, même en Automatique.
    pub major: bool,
}

impl Update {
    /// Une fonction change : l’accord de l’utilisateur est demandé.
    pub fn needs_approval(&self) -> bool {
        !self.functions.is_empty() || !self.scripts.is_empty()
    }
}

/// Fichier qui s’exécute : un script, ou tout fichier sous `scripts/` ou `bin/`.
pub(super) fn is_script(relative: &str) -> bool {
    const EXTENSIONS: [&str; 16] =
        ["py", "sh", "bash", "zsh", "ps1", "psm1", "bat", "cmd", "js", "mjs", "cjs", "ts", "rb", "pl", "exe", "php"];
    let parts: Vec<&str> = relative.split('/').collect();
    parts.iter().take(parts.len().saturating_sub(1)).any(|part| *part == "scripts" || *part == "bin")
        || relative.rsplit_once('.').is_some_and(|(_, extension)| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Fonctions déclarées dans `alfred.skill.json` : id → déclaration.
pub(super) fn declared_functions(dir: &Path) -> BTreeMap<String, Value> {
    let value: Value = apm_files::text(&dir.join(crate::skills::skill_modules::SKILL_MANIFEST))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    value["functions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|function| Some((function["id"].as_str()?.to_string(), function.clone())))
        .collect()
}

/// Compare un skill installé et sa nouvelle version : fonctions et scripts ajoutés, changés ou retirés.
pub(super) fn compare(skill: &str, old: &Path, new: &Path) -> (Vec<String>, Vec<String>) {
    let (before, after) = (declared_functions(old), declared_functions(new));
    let functions: Vec<String> = after
        .iter()
        .filter(|(id, declaration)| before.get(*id) != Some(declaration))
        .map(|(id, _)| format!("{skill}/{id}"))
        .chain(before.keys().filter(|id| !after.contains_key(*id)).map(|id| format!("{skill}/{id} (retirée)")))
        .collect();
    let (old_files, new_files) = (apm_files::tree(old), apm_files::tree(new));
    let names: BTreeSet<&String> = old_files.keys().chain(new_files.keys()).collect();
    let scripts = names
        .into_iter()
        .filter(|name| is_script(name) && old_files.get(*name) != new_files.get(*name))
        .map(|name| format!("{skill}/{name}"))
        .collect();
    (functions, scripts)
}

/// Fichiers d’un paquet changés sur place depuis l’installation (empreintes du verrou).
pub(super) fn modified_files(project: &Path, package: &Package) -> Vec<String> {
    package
        .hashes
        .iter()
        .filter(|(relative, expected)| apm_files::hash(&project.join(relative)).as_deref() != Some(expected.as_str()))
        .map(|(relative, _)| relative.trim_start_matches(".agents/skills/").to_string())
        .collect()
}

/// Copie `apm.yml` et le verrou dans un projet neuf. `without` : paquet retiré du verrou, qu’APM résoudra de nouveau.
pub(super) fn prepare(project: &Path, target: &Path, without: Option<&str>) -> AppResult<()> {
    apm_files::clear(target)?;
    apm_files::folder(target)?;
    apm_files::copy(&project.join("apm.yml"), &target.join("apm.yml"))?;
    let lock = project.join("apm.lock.yaml");
    if let (Some(key), Ok(source)) = (without, apm_files::text(&lock)) {
        let mut value: serde_yaml_ng::Value =
            serde_yaml_ng::from_str(&source).map_err(|error| AppError::new(format!("Verrou d’APM illisible : {error}")))?;
        if let Some(list) = value.get_mut("dependencies").and_then(|deps| deps.as_sequence_mut()) {
            list.retain(|dependency| {
                let repo = text(dependency, "repo_url").unwrap_or_default();
                let full = match text(dependency, "virtual_path") {
                    Some(path) if !path.is_empty() => format!("{repo}/{path}"),
                    _ => repo,
                };
                full != key
            });
        }
        // Écrit en JSON, qui est aussi du YAML : APM le relit, puis réécrit son verrou.
        let json: Value = serde_yaml_ng::from_value(value).map_err(|error| AppError::new(error.to_string()))?;
        apm_files::write(&target.join("apm.lock.yaml"), serde_json::to_string_pretty(&json)?)?;
    } else if skill_dirs::has_file(&lock) {
        apm_files::copy(&lock, &target.join("apm.lock.yaml"))?;
    }
    Ok(())
}

/// Ce qu’APM propose comme mises à jour, résolues dans des projets à part et comparées au projet :
/// - dans la plage suivie (`apm.yml` tel quel : `^1.2.0` prend la plus haute 1.x ; un tag exact ne bouge pas ; une
///   branche prend sa pointe), dans `.alfred/apm-stage/` ;
/// - la dernière version, toutes majeures confondues (chaque paquet versionné visé par `>=<sa version>`), dans
///   `.alfred/apm-stage-latest/` : une majeure plus haute est une mise à jour à part, qui demande l’accord.
pub(super) fn pending(state: &AppState, space: &Space) -> AppResult<Vec<Update>> {
    let project = project_dir(space);
    let current = packages(&project)?;
    if current.is_empty() {
        return Ok(Vec::new());
    }
    let stage = space.local_dir().join(STAGE);
    prepare(&project, &stage, None)?;
    let result = run(state, &stage, &["install", "--update", "--no-frozen"])?;
    if !result.ok {
        apm_files::discard(&stage);
        return Err(failure("Vérification des mises à jour impossible", &result));
    }
    let next: BTreeMap<String, Package> = packages(&stage)?.into_iter().map(|package| (package.key.clone(), package)).collect();
    let versioned: Vec<&Package> = current.iter().filter(|package| package.version.is_some()).collect();
    let latest_stage = space.local_dir().join(format!("{STAGE}-latest"));
    let mut latest: BTreeMap<String, Package> = BTreeMap::new();
    if !versioned.is_empty() {
        prepare(&project, &latest_stage, None)?;
        for package in &versioned {
            set_ref(&latest_stage.join("apm.yml"), &package.key, Some(&format!(">={}", package.version.as_deref().unwrap_or("0.0.0"))))?;
        }
        let result = run(state, &latest_stage, &["install", "--update", "--no-frozen"])?;
        if result.ok {
            latest = packages(&latest_stage)?.into_iter().map(|package| (package.key.clone(), package)).collect();
        } else {
            log::warn!("dernières versions des skills APM illisibles : {}", plain(&result.output));
        }
    }
    let describe = |package: &Package, new: &Package, root: &Path, major: bool| {
        let mut update = Update {
            package: package.key.clone(),
            skills: new.skills.clone(),
            from: package.commit.chars().take(7).collect(),
            to: new.commit.chars().take(7).collect(),
            modified: modified_files(&project, package),
            from_version: package.version.clone(),
            to_version: new.version.clone(),
            major,
            ..Update::default()
        };
        let names: BTreeSet<&String> = package.skills.iter().chain(new.skills.iter()).collect();
        for skill in names {
            let (functions, scripts) = compare(skill, &skills_root_of(&project).join(skill), &skills_root_of(root).join(skill));
            update.functions.extend(functions);
            update.scripts.extend(scripts);
        }
        update
    };
    let mut updates = Vec::new();
    for package in &current {
        if let Some(new) = next.get(&package.key) {
            if new.commit != package.commit || new.hashes != package.hashes {
                updates.push(describe(package, new, &stage, false));
            }
        }
        let higher_major = |new: &&Package| {
            matches!((new.version.as_deref().and_then(compatibility), package.version.as_deref().and_then(compatibility)), (Some(to), Some(from)) if to > from)
        };
        if let Some(new) = latest.get(&package.key).filter(higher_major) {
            updates.push(describe(package, new, &latest_stage, true));
        }
    }
    apm_files::discard(&stage);
    apm_files::discard(&latest_stage);
    Ok(updates)
}

pub(super) fn skills_root_of(project: &Path) -> PathBuf {
    project.join(".agents").join("skills")
}

/// Applique la mise à jour d’un paquet : APM le résout de nouveau dans un projet à part (les autres restent à leur
/// version du verrou), puis ce projet prend la place de l’ancien, gardé comme version d’avant. `major` : la
/// nouvelle version majeure acceptée, dont la plage remplace l’ancienne (`^2.0.0`).
pub(super) fn apply(state: &AppState, space: &Space, key: &str, major: Option<&str>) -> AppResult<()> {
    let project = project_dir(space);
    let package = packages(&project)?
        .into_iter()
        .find(|package| package.key == key)
        .ok_or_else(|| AppError::new(format!("Paquet APM « {key} » inconnu.")))?;
    let modified = modified_files(&project, &package);
    if !modified.is_empty() {
        return Err(AppError::new(format!(
            "« {key} » n’est pas mis à jour : ces fichiers ont changé sur place et seraient écrasés : {}.",
            modified.join(", ")
        )));
    }
    let staged = space.local_dir().join(STAGE);
    prepare(&project, &staged, Some(key))?;
    if let Some(version) = major {
        set_ref(&staged.join("apm.yml"), key, Some(&format!("^{version}")))?;
    }
    let result = install_locked(state, &staged, Some(key))?;
    if !result.ok {
        apm_files::discard(&staged);
        return Err(failure(&format!("Mise à jour de « {key} » impossible"), &result));
    }
    carry_skills(&project, &staged, key)?;
    swap_in(space, &staged, PREVIOUS)
}

/// Un reçu qui ne suit pas n’empêche pas l’échange : APM repart alors sans reçu.
pub(super) fn receipt_or_log(result: AppResult<()>) {
    if let Err(error) = result {
        log::warn!("reçu d’APM non suivi : {}", error.message);
    }
}

/// Le projet préparé devient le projet ; l’ancien est rangé dans `aside` (`PREVIOUS` : la version d’avant).
pub(super) fn swap_in(space: &Space, staged: &Path, aside: &str) -> AppResult<()> {
    let project = project_dir(space);
    let previous = space.local_dir().join(aside);
    let home = space_home(space);
    apm_files::clear(&previous)?;
    receipt_or_log(pack_receipt(&home, &project));
    receipt_or_log(pack_receipt(&home, staged));
    let swapped = apm_files::rename(&project, &previous).and_then(|()| {
        apm_files::rename(staged, &project).inspect_err(|_| {
            if let Err(undo) = apm_files::rename(&previous, &project) {
                log::error!("projet APM non remis en place : il est dans {} ({undo})", previous.display());
            }
        })
    });
    // Échange fait ou défait : le dossier en place retrouve son reçu.
    receipt_or_log(unpack_receipt(&home, &project));
    Ok(swapped?)
}

/// Revient à la version d’avant (et garde l’actuelle comme version d’avant : un second retour l’annule).
pub(super) fn rollback(state: &AppState, space: &Space) -> AppResult<()> {
    let project = project_dir(space);
    let previous = space.local_dir().join(PREVIOUS);
    if !skill_dirs::has_file(&previous.join("apm.yml")) {
        return Err(AppError::new("Aucune version d’avant à remettre."));
    }
    let swap = space.local_dir().join("apm-swap");
    apm_files::clear(&swap)?;
    let home = space_home(space);
    receipt_or_log(pack_receipt(&home, &project));
    apm_files::rename(&project, &swap)?;
    apm_files::rename(&previous, &project)?;
    apm_files::rename(&swap, &previous)?;
    receipt_or_log(unpack_receipt(&home, &project));
    // Un skill en Automatique passe en Manuelle : la version écartée ne revient pas à la vérification suivante.
    let policies = state.port::<dyn UpdatePolicies>();
    for package in packages(&project)? {
        for skill in &package.skills {
            let policy = policies.of_skill(space, skill, package.marketplace.as_deref());
            policies.hold_after_rollback(space, "skills", skill, policy)?;
        }
    }
    crate::skills::journal(state, "skills", "apm", true, None, "Skills APM revenus à la version d’avant", None);
    Ok(())
}

pub(super) fn updates_path(space: &Space) -> PathBuf {
    space.local_dir().join(UPDATES_FILE)
}

pub(super) fn read_updates(space: &Space) -> Value {
    apm_files::text(&updates_path(space))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "pending": [], "kept": [], "held": [], "checkedAt": null }))
}

pub(super) fn now_seconds() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

/// Vérifie les mises à jour : sans fonction nouvelle ni changée, elles passent seules (journal) ; sinon elles
/// attendent l’accord (`pending`). Un paquet changé sur place n’est jamais mis à jour (`kept`).
pub fn check(state: &AppState, space: &Space) -> AppResult<Value> {
    let updates = pending(state, space)?;
    let marketplaces: BTreeMap<String, Option<String>> =
        packages(&project_dir(space))?.into_iter().map(|package| (package.key, package.marketplace)).collect();
    let mut waiting = Vec::new();
    let mut kept = Vec::new();
    let mut held = Vec::new();
    let mut applied = Vec::new();
    let policies = state.port::<dyn UpdatePolicies>();
    for mut update in updates {
        let marketplace = marketplaces.get(&update.package).cloned().flatten();
        let policy = update
            .skills
            .iter()
            .map(|skill| policies.of_skill(space, skill, marketplace.as_deref()))
            .min()
            .unwrap_or_else(|| policies.of_marketplace(space, "skills", marketplace.as_deref()));
        update.policy = Some(policy);
        if !update.modified.is_empty() {
            kept.push(update);
        } else if policy == Policy::Blocked {
            // Bloquée : la version existe, rien n’est appliqué.
            held.push(update);
        } else if update.major || policy == Policy::Manual || update.needs_approval() {
            // Une nouvelle version majeure attend toujours l’accord, comme une fonction changée.
            waiting.push(update);
        } else {
            match apply(state, space, &update.package, None) {
                Ok(()) => {
                    crate::skills::journal(
                        state,
                        "skills",
                        &format!("apm/{}", update.package),
                        true,
                        None,
                        &format!(
                            "Mis à jour sans fonction changée ({} → {}) : {}",
                            update.from_version.as_deref().unwrap_or(&update.from),
                            update.to_version.as_deref().unwrap_or(&update.to),
                            update.skills.join(", ")
                        ),
                        None,
                    );
                    applied.push(update);
                }
                Err(error) => {
                    crate::skills::journal(state, "skills", &format!("apm/{}", update.package), false, None, &error.message, None);
                }
            }
        }
    }
    let saved = json!({ "pending": waiting, "kept": kept, "held": held, "applied": applied, "checkedAt": now_seconds() });
    apm_files::folder(&space.local_dir())?;
    apm_files::write(&updates_path(space), serde_json::to_string_pretty(&saved)?)?;
    Ok(saved)
}

/// Accepte la mise à jour en attente d’un paquet (l’utilisateur a vu ses fonctions).
pub(super) fn accept(state: &AppState, space: &Space, key: &str, major: bool) -> AppResult<Value> {
    let mut saved = read_updates(space);
    let update = saved["pending"]
        .as_array()
        .and_then(|list| list.iter().find(|update| update["package"] == key && update["major"].as_bool().unwrap_or(false) == major))
        .cloned()
        .ok_or_else(|| AppError::new(format!("Aucune mise à jour en attente pour « {key} ».")))?;
    let to_version = update["toVersion"].as_str().map(str::to_string);
    // La version installée au moment d’accepter (une mineure a pu passer depuis la vérification).
    let installed = packages(&project_dir(space))?.into_iter().find(|package| package.key == key).and_then(|package| package.version);
    apply(state, space, key, if major { to_version.as_deref() } else { None })?;
    let (from, to) = (
        installed.or_else(|| update["fromVersion"].as_str().map(str::to_string)).unwrap_or_else(|| update["from"].as_str().unwrap_or("").to_string()),
        update["toVersion"].as_str().or(update["to"].as_str()).unwrap_or("").to_string(),
    );
    crate::skills::journal(
        state,
        "skills",
        &format!("apm/{key}"),
        true,
        None,
        &if update["functions"].as_array().is_some_and(|list| !list.is_empty()) || update["scripts"].as_array().is_some_and(|list| !list.is_empty()) {
            format!("Mise à jour acceptée ({from} → {to}, fonctions changées)")
        } else if major {
            format!("Nouvelle version majeure acceptée ({from} → {to})")
        } else {
            format!("Mise à jour appliquée à la main ({from} → {to})")
        },
        Some(&json!({ "functions": update["functions"], "scripts": update["scripts"] })),
    );
    if let Some(list) = saved["pending"].as_array_mut() {
        // Une majeure acceptée rend caduque la mise à jour dans l’ancienne plage.
        list.retain(|update| update["package"] != key || (!major && update["major"].as_bool().unwrap_or(false)));
    }
    apm_files::write(&updates_path(space), serde_json::to_string_pretty(&saved)?)?;
    Ok(saved)
}

/// À l’ouverture de l’espace, puis une fois par jour : une vérification en arrière-plan, si APM est là et que
/// l’espace a des skills APM.
pub fn check_in_background(state: &Arc<AppState>, space: &Space) {
    static WATCHED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let root = space.root.clone();
    {
        // Un seul guetteur par espace, même s’il est rouvert.
        let mut watched = WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if watched.contains(&root) {
            return;
        }
        watched.push(root.clone());
    }
    let (state, space) = (state.clone(), space.clone());
    std::thread::spawn(move || loop {
        if state.space().ok().map(|open| open.root) != Some(root.clone()) {
            WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|watched| watched != &root);
            return;
        }
        let due = read_updates(&space)["checkedAt"].as_u64().is_none_or(|at| now_seconds().saturating_sub(at) >= DAILY.as_secs());
        if due && program(&state).is_some() && skill_dirs::has_file(&project_dir(&space).join("apm.lock.yaml")) {
            let _work = exclusive();
            match check(&state, &space) {
                Ok(_) => state.emit(crate::skills::CHANGED, Value::Null),
                Err(error) => log::warn!("mises à jour des skills APM : {}", error.message),
            }
        }
        std::thread::sleep(Duration::from_secs(3600));
    });
}
