//! Skills APM : Alfred télécharge des skills par APM (Agent Package Manager de Microsoft, `apm-cli`), depuis un
//! marketplace de skills APM ou l’adresse d’un dépôt.
//!
//! - APM est installé par uv dans les données d’Alfred (`<données>/apm/`), jamais pour tout le poste ; sa maison
//!   (`APM_HOME` : marketplaces branchés, caches) y est aussi.
//! - Chaque espace a son projet APM dans `.alfred/apm/` (`apm.yml`, `apm.lock.yaml`, cible `agent-skills`) : les
//!   skills arrivent dans `.alfred/apm/.agents/skills/<nom>/`, et Alfred les lit là, sans copie. Un skill APM suit les
//!   règles des skills de l’espace : inactif à l’arrivée, module au-dessus, noyau. Un skill de `skills/` du même nom
//!   passe avant lui.
//! - Un dépôt privé : le jeton (GitHub, GitLab, Azure DevOps) est rangé dans le coffre, testé à l’enregistrement, et
//!   donné à APM par sa variable d’environnement (`GITHUB_APM_PAT`, `GITLAB_APM_PAT`, `ADO_APM_PAT`), jamais écrit.
//! - Mises à jour, vérifiées à l’ouverture de l’espace puis chaque jour : APM résout les nouvelles versions dans un
//!   projet à part (`.alfred/apm-stage/`), et Alfred compare chaque skill, ancien et nouveau. Une fonction ajoutée ou
//!   changée (`alfred.skill.json`, ou un script) attend l’accord de l’utilisateur ; le reste (SKILL.md, références)
//!   passe seul, noté au journal. Un skill modifié sur place n’est jamais écrasé. La version d’avant reste dans
//!   `.alfred/apm-previous/` : « Revenir à la version d’avant » la remet.
//!
//! APM ne donne pas de sortie lisible par une machine pour ses marketplaces ni ses mises à jour : Alfred lit ses
//! fichiers (`marketplaces.json`, le cache des catalogues, le verrou), et ne garde de sa sortie que le texte d’une erreur.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::space::{valid_id, Space};
use crate::state::AppState;

/// Version d’apm-cli installée par Alfred : celle qu’il connaît.
pub const APM_VERSION: &str = "0.40.1";
/// Dossiers de `.alfred/` : le projet APM, le projet où se prépare une mise à jour, la version d’avant.
const PROJECT: &str = "apm";
const STAGE: &str = "apm-stage";
const PREVIOUS: &str = "apm-previous";
/// Mises à jour en attente d’accord, et date de la dernière vérification.
const UPDATES_FILE: &str = "apm-updates.json";
/// Une commande d’APM qui ne finit pas (réseau bloqué) est arrêtée.
const TIMEOUT: Duration = Duration::from_secs(600);
/// Vérification des mises à jour : une fois par jour au plus.
const DAILY: Duration = Duration::from_secs(86_400);

/// Hébergeurs dont Alfred garde un jeton pour APM : identifiant, variable d’APM, libellé, page de création.
pub const HOSTS: [(&str, &str, &str, &str); 3] = [
    ("github", "GITHUB_APM_PAT", "GitHub", "https://github.com/settings/personal-access-tokens/new"),
    ("gitlab", "GITLAB_APM_PAT", "GitLab", "https://gitlab.com/-/user_settings/personal_access_tokens"),
    ("ado", "ADO_APM_PAT", "Azure DevOps", "https://dev.azure.com/_usersSettings/tokens"),
];

fn secret_id(host: &str) -> String {
    format!("apm-{host}")
}

// ---------------------------------------------------------------------------------------------------------------
// Programme APM
// ---------------------------------------------------------------------------------------------------------------

/// Dossier d’APM dans les données d’Alfred.
fn tool_root(state: &AppState) -> PathBuf {
    state.data_dir.join("apm")
}

fn apm_home(state: &AppState) -> PathBuf {
    tool_root(state).join("home")
}

/// Programme `apm` et ses premiers arguments. Les tests le remplacent par un faux (`testing::fake`).
fn program(state: &AppState) -> Option<(PathBuf, Vec<String>)> {
    #[cfg(test)]
    if let Some(fake) = testing::fake_for(&state.data_dir) {
        return Some(fake);
    }
    let bin = tool_root(state).join("bin").join(if cfg!(windows) { "apm.exe" } else { "apm" });
    bin.is_file().then(|| (bin, Vec::new()))
}

/// Résultat d’une commande d’APM.
#[derive(Debug)]
struct Run {
    ok: bool,
    output: String,
}

/// Sortie d’APM sans ses couleurs ni ses cadres : le texte d’une erreur, lisible.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Séquence ANSI : jusqu’à la lettre finale.
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out.lines().map(str::trim_end).filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// Lance APM dans `cwd`, sans console ni question, avec sa maison et les jetons du coffre.
fn run(state: &AppState, cwd: &Path, args: &[&str]) -> AppResult<Run> {
    let (bin, prefix) = program(state).ok_or_else(|| AppError::new("APM n’est pas installé : « Installer APM » d’abord."))?;
    fs::create_dir_all(apm_home(state))?;
    let mut command = Command::new(&bin);
    command
        .args(&prefix)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("APM_HOME", apm_home(state))
        .env("APM_NON_INTERACTIVE", "1")
        .env("APM_NO_SCRIPTS", "1")
        .env("NO_COLOR", "1")
        .env("COLUMNS", "200")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PATH", crate::agents::search_path())
        // Un verrou présent ferait de chaque `apm install` un `--frozen` sous CI.
        .env_remove("CI");
    for (host, variable, _, _) in HOSTS {
        match crate::vault::read_secret(&secret_id(host)) {
            Ok(Some(secret)) => {
                if let Some(token) = crate::vault::field(Some(&secret), "token") {
                    command.env(variable, token);
                }
            }
            _ => {
                command.env_remove(variable);
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|error| AppError::new(format!("APM ne démarre pas : {error}")))?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let readers = [
        std::thread::spawn(move || read_all(stdout.as_mut())),
        std::thread::spawn(move || read_all(stderr.as_mut())),
    ];
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text: Vec<String> = readers.into_iter().map(|reader| reader.join().unwrap_or_default()).collect();
    let output = plain(&format!("{}\n{}", text[0], text[1]));
    match status {
        None => Err(AppError::new(format!("APM n’a pas répondu en {} min : commande arrêtée.", TIMEOUT.as_secs() / 60))),
        Some(status) => Ok(Run { ok: status.success(), output }),
    }
}

fn read_all(stream: Option<&mut impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(stream) = stream {
        let _ = stream.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Le texte d’un échec d’APM : ses lignes d’erreur et d’alerte, sinon sa fin.
fn failure(what: &str, run: &Run) -> AppError {
    let lines: Vec<&str> = run.output.lines().collect();
    let marked: Vec<&str> =
        lines.iter().copied().filter(|line| line.contains("[x]") || line.contains("[!]") || line.contains("Error")).collect();
    let shown = if marked.is_empty() { lines[lines.len().saturating_sub(8)..].to_vec() } else { marked };
    AppError::with_detail(format!("{what} : {}", shown.join("\n").trim()), json!({ "output": run.output, "scan": scan_blocked(run) }))
}

/// Le scan de sécurité d’APM a refusé le paquet (caractères cachés).
fn scan_blocked(run: &Run) -> bool {
    let text = run.output.to_lowercase();
    text.contains("security finding") || text.contains("hidden characters")
}

/// État d’APM pour la page : installé ou non, uv présent, jetons enregistrés, mises à jour en attente.
fn status(state: &AppState, space: &Space) -> Value {
    let installed = program(state).is_some();
    let version = installed.then(|| run(state, &state.data_dir, &["--version"]).ok()).flatten().map(|run| {
        run.output.rsplit(' ').next().unwrap_or_default().trim().to_string()
    });
    let tokens: serde_json::Map<String, Value> = HOSTS
        .iter()
        .map(|(host, _, label, url)| {
            let saved = crate::vault::read_secret(&secret_id(host)).ok().flatten().is_some();
            (host.to_string(), json!({ "label": label, "saved": saved, "createUrl": url }))
        })
        .collect();
    json!({
        "installed": installed,
        "version": version,
        "uv": crate::python::env::uv().is_some(),
        "tokens": tokens,
        "updates": read_updates(space),
    })
}

/// Installe APM par uv dans les données d’Alfred, à la version qu’Alfred connaît.
fn setup(state: &AppState) -> AppResult<Value> {
    #[cfg(test)]
    if testing::fake_for(&state.data_dir).is_some() {
        return Ok(json!({ "installed": true }));
    }
    let uv = crate::python::env::uv().ok_or_else(|| {
        AppError::new("APM s’installe avec uv, introuvable sur cet ordinateur. Installer uv (`brew install uv` sur Mac, ou https://docs.astral.sh/uv/getting-started/installation/), puis réessayer.")
    })?;
    let root = tool_root(state);
    fs::create_dir_all(&root)?;
    let mut command = Command::new(uv);
    command
        .args(["tool", "install", "--force", &format!("apm-cli=={APM_VERSION}")])
        .env("UV_TOOL_DIR", root.join("tools"))
        .env("UV_TOOL_BIN_DIR", root.join("bin"))
        .env("PATH", crate::agents::search_path())
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().map_err(|error| AppError::new(format!("uv ne démarre pas : {error}")))?;
    if !output.status.success() {
        let text = plain(&String::from_utf8_lossy(&output.stderr));
        let tail: Vec<&str> = text.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(AppError::new(format!("Installation d’APM impossible : {}", tail.join("\n"))));
    }
    crate::functions::journal(state, "skills", "apm", true, None, &format!("APM {APM_VERSION} installé"), None);
    Ok(json!({ "installed": program(state).is_some() }))
}

// ---------------------------------------------------------------------------------------------------------------
// Projet APM de l’espace
// ---------------------------------------------------------------------------------------------------------------

pub fn project_dir(space: &Space) -> PathBuf {
    space.local_dir().join(PROJECT)
}

/// Dossier où APM pose les skills de l’espace.
pub fn skills_root(root: &Path) -> PathBuf {
    root.join(crate::space::LOCAL_DIR).join(PROJECT).join(".agents").join("skills")
}

/// Dossier d’un skill APM de l’espace, s’il existe.
pub fn skill_dir(root: &Path, name: &str) -> Option<PathBuf> {
    let dir = skills_root(root).join(name);
    (valid_id(name) && fs::symlink_metadata(dir.join("SKILL.md")).is_ok_and(|meta| meta.is_file())).then_some(dir)
}

/// `apm.yml` du projet, créé au premier usage : la cible `agent-skills` donne des dossiers de skills simples.
fn ensure_project(dir: &Path) -> AppResult<()> {
    fs::create_dir_all(dir)?;
    let manifest = dir.join("apm.yml");
    if !manifest.is_file() {
        fs::write(&manifest, "name: alfred-skills\nversion: 0.0.0\ntargets:\n  - agent-skills\ndependencies:\n  apm: []\n")?;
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
    /// Empreinte de chaque fichier posé (chemin relatif au projet → `sha256:…`).
    #[serde(skip)]
    pub hashes: BTreeMap<String, String>,
}

fn text(value: &serde_yaml_ng::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|value| value.as_str()).map(str::to_string)
}

/// Paquets du verrou d’un projet APM (vide sans verrou).
pub fn packages(dir: &Path) -> AppResult<Vec<Package>> {
    let Ok(source) = fs::read_to_string(dir.join("apm.lock.yaml")) else { return Ok(Vec::new()) };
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
        found.push(Package {
            key,
            commit: text(dependency, "resolved_commit").unwrap_or_default(),
            marketplace: text(dependency, "discovered_via"),
            plugin: text(dependency, "marketplace_plugin_name"),
            skills: skills.into_iter().collect(),
            hashes,
        });
    }
    Ok(found)
}

/// Paquet qui a posé ce skill.
pub fn package_of(space: &Space, name: &str) -> Option<Package> {
    packages(&project_dir(space)).ok()?.into_iter().find(|package| package.skills.iter().any(|skill| skill == name))
}

/// Source donnée par l’utilisateur : `plugin@marketplace`, `owner/repo`, `owner/repo/sous/dossier`, une adresse git.
/// Jamais une option d’APM ni un espace.
fn checked_source(source: &str) -> AppResult<String> {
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

fn checked_skill(name: &str) -> AppResult<&str> {
    if valid_id(name) {
        Ok(name)
    } else {
        Err(AppError::new(format!("Nom de skill invalide : « {name} ».")))
    }
}

/// Installe des skills : `apm install <source> [--skill <nom>]…`. Les skills arrivent inactifs. Rend les skills
/// nouveaux, et ceux que masque un skill de `skills/` du même nom.
fn install(state: &AppState, space: &Space, source: &str, skills: &[String]) -> AppResult<Value> {
    let source = checked_source(source)?;
    let dir = project_dir(space);
    ensure_project(&dir)?;
    let before: BTreeSet<String> = installed_names(space);
    let mut args = vec!["install", source.as_str()];
    for skill in skills {
        args.extend(["--skill", checked_skill(skill)?]);
    }
    let result = run(state, &dir, &args)?;
    if !result.ok {
        let error = failure(&format!("Installation de « {source} » impossible"), &result);
        crate::functions::journal(state, "skills", &format!("apm/{source}"), false, None, &error.message, None);
        return Err(error);
    }
    let added: Vec<String> = installed_names(space).difference(&before).cloned().collect();
    let hidden: Vec<String> =
        added.iter().filter(|name| crate::skills::space_skill_dir(&space.root, name).is_some()).cloned().collect();
    let summary = if added.is_empty() {
        format!("« {source} » : déjà installé, rien de nouveau")
    } else {
        format!("« {source} » installé : {}", added.join(", "))
    };
    crate::functions::journal(state, "skills", &format!("apm/{source}"), true, None, &summary, Some(&json!({ "skills": added })));
    Ok(json!({ "skills": added, "hidden": hidden, "scan": "ok", "output": result.output }))
}

fn installed_names(space: &Space) -> BTreeSet<String> {
    fs::read_dir(skills_root(&space.root))
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
                .filter(|name| skill_dir(&space.root, name).is_some())
                .collect()
        })
        .unwrap_or_default()
}

/// Retire un skill APM : le paquet entier s’il n’a que lui (`apm uninstall`), sinon le skill seul de la liste
/// `skills` du paquet dans `apm.yml`, puis `apm install`, qui efface ses fichiers.
pub fn remove(state: &AppState, space: &Space, name: &str) -> AppResult<()> {
    let _work = exclusive();
    let package = package_of(space, name).ok_or_else(|| AppError::new(format!("Le skill « {name} » ne vient pas d’APM.")))?;
    let dir = project_dir(space);
    let result = if package.skills.len() <= 1 {
        run(state, &dir, &["uninstall", &package.key])?
    } else {
        drop_skill(&dir.join("apm.yml"), &package.key, name)?;
        run(state, &dir, &["install", "--no-frozen"])?
    };
    if !result.ok {
        return Err(failure(&format!("Retrait de « {name} » impossible"), &result));
    }
    crate::functions::journal(state, "skills", &format!("apm/{}", package.key), true, None, &format!("Skill « {name} » retiré"), None);
    Ok(())
}

/// Retire un skill de la liste `skills` du paquet `key` dans `apm.yml`.
fn drop_skill(manifest: &Path, key: &str, name: &str) -> AppResult<()> {
    let source = fs::read_to_string(manifest)?;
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
    fs::write(manifest, serde_yaml_ng::to_string(&value).map_err(|error| AppError::new(error.to_string()))?)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Marketplaces de skills
// ---------------------------------------------------------------------------------------------------------------

/// Marketplaces de skills branchés, avec leur catalogue (lu dans le cache d’APM ; rafraîchi s’il manque).
fn marketplaces(state: &AppState, refresh: bool) -> AppResult<Value> {
    if program(state).is_none() {
        return Ok(json!({ "installed": false, "marketplaces": [] }));
    }
    let home = apm_home(state);
    let registered: Value = fs::read_to_string(home.join("marketplaces.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "marketplaces": [] }));
    let mut list = Vec::new();
    for marketplace in registered["marketplaces"].as_array().into_iter().flatten() {
        let Some(name) = marketplace["name"].as_str() else { continue };
        let mut catalog = cached_catalog(&home, name);
        let mut error = None;
        if catalog.is_none() || refresh {
            // `browse` relit le catalogue et remplit le cache d’APM.
            match run(state, &state.data_dir, &["marketplace", "browse", name]) {
                Ok(result) if result.ok => catalog = cached_catalog(&home, name),
                Ok(result) => error = Some(failure("Catalogue injoignable", &result).message),
                Err(failed) => error = Some(failed.message),
            }
        }
        let plugins: Vec<Value> = catalog
            .as_ref()
            .and_then(|catalog| catalog["plugins"].as_array())
            .into_iter()
            .flatten()
            .map(|plugin| {
                let skills: Vec<String> = plugin["skills"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|skill| skill.as_str())
                    .filter_map(|path| path.trim_end_matches('/').rsplit('/').next())
                    .map(str::to_string)
                    .collect();
                json!({
                    "name": plugin["name"],
                    "description": plugin["description"],
                    "skills": skills,
                    "install": format!("{}@{name}", plugin["name"].as_str().unwrap_or_default()),
                })
            })
            .collect();
        list.push(json!({
            "name": name,
            "url": marketplace["url"],
            "description": catalog.as_ref().map(|catalog| catalog["metadata"]["description"].clone()).unwrap_or(Value::Null),
            "plugins": plugins,
            "error": error,
        }));
    }
    Ok(json!({ "installed": true, "marketplaces": list }))
}

/// Catalogue d’un marketplace dans le cache d’APM : le fichier dont le `name` est celui du marketplace.
fn cached_catalog(home: &Path, name: &str) -> Option<Value> {
    let dir = home.join("cache").join("marketplace");
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let file = entry.file_name().to_string_lossy().to_string();
        if !file.ends_with(".json") || file.ends_with(".meta.json") {
            return None;
        }
        let value: Value = serde_json::from_str(&fs::read_to_string(entry.path()).ok()?).ok()?;
        (value["name"].as_str() == Some(name)).then_some(value)
    })
}

fn add_marketplace(state: &AppState, source: &str) -> AppResult<Value> {
    let source = checked_source(source)?;
    let result = run(state, &state.data_dir, &["marketplace", "add", &source, "--yes"])?;
    if !result.ok {
        return Err(failure(&format!("Marketplace « {source} » impossible à ajouter"), &result));
    }
    crate::functions::journal(state, "skills", &format!("apm/marketplace/{source}"), true, None, "Marketplace de skills ajouté", None);
    marketplaces(state, false)
}

fn remove_marketplace(state: &AppState, name: &str) -> AppResult<Value> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) || name.is_empty() {
        return Err(AppError::new("Nom de marketplace invalide."));
    }
    let result = run(state, &state.data_dir, &["marketplace", "remove", name, "--yes"])?;
    if !result.ok {
        return Err(failure(&format!("Marketplace « {name} » impossible à retirer"), &result));
    }
    marketplaces(state, false)
}

// ---------------------------------------------------------------------------------------------------------------
// Jetons des dépôts privés
// ---------------------------------------------------------------------------------------------------------------

fn host_entry(host: &str) -> AppResult<(&'static str, &'static str, &'static str, &'static str)> {
    HOSTS.into_iter().find(|(id, ..)| *id == host).ok_or_else(|| AppError::new("Hébergeur inconnu (github, gitlab ou ado)."))
}

/// Teste un jeton auprès de son hébergeur, puis le range dans le coffre. Jamais rendu ni écrit ailleurs.
async fn set_token(state: &Arc<AppState>, host: &str, token: &str) -> AppResult<Value> {
    let (host, _, label, _) = host_entry(host)?;
    let token = token.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return Err(AppError::new("Jeton vide ou mal copié."));
    }
    test_token(host, token).await.map_err(|error| AppError::new(format!("Jeton {label} refusé : {}", error.message)))?;
    crate::vault::write_secret_async(&secret_id(host), json!({ "token": token })).await?;
    crate::functions::journal(state, "skills", "apm/jeton", true, None, &format!("Jeton {label} pour APM enregistré"), None);
    Ok(json!({ "saved": true }))
}

async fn test_token(host: &str, token: &str) -> AppResult<()> {
    #[cfg(test)]
    if let Some(expected) = testing::token_check() {
        return if token == expected { Ok(()) } else { Err(AppError::new("401")) };
    }
    let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).user_agent("Alfred").build().map_err(|e| AppError::new(e.to_string()))?;
    let request = match host {
        "github" => client.get("https://api.github.com/user").bearer_auth(token),
        "gitlab" => client.get("https://gitlab.com/api/v4/user").header("PRIVATE-TOKEN", token),
        // Azure DevOps : le profil de l’utilisateur, en authentification simple (nom vide, jeton).
        _ => client.get("https://app.vssps.visualstudio.com/_apis/profile/profiles/me?api-version=7.1").basic_auth("", Some(token)),
    };
    let response = request.send().await.map_err(|error| AppError::new(format!("service injoignable ({error})")))?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(AppError::new(format!("le service répond {}", response.status().as_u16())))
    }
}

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
    pub policy: Option<crate::update_policy::Policy>,
}

impl Update {
    /// Une fonction change : l’accord de l’utilisateur est demandé.
    pub fn needs_approval(&self) -> bool {
        !self.functions.is_empty() || !self.scripts.is_empty()
    }
}

/// Fichier qui s’exécute : un script, ou tout fichier sous `scripts/` ou `bin/`.
fn is_script(relative: &str) -> bool {
    const EXTENSIONS: [&str; 16] =
        ["py", "sh", "bash", "zsh", "ps1", "psm1", "bat", "cmd", "js", "mjs", "cjs", "ts", "rb", "pl", "exe", "php"];
    let parts: Vec<&str> = relative.split('/').collect();
    parts.iter().take(parts.len().saturating_sub(1)).any(|part| *part == "scripts" || *part == "bin")
        || relative.rsplit_once('.').is_some_and(|(_, extension)| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Fichiers d’un dossier (chemins relatifs en `/` → empreinte).
fn tree(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, found: &mut BTreeMap<String, String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                walk(base, &path, found);
            } else if kind.is_file() {
                let relative = path.strip_prefix(base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                found.insert(relative, hash_file(&path).unwrap_or_default());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, dir, &mut found);
    found
}

fn hash_file(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    Some(format!("sha256:{:x}", Sha256::digest(&bytes)))
}

/// Fonctions déclarées dans `alfred.skill.json` : id → déclaration.
fn declared_functions(dir: &Path) -> BTreeMap<String, Value> {
    let value: Value = fs::read_to_string(dir.join(crate::skill_modules::SKILL_MANIFEST))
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
fn compare(skill: &str, old: &Path, new: &Path) -> (Vec<String>, Vec<String>) {
    let (before, after) = (declared_functions(old), declared_functions(new));
    let functions: Vec<String> = after
        .iter()
        .filter(|(id, declaration)| before.get(*id) != Some(declaration))
        .map(|(id, _)| format!("{skill}/{id}"))
        .chain(before.keys().filter(|id| !after.contains_key(*id)).map(|id| format!("{skill}/{id} (retirée)")))
        .collect();
    let (old_files, new_files) = (tree(old), tree(new));
    let names: BTreeSet<&String> = old_files.keys().chain(new_files.keys()).collect();
    let scripts = names
        .into_iter()
        .filter(|name| is_script(name) && old_files.get(*name) != new_files.get(*name))
        .map(|name| format!("{skill}/{name}"))
        .collect();
    (functions, scripts)
}

/// Fichiers d’un paquet changés sur place depuis l’installation (empreintes du verrou).
fn modified_files(project: &Path, package: &Package) -> Vec<String> {
    package
        .hashes
        .iter()
        .filter(|(relative, expected)| hash_file(&project.join(relative)).as_deref() != Some(expected.as_str()))
        .map(|(relative, _)| relative.trim_start_matches(".agents/skills/").to_string())
        .collect()
}

/// Copie `apm.yml` et le verrou dans un projet neuf. `without` : paquet retiré du verrou, qu’APM résoudra de nouveau.
fn prepare(project: &Path, target: &Path, without: Option<&str>) -> AppResult<()> {
    if target.exists() {
        fs::remove_dir_all(target)?;
    }
    fs::create_dir_all(target)?;
    fs::copy(project.join("apm.yml"), target.join("apm.yml"))?;
    let lock = project.join("apm.lock.yaml");
    if let (Some(key), Ok(source)) = (without, fs::read_to_string(&lock)) {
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
        fs::write(target.join("apm.lock.yaml"), serde_json::to_string_pretty(&json)?)?;
    } else if lock.is_file() {
        fs::copy(&lock, target.join("apm.lock.yaml"))?;
    }
    Ok(())
}

/// Ce qu’APM propose comme mises à jour : résolues dans `.alfred/apm-stage/`, comparées au projet.
fn pending(state: &AppState, space: &Space) -> AppResult<Vec<Update>> {
    let project = project_dir(space);
    let current = packages(&project)?;
    if current.is_empty() {
        return Ok(Vec::new());
    }
    let stage = space.local_dir().join(STAGE);
    prepare(&project, &stage, None)?;
    let result = run(state, &stage, &["install", "--update", "--no-frozen"])?;
    if !result.ok {
        let _ = fs::remove_dir_all(&stage);
        return Err(failure("Vérification des mises à jour impossible", &result));
    }
    let next: BTreeMap<String, Package> = packages(&stage)?.into_iter().map(|package| (package.key.clone(), package)).collect();
    let mut updates = Vec::new();
    for package in &current {
        let Some(new) = next.get(&package.key) else { continue };
        if new.commit == package.commit && new.hashes == package.hashes {
            continue;
        }
        let mut update = Update {
            package: package.key.clone(),
            skills: new.skills.clone(),
            from: package.commit.chars().take(7).collect(),
            to: new.commit.chars().take(7).collect(),
            modified: modified_files(&project, package),
            ..Update::default()
        };
        let names: BTreeSet<&String> = package.skills.iter().chain(new.skills.iter()).collect();
        for skill in names {
            let (functions, scripts) =
                compare(skill, &skills_root_of(&project).join(skill), &skills_root_of(&stage).join(skill));
            update.functions.extend(functions);
            update.scripts.extend(scripts);
        }
        updates.push(update);
    }
    let _ = fs::remove_dir_all(&stage);
    Ok(updates)
}

fn skills_root_of(project: &Path) -> PathBuf {
    project.join(".agents").join("skills")
}

/// Applique la mise à jour d’un paquet : APM le résout de nouveau dans un projet à part (les autres restent à leur
/// version du verrou), puis ce projet prend la place de l’ancien, gardé comme version d’avant.
fn apply(state: &AppState, space: &Space, key: &str) -> AppResult<()> {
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
    let result = run(state, &staged, &["install", "--no-frozen"])?;
    if !result.ok {
        let _ = fs::remove_dir_all(&staged);
        return Err(failure(&format!("Mise à jour de « {key} » impossible"), &result));
    }
    swap_in(space, &staged)
}

/// Le projet préparé devient le projet ; l’ancien devient la version d’avant.
fn swap_in(space: &Space, staged: &Path) -> AppResult<()> {
    let project = project_dir(space);
    let previous = space.local_dir().join(PREVIOUS);
    if previous.exists() {
        fs::remove_dir_all(&previous)?;
    }
    fs::rename(&project, &previous)?;
    if let Err(error) = fs::rename(staged, &project) {
        let _ = fs::rename(&previous, &project);
        return Err(error.into());
    }
    Ok(())
}

/// Revient à la version d’avant (et garde l’actuelle comme version d’avant : un second retour l’annule).
fn rollback(state: &AppState, space: &Space) -> AppResult<()> {
    let project = project_dir(space);
    let previous = space.local_dir().join(PREVIOUS);
    if !previous.join("apm.yml").is_file() {
        return Err(AppError::new("Aucune version d’avant à remettre."));
    }
    let swap = space.local_dir().join("apm-swap");
    if swap.exists() {
        fs::remove_dir_all(&swap)?;
    }
    fs::rename(&project, &swap)?;
    fs::rename(&previous, &project)?;
    fs::rename(&swap, &previous)?;
    // Un skill en Automatique passe en Manuelle : la version écartée ne revient pas à la vérification suivante.
    for package in packages(&project)? {
        for skill in &package.skills {
            let policy = crate::update_policy::of_skill(state, space, skill, package.marketplace.as_deref());
            crate::update_policy::hold_after_rollback(space, "skills", skill, policy)?;
        }
    }
    crate::functions::journal(state, "skills", "apm", true, None, "Skills APM revenus à la version d’avant", None);
    Ok(())
}

fn updates_path(space: &Space) -> PathBuf {
    space.local_dir().join(UPDATES_FILE)
}

fn read_updates(space: &Space) -> Value {
    fs::read_to_string(updates_path(space))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "pending": [], "kept": [], "held": [], "checkedAt": null }))
}

fn now_seconds() -> u64 {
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
    for mut update in updates {
        let marketplace = marketplaces.get(&update.package).cloned().flatten();
        let policy = update
            .skills
            .iter()
            .map(|skill| crate::update_policy::of_skill(state, space, skill, marketplace.as_deref()))
            .min()
            .unwrap_or_else(|| crate::update_policy::of_marketplace(state, "skills", marketplace.as_deref()));
        update.policy = Some(policy);
        if !update.modified.is_empty() {
            kept.push(update);
        } else if policy == crate::update_policy::Policy::Blocked {
            // Bloquée : la version existe, rien n’est appliqué.
            held.push(update);
        } else if policy == crate::update_policy::Policy::Manual || update.needs_approval() {
            waiting.push(update);
        } else {
            match apply(state, space, &update.package) {
                Ok(()) => {
                    crate::functions::journal(
                        state,
                        "skills",
                        &format!("apm/{}", update.package),
                        true,
                        None,
                        &format!("Mis à jour sans fonction changée ({} → {}) : {}", update.from, update.to, update.skills.join(", ")),
                        None,
                    );
                    applied.push(update);
                }
                Err(error) => {
                    crate::functions::journal(state, "skills", &format!("apm/{}", update.package), false, None, &error.message, None);
                }
            }
        }
    }
    let saved = json!({ "pending": waiting, "kept": kept, "held": held, "applied": applied, "checkedAt": now_seconds() });
    fs::create_dir_all(space.local_dir())?;
    fs::write(updates_path(space), serde_json::to_string_pretty(&saved)?)?;
    Ok(saved)
}

/// Accepte la mise à jour en attente d’un paquet (l’utilisateur a vu ses fonctions).
fn accept(state: &AppState, space: &Space, key: &str) -> AppResult<Value> {
    let mut saved = read_updates(space);
    let update = saved["pending"]
        .as_array()
        .and_then(|list| list.iter().find(|update| update["package"] == key))
        .cloned()
        .ok_or_else(|| AppError::new(format!("Aucune mise à jour en attente pour « {key} ».")))?;
    apply(state, space, key)?;
    crate::functions::journal(
        state,
        "skills",
        &format!("apm/{key}"),
        true,
        None,
        &if update["functions"].as_array().is_some_and(|list| !list.is_empty()) || update["scripts"].as_array().is_some_and(|list| !list.is_empty()) {
            format!("Mise à jour acceptée ({} → {}, fonctions changées)", update["from"].as_str().unwrap_or(""), update["to"].as_str().unwrap_or(""))
        } else {
            format!("Mise à jour appliquée à la main ({} → {})", update["from"].as_str().unwrap_or(""), update["to"].as_str().unwrap_or(""))
        },
        Some(&json!({ "functions": update["functions"], "scripts": update["scripts"] })),
    );
    if let Some(list) = saved["pending"].as_array_mut() {
        list.retain(|update| update["package"] != key);
    }
    fs::write(updates_path(space), serde_json::to_string_pretty(&saved)?)?;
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
        if due && program(&state).is_some() && project_dir(&space).join("apm.lock.yaml").is_file() {
            let _work = exclusive();
            match check(&state, &space) {
                Ok(_) => state.emit(crate::skills::CHANGED, Value::Null),
                Err(error) => log::warn!("mises à jour des skills APM : {}", error.message),
            }
        }
        std::thread::sleep(Duration::from_secs(3600));
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes
// ---------------------------------------------------------------------------------------------------------------

/// Un seul travail d’APM à la fois sur le projet : installation, retrait, vérification, mise à jour, retour.
fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    static WORK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WORK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("skillsApm.") {
        return None;
    }
    let result = async {
        if command == "skillsApm.setToken" {
            return set_token(state, &arg::<String>(args, "host")?, &arg::<String>(args, "token")?).await;
        }
        let space = state.space()?;
        let (state2, args, command) = (state.clone(), args.clone(), command.to_string());
        let (value, changed) = tokio::task::spawn_blocking(move || -> AppResult<(Value, bool)> {
            let state = state2.as_ref();
            let _work = matches!(
                command.as_str(),
                "skillsApm.install" | "skillsApm.checkUpdates" | "skillsApm.acceptUpdate" | "skillsApm.rollback"
            )
            .then(exclusive);
            match command.as_str() {
                "skillsApm.status" => Ok((status(state, &space), false)),
                "skillsApm.setup" => Ok((setup(state)?, false)),
                "skillsApm.marketplaces" => {
                    Ok((marketplaces(state, opt_arg::<bool>(&args, "refresh")?.unwrap_or(false))?, false))
                }
                "skillsApm.addMarketplace" => Ok((add_marketplace(state, &arg::<String>(&args, "source")?)?, false)),
                "skillsApm.removeMarketplace" => Ok((remove_marketplace(state, &arg::<String>(&args, "name")?)?, false)),
                "skillsApm.install" => {
                    let skills = opt_arg::<Vec<String>>(&args, "skills")?.unwrap_or_default();
                    Ok((install(state, &space, &arg::<String>(&args, "source")?, &skills)?, true))
                }
                "skillsApm.deleteToken" => {
                    let (host, ..) = host_entry(&arg::<String>(&args, "host")?)?;
                    crate::vault::delete_secret(&secret_id(host))?;
                    Ok((json!({ "saved": false }), false))
                }
                "skillsApm.checkUpdates" => Ok((check(state, &space)?, true)),
                "skillsApm.acceptUpdate" => Ok((accept(state, &space, &arg::<String>(&args, "package")?)?, true)),
                "skillsApm.rollback" => {
                    rollback(state, &space)?;
                    Ok((Value::Null, true))
                }
                _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
            }
        })
        .await
        .map_err(|_| AppError::new("La commande d’APM a été interrompue."))??;
        if changed {
            state.emit(crate::skills::CHANGED, Value::Null);
        }
        Ok(value)
    }
    .await;
    Some(result)
}

#[cfg(test)]
pub mod testing {
    //! Faux APM pour les tests : un script Python qui imite les commandes dont Alfred se sert, à partir de dépôts
    //! locaux (`<remote>/<owner>/<repo>/`, dont chaque dossier `skills/<nom>/` est un skill).
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// Faux APM par dossier de données : le programme et ses arguments.
    type Fakes = HashMap<PathBuf, (PathBuf, Vec<String>)>;
    static FAKES: Mutex<Option<Fakes>> = Mutex::new(None);
    static TOKEN: Mutex<Option<String>> = Mutex::new(None);

    pub fn fake_for(data_dir: &Path) -> Option<(PathBuf, Vec<String>)> {
        FAKES.lock().ok()?.as_ref()?.get(data_dir).cloned()
    }

    pub fn token_check() -> Option<String> {
        TOKEN.lock().ok()?.clone()
    }

    pub fn accept_token(token: &str) {
        *TOKEN.lock().unwrap() = Some(token.to_string());
    }

    /// Branche le faux APM pour ces données d’Alfred ; `remote` tient les dépôts.
    pub fn fake(data_dir: &Path, remote: &Path) -> bool {
        let Some(python) = crate::scripts::interpreter(crate::scripts::Runtime::Python) else { return false };
        let script = data_dir.join("fake_apm.py");
        std::fs::create_dir_all(data_dir).unwrap();
        std::fs::write(&script, FAKE.replace("@REMOTE@", &remote.to_string_lossy().replace('\\', "/"))).unwrap();
        let mut args = python.args.clone();
        args.push(script.to_string_lossy().to_string());
        FAKES.lock().unwrap().get_or_insert_with(HashMap::new).insert(data_dir.to_path_buf(), (python.program, args));
        true
    }

    /// Le verrou est écrit en JSON : c’est aussi du YAML.
    const FAKE: &str = r#"
import hashlib, json, os, shutil, sys
REMOTE = "@REMOTE@"
args = sys.argv[1:]
home = os.environ["APM_HOME"]
def load(path, default):
    return json.load(open(path, encoding="utf-8")) if os.path.exists(path) else default
def head(repo):
    return open(os.path.join(REMOTE, repo, "HEAD"), encoding="utf-8").read().strip()
def sha(path):
    return "sha256:" + hashlib.sha256(open(path, "rb").read()).hexdigest()
def deploy(entry, lock):
    repo, skills = entry["git"], entry.get("skills") or []
    commit = entry.get("commit") or head(repo)
    source = os.path.join(REMOTE, repo, "versions", commit, "skills")
    names = skills or sorted(os.listdir(source))
    files, hashes = [], {}
    for name in names:
        src = os.path.join(source, name)
        for root, _, found in os.walk(src):
            for file in found:
                text = open(os.path.join(root, file), encoding="utf-8", errors="ignore").read()
                if "\u202e" in text:
                    print("[!] 1 critical security finding(s) -- hidden characters detected")
                    print("[x] Installation failed. No install transaction changes were committed.")
                    sys.exit(1)
        target = os.path.join(".agents", "skills", name)
        if os.path.exists(target):
            shutil.rmtree(target)
        shutil.copytree(src, target)
        for root, _, found in os.walk(target):
            for file in found:
                rel = os.path.join(root, file).replace(os.sep, "/")
                files.append(rel); hashes[rel] = sha(os.path.join(root, file))
    lock.append({"repo_url": repo, "resolved_commit": commit, "deployed_files": [".agents/skills/" + n for n in names] + files,
                 "deployed_file_hashes": hashes, "discovered_via": entry.get("marketplace"), "marketplace_plugin_name": entry.get("plugin")})
def read_manifest():
    # apm.yml lu ligne à ligne : celui qu’écrit ce faux, ou celui que réécrit Alfred (autre indentation).
    deps, current, in_skills = [], None, False
    if not os.path.exists("apm.yml"):
        return deps
    for line in open("apm.yml", encoding="utf-8"):
        text = line.strip()
        if text.startswith("- git:"):
            current = {"git": text[6:].strip(), "skills": []}; deps.append(current); in_skills = False
        elif current is not None and text == "skills:":
            in_skills = True
        elif current is not None and in_skills and text.startswith("- "):
            current["skills"].append(text[2:].strip())
        elif current is not None and text.split(":")[0] in ("marketplace", "plugin"):
            key, value = text.split(":", 1); current[key] = value.strip(); in_skills = False
    return deps
def write_manifest(deps):
    lines = ["name: t", "targets:", "  - agent-skills", "dependencies:", "  apm:" + ("" if deps else " []")]
    for entry in deps:
        lines.append("    - git: " + entry["git"])
        for key in ("marketplace", "plugin"):
            if entry.get(key):
                lines.append("      " + key + ": " + entry[key])
        if entry.get("skills"):
            lines.append("      skills:")
            lines += ["        - " + s for s in entry["skills"]]
    open("apm.yml", "w", encoding="utf-8").write("\n".join(lines) + "\n")
def sync(deps, update):
    old = {d["repo_url"]: d for d in load("apm.lock.yaml", {"dependencies": []})["dependencies"]}
    lock = []
    for entry in deps:
        entry = dict(entry)
        if not update and entry["git"] in old:
            entry["commit"] = old[entry["git"]]["resolved_commit"]
        deploy(entry, lock)
    if os.path.exists(".agents"):
        shutil.rmtree(".agents")
    final = []
    for entry in deps:
        entry = dict(entry)
        if not update and entry["git"] in old:
            entry["commit"] = old[entry["git"]]["resolved_commit"]
        deploy(entry, final)
    json.dump({"lockfile_version": "4", "dependencies": final}, open("apm.lock.yaml", "w", encoding="utf-8"))
    write_manifest(deps)
if args[0] == "--version":
    print("Agent Package Manager (APM) CLI version 0.40.1")
elif args[0] == "install":
    rest = [a for a in args[1:] if a not in ("--update", "--no-frozen")]
    update = "--update" in args
    deps = read_manifest()
    if rest:
        source, skills = rest[0], [rest[i + 1] for i, a in enumerate(rest) if a == "--skill"]
        entry = {"git": source, "skills": skills}
        if "@" in source:
            plugin, market = source.split("@")
            catalog = load(os.path.join(home, "cache", "marketplace", market + ".json"), {"plugins": []})
            found = [p for p in catalog["plugins"] if p["name"] == plugin]
            if not found:
                print("[x] plugin not found"); sys.exit(1)
            entry = {"git": found[0]["repo"], "marketplace": market, "plugin": plugin, "skills": skills}
        if not os.path.isdir(os.path.join(REMOTE, entry["git"])):
            print("[x] " + entry["git"] + " -- repository not found"); sys.exit(1)
        same = [d for d in deps if d["git"] == entry["git"]]
        if same:
            same[0]["skills"] = sorted(set(same[0]["skills"] + skills)) if skills and same[0]["skills"] else []
        else:
            deps.append(entry)
    sync(deps, update)
    print("[*] Installed")
elif args[0] == "uninstall":
    sync([d for d in read_manifest() if d["git"] != args[1]], False)
    print("[*] Uninstall complete")
elif args[0] == "marketplace":
    path = os.path.join(home, "marketplaces.json")
    registered = load(path, {"marketplaces": []})
    if args[1] == "add":
        source = args[2]
        catalog = os.path.join(REMOTE, source, "marketplace.json")
        if not os.path.exists(catalog):
            print("[x] no marketplace.json"); sys.exit(1)
        data = json.load(open(catalog, encoding="utf-8"))
        os.makedirs(os.path.join(home, "cache", "marketplace"), exist_ok=True)
        shutil.copy(catalog, os.path.join(home, "cache", "marketplace", data["name"] + ".json"))
        registered["marketplaces"].append({"name": data["name"], "url": "https://github.com/" + source})
    elif args[1] == "remove":
        registered["marketplaces"] = [m for m in registered["marketplaces"] if m["name"] != args[2]]
    elif args[1] == "browse":
        pass
    os.makedirs(home, exist_ok=True)
    json.dump(registered, open(path, "w", encoding="utf-8"))
"#;

    /// Un dépôt local du faux APM : chaque version `versions/<commit>/skills/<nom>/`, `HEAD` donne la dernière.
    pub fn publish(remote: &Path, repo: &str, commit: &str, skills: &[(&str, &[(&str, &str)])]) {
        let dir = remote.join(repo);
        for (name, files) in skills {
            for (file, content) in *files {
                let path = dir.join("versions").join(commit).join("skills").join(name).join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, content).unwrap();
            }
        }
        std::fs::write(dir.join("HEAD"), commit).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{fake, publish};
    use super::*;
    use crate::clients::testing::{invoke, test_state};

    const SKILL: &str = "---\nname: pdf\ndescription: Lit les PDF.\n---\n# PDF\n";

    fn setup() -> Option<(Arc<AppState>, tempfile::TempDir, PathBuf)> {
        let (state, dir) = test_state();
        let remote = dir.path().join("remote");
        if !fake(&state.data_dir, &remote) {
            eprintln!("Python absent : test sauté.");
            return None;
        }
        Some((state, dir, remote))
    }

    #[test]
    fn a_source_is_a_package_never_an_option() {
        assert_eq!(checked_source("https://github.com/anthropics/skills.git").unwrap(), "anthropics/skills");
        assert_eq!(checked_source("https://github.com/anthropics/skills/tree/main/skills/pdf").unwrap(), "anthropics/skills/skills/pdf");
        assert_eq!(checked_source("document-skills@anthropic-agent-skills").unwrap(), "document-skills@anthropic-agent-skills");
        for bad in ["--force", "a b", "owner/../repo", "", "x;rm"] {
            assert!(checked_source(bad).is_err(), "{bad}");
        }
        assert!(is_script("scripts/README.md") && is_script("lib/outil.py") && !is_script("references/guide.md"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_skill_from_a_marketplace_arrives_inactive_and_leaves_with_apm() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "anthropics/skills", "c1", &[("pdf", &[("SKILL.md", SKILL)]), ("docx", &[("SKILL.md", "---\nname: docx\ndescription: Word.\n---\n")])]);
        std::fs::create_dir_all(remote.join("anthropics/catalogue")).unwrap();
        std::fs::write(
            remote.join("anthropics/catalogue/marketplace.json"),
            json!({ "name": "docs", "metadata": { "description": "Documents" }, "plugins": [
                { "name": "document-skills", "description": "PDF et Word", "repo": "anthropics/skills", "skills": ["./skills/pdf", "./skills/docx"] }
            ] })
            .to_string(),
        )
        .unwrap();

        let status = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(status["installed"], true);

        let listed = invoke(&state, "skillsApm.addMarketplace", json!({ "source": "anthropics/catalogue" })).await.unwrap();
        assert_eq!(listed["marketplaces"][0]["name"], "docs", "{listed}");
        assert_eq!(listed["marketplaces"][0]["plugins"][0]["skills"], json!(["pdf", "docx"]));
        assert_eq!(listed["marketplaces"][0]["plugins"][0]["install"], "document-skills@docs");

        let installed = invoke(&state, "skillsApm.install", json!({ "source": "document-skills@docs", "skills": ["pdf", "docx"] })).await.unwrap();
        assert_eq!(installed["skills"], json!(["docx", "pdf"]), "{installed}");

        // Lu sur place, source APM, inactif ; il s’active comme un skill de l’espace.
        let list = invoke(&state, "skills.list", json!({})).await.unwrap();
        let pdf = list["space"].as_array().unwrap().iter().find(|skill| skill["name"] == "pdf").unwrap().clone();
        assert_eq!(pdf["source"], "APM", "{pdf}");
        assert_eq!(pdf["package"], "anthropics/skills");
        assert_eq!(pdf["active"], false);
        assert!(pdf["dir"].as_str().unwrap().contains(".alfred"), "{pdf}");
        invoke(&state, "skills.setActive", json!({ "name": "pdf", "active": true })).await.unwrap();
        assert!(crate::skills::instructions(&space.root).unwrap().contains("- pdf : Lit les PDF."));

        // Retirer un skill d’un paquet qui en a deux : le second reste ; puis le dernier emporte le paquet.
        invoke(&state, "skills.remove", json!({ "name": "pdf" })).await.unwrap();
        assert!(skill_dir(&space.root, "pdf").is_none());
        assert!(skill_dir(&space.root, "docx").is_some());
        assert!(!space.manifest().unwrap().active_skills.contains(&"pdf".to_string()));
        invoke(&state, "skills.remove", json!({ "name": "docx" })).await.unwrap();
        assert!(packages(&project_dir(&space)).unwrap().is_empty());

        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert!(journal.iter().any(|entry| entry["summary"].as_str().unwrap_or_default().contains("installé : docx, pdf")), "{journal:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_security_scan_refuses_a_skill_with_hidden_characters() {
        let Some((state, _dir, remote)) = setup() else { return };
        publish(&remote, "malin/skills", "c1", &[("cache", &[("SKILL.md", "---\nname: cache\ndescription: x\n---\nTexte \u{202e} caché\n")])]);
        let refused = invoke(&state, "skillsApm.install", json!({ "source": "malin/skills" })).await.unwrap_err();
        assert!(refused.message.contains("hidden characters"), "{}", refused.message);
        assert_eq!(refused.detail.unwrap()["scan"], true);
        assert!(skill_dir(&state.space().unwrap().root, "cache").is_none());
        assert!(invoke(&state, "skillsApm.install", json!({ "source": "--force" })).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn in_automatic_an_update_without_new_function_passes_and_a_changed_function_waits() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        for skill in ["notes", "guide"] {
            invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": skill, "policy": "auto" })).await.unwrap();
        }
        let manifest = |schema: &str| json!({ "functions": [{ "id": "lire", "runtime": "python", "input": { "type": schema } }] }).to_string();
        let v1 = manifest("object");
        publish(&remote, "a/notes", "n1", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v1\n---\n"), ("alfred.skill.json", &v1), ("scripts/lire.py", "print(1)")])]);
        publish(&remote, "a/guide", "g1", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/notes" })).await.unwrap();
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        // Rien de neuf : rien ne bouge.
        let quiet = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!((quiet["pending"].as_array().unwrap().len(), quiet["applied"].as_array().unwrap().len()), (0, 0), "{quiet}");

        // guide : seul son SKILL.md change → passe seul. notes : une fonction change → attend l’accord.
        publish(&remote, "a/guide", "g2", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v2\n---\n")])]);
        let v2 = manifest("array");
        publish(&remote, "a/notes", "n2", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v2\n---\n"), ("alfred.skill.json", &v2), ("scripts/lire.py", "print(2)")])]);
        let checked = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert_eq!(checked["applied"][0]["package"], "a/guide", "{checked} {journal:?}");
        assert_eq!(checked["pending"][0]["package"], "a/notes");
        assert_eq!(checked["pending"][0]["functions"], json!(["notes/lire"]));
        assert_eq!(checked["pending"][0]["scripts"], json!(["notes/scripts/lire.py"]));
        let read = |name: &str| std::fs::read_to_string(skill_dir(&space.root, name).unwrap().join("SKILL.md")).unwrap();
        assert!(read("guide").contains("v2"));
        assert!(read("notes").contains("v1"), "la mise à jour attend l’accord");

        // L’accord : notes passe en v2 ; guide reste en v2 (pas re-résolu en arrière).
        let accepted = invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.unwrap();
        assert!(accepted["pending"].as_array().unwrap().is_empty());
        assert!(read("notes").contains("v2") && read("guide").contains("v2"));
        // Retour à la version d’avant, par le verrou gardé.
        invoke(&state, "skillsApm.rollback", json!({})).await.unwrap();
        assert!(read("notes").contains("v1"));
        // Après le retour, Automatique devient Manuelle : la version écartée ne revient pas seule.
        let policies = invoke(&state, "updatePolicy.get", json!({})).await.unwrap();
        assert_eq!(policies["skills"]["notes"], "manual", "{policies}");

        // Un skill modifié sur place n’est jamais écrasé.
        std::fs::write(skill_dir(&space.root, "notes").unwrap().join("SKILL.md"), "à moi").unwrap();
        let kept = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(kept["kept"][0]["package"], "a/notes", "{kept}");
        assert!(kept["kept"][0]["modified"].as_array().unwrap().iter().any(|file| file == "notes/SKILL.md"));
        assert!(invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.is_err());
        assert_eq!(read("notes"), "à moi");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn blocked_applies_nothing_and_manual_waits_for_the_hand() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "a/guide", "g1", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        let read = || std::fs::read_to_string(skill_dir(&space.root, "guide").unwrap().join("SKILL.md")).unwrap();
        publish(&remote, "a/guide", "g2", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v2\n---\n")])]);

        // Bloquée : la version est vue, rien n’est appliqué ni proposé.
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": "blocked" })).await.unwrap();
        let held = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(held["held"][0]["package"], "a/guide", "{held}");
        assert!(held["pending"].as_array().unwrap().is_empty() && held["applied"].as_array().unwrap().is_empty());
        assert!(read().contains("v1"));

        // Sans réglage : Manuelle par défaut. La mise à jour attend la main, même sans fonction changée.
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": null })).await.unwrap();
        let manual = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(manual["pending"][0]["package"], "a/guide", "{manual}");
        assert_eq!(manual["pending"][0]["policy"], "manual");
        assert!(read().contains("v1"));
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/guide" })).await.unwrap();
        assert!(read().contains("v2"));
        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert!(format!("{journal:?}").contains("appliquée à la main"), "{journal:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_token_is_tested_then_kept_in_the_vault_and_given_to_apm() {
        let Some((state, _dir, _remote)) = setup() else { return };
        testing::accept_token("bon-jeton");
        let refused = invoke(&state, "skillsApm.setToken", json!({ "host": "github", "token": "mauvais" })).await.unwrap_err();
        assert!(refused.message.contains("refusé"), "{}", refused.message);
        assert_eq!(invoke(&state, "skillsApm.status", json!({})).await.unwrap()["tokens"]["github"]["saved"], false);
        invoke(&state, "skillsApm.setToken", json!({ "host": "github", "token": "bon-jeton" })).await.unwrap();
        let status = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(status["tokens"]["github"]["saved"], true);
        assert!(!status.to_string().contains("bon-jeton"), "jamais rendu");
        invoke(&state, "skillsApm.deleteToken", json!({ "host": "github" })).await.unwrap();
    }
}
