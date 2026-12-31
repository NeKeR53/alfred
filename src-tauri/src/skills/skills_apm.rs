//! Skills APM : Alfred télécharge des skills par APM (Agent Package Manager de Microsoft, `apm-cli`), depuis un
//! marketplace de skills APM ou l’adresse d’un dépôt.
//!
//! - APM est installé par uv dans les données d’Alfred (`<données>/apm/`), jamais pour tout le poste : seul l’outil
//!   est partagé entre les espaces. Sa maison (`APM_HOME` : marketplaces branchés, leurs catalogues, caches) est à
//!   chaque espace, dans `.alfred/apm-home/` : chaque espace a ses marketplaces de skills (APM n’en déclare pas dans
//!   `apm.yml` côté consommateur ; son bloc `marketplace:` sert à publier).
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

use crate::marketplace::api::{Policy, UpdatePolicies};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::{valid_id, Space};
use crate::kernel::state::AppState;

/// Version d’apm-cli installée par Alfred : celle qu’il connaît.
pub const APM_VERSION: &str = "0.40.1";
/// Dossiers de `.alfred/` : le projet APM, le projet où se prépare une mise à jour, la version d’avant.
const PROJECT: &str = "apm";
const STAGE: &str = "apm-stage";
const PREVIOUS: &str = "apm-previous";
/// Le projet remplacé par une installation, le temps de l’échange : ce n’est pas une version d’avant.
const REPLACED: &str = "apm-replaced";
/// Mises à jour en attente d’accord, et date de la dernière vérification.
const UPDATES_FILE: &str = "apm-updates.json";
/// Une commande d’APM qui ne finit pas (réseau bloqué) est arrêtée.
const TIMEOUT: Duration = Duration::from_secs(600);
/// L’installation d’APM par uv (téléchargement de Python et d’apm-cli) : arrêtée passé ce délai.
const SETUP_TIMEOUT: Duration = Duration::from_secs(300);
/// Après l’arrêt d’un arbre, le temps laissé aux sorties pour se fermer : un descendant qui les garderait ouvertes ne
/// retient pas la réponse.
const DRAIN: Duration = Duration::from_secs(2);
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

/// Maison d’APM hors de tout espace (sa version, son installation) : rien n’y est branché.
fn apm_home(state: &AppState) -> PathBuf {
    tool_root(state).join("home")
}

const SPACE_HOME: &str = "apm-home";

/// Maison d’APM d’un espace : ses marketplaces de skills et leurs catalogues.
pub fn space_home(space: &Space) -> PathBuf {
    space.local_dir().join(SPACE_HOME)
}

/// Maison d’APM pour une commande lancée dans `cwd` : celle de l’espace dont `cwd` est un dossier local (le projet
/// APM, un projet à part, ou `.alfred/` lui-même), sinon celle d’Alfred.
fn home_for(state: &AppState, cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == crate::kernel::space::LOCAL_DIR))
        .map(|local| local.join(SPACE_HOME))
        .unwrap_or_else(|| apm_home(state))
}

/// Version la plus ancienne d’APM dont Alfred connaît les commandes et le verrou.
pub const APM_MINIMUM: &str = "0.40.0";
/// Chemin d’APM réglé par l’utilisateur, dans les données d’Alfred.
const PATH_FILE: &str = "program.txt";

/// D’où vient l’APM utilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// Chemin réglé dans Alfred.
    Configured,
    /// APM installé sur le poste par l’utilisateur (PATH ou dossier habituel d’un installeur).
    Desk,
    /// APM installé par Alfred, pour lui seul (uv, dans ses données).
    Alfred,
}

impl Origin {
    fn key(self) -> &'static str {
        match self {
            Origin::Configured => "configured",
            Origin::Desk => "desk",
            Origin::Alfred => "alfred",
        }
    }
}

/// Dossiers où les installeurs d’APM posent `apm`, en plus du PATH : script officiel et uv/pipx (`~/.local/bin`),
/// Homebrew, Scoop, et le dossier des programmes de l’utilisateur sous Windows.
fn desk_dirs(windows: bool, env: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = env(if windows { "USERPROFILE" } else { "HOME" }).map(PathBuf::from) {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".apm").join("bin"));
        if windows {
            dirs.push(home.join("scoop").join("shims"));
        }
    }
    if windows {
        if let Some(local) = env("LOCALAPPDATA").map(PathBuf::from) {
            dirs.push(local.join("Programs").join("apm"));
            dirs.push(local.join("Programs").join("apm").join("bin"));
            dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
        }
    } else {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    dirs
}

/// Choix de l’APM : le chemin réglé s’il existe, puis celui du poste (PATH, puis dossiers habituels), puis celui
/// qu’Alfred a installé pour lui seul.
fn locate(configured: Option<PathBuf>, path: &str, windows: bool, extra: &[PathBuf], own: &Path) -> Option<(PathBuf, Origin)> {
    if let Some(configured) = configured.filter(|file| file.is_file()) {
        return Some((configured, Origin::Configured));
    }
    if let Some(found) = crate::platform::programs::find_program("apm", path, windows, extra) {
        return Some((found, Origin::Desk));
    }
    own.is_file().then(|| (own.to_path_buf(), Origin::Alfred))
}

fn configured_path(state: &AppState) -> Option<PathBuf> {
    let text = fs::read_to_string(tool_root(state).join(PATH_FILE)).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

fn own_program(state: &AppState) -> PathBuf {
    tool_root(state).join("bin").join(if cfg!(windows) { "apm.exe" } else { "apm" })
}

fn located(state: &AppState) -> Option<(PathBuf, Origin)> {
    let windows = cfg!(windows);
    let extra = desk_dirs(windows, |name| std::env::var(name).ok());
    locate(configured_path(state), crate::platform::programs::search_path(), windows, &extra, &own_program(state))
}

/// Programme `apm` et ses premiers arguments. Les tests le remplacent par un faux (`testing::fake`).
fn program(state: &AppState) -> Option<(PathBuf, Vec<String>)> {
    #[cfg(test)]
    if let Some(fake) = testing::fake_for(&state.data_dir) {
        return Some(fake);
    }
    located(state).map(|(bin, _)| (bin, Vec::new()))
}

/// Règle le chemin d’APM (vide : le retire). Le programme doit répondre à `--version`.
fn set_path(state: &AppState, path: &str) -> AppResult<Value> {
    let file = tool_root(state).join(PATH_FILE);
    let path = path.trim().trim_matches('"');
    if path.is_empty() {
        // Un chemin resté sur le disque serait encore utilisé : l’échec remonte.
        crate::kernel::adapters::best_effort::missing_ok(fs::remove_file(&file))?;
        forget_version(state);
        return Ok(json!({ "saved": false }));
    }
    let program = PathBuf::from(path);
    if !program.is_file() {
        let exe = if cfg!(windows) { ".exe" } else { "" };
        return Err(AppError::new(format!("Aucun fichier à « {path} ». Donnez le chemin complet d’apm{exe}.")));
    }
    let mut command = Command::new(&program);
    command.arg("--version").env("NO_COLOR", "1");
    let (status, stdout, stderr) = supervised(state, command, Duration::from_secs(30), "APM")?;
    if !status.success() {
        return Err(AppError::new(format!("Ce programme ne répond pas comme APM : {}", plain(&format!("{stdout}\n{stderr}")))));
    }
    fs::create_dir_all(tool_root(state))?;
    fs::write(&file, path)?;
    forget_version(state);
    Ok(json!({ "saved": true }))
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
    let home = home_for(state, cwd);
    fs::create_dir_all(&home)?;
    let mut command = Command::new(&bin);
    command
        .args(&prefix)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("APM_HOME", &home)
        .env("APM_NON_INTERACTIVE", "1")
        .env("APM_NO_SCRIPTS", "1")
        .env("NO_COLOR", "1")
        .env("COLUMNS", "200")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PATH", crate::platform::programs::search_path())
        // Un verrou présent ferait de chaque `apm install` un `--frozen` sous CI.
        .env_remove("CI");
    let secrets = state.port::<dyn crate::accounts::api::Secrets>();
    for (host, variable, _, _) in HOSTS {
        match secrets.read(&secret_id(host)) {
            Ok(Some(secret)) => {
                if let Some(token) = crate::accounts::api::field(Some(&secret), "token") {
                    command.env(variable, token);
                }
            }
            _ => {
                command.env_remove(variable);
            }
        }
    }
    let (status, stdout, stderr) = supervised(state, command, TIMEOUT, "APM")?;
    let output = plain(&format!("{stdout}\n{stderr}"));
    Ok(Run { ok: status.success(), output })
}

// ---------------------------------------------------------------------------------------------------------------
// Processus d’APM et d’uv : délai, annulation
// ---------------------------------------------------------------------------------------------------------------

/// Annulations demandées : chaque « Annuler » l’avance d’un cran. Une commande partie avant un « Annuler » s’arrête,
/// qu’elle tourne déjà ou qu’elle attende son tour (`exclusive`).
/// Compté par dossier de données d’Alfred (une instance ; plusieurs en test).
static CANCELS: std::sync::Mutex<BTreeMap<PathBuf, u64>> = std::sync::Mutex::new(BTreeMap::new());
/// Processus d’APM et d’uv en cours, par numéro : « Annuler » arrête chacun avec tout son arbre.
static RUNNING: std::sync::Mutex<Vec<(u64, PathBuf, crate::platform::process_tree::OwnedProcess)>> = std::sync::Mutex::new(Vec::new());

thread_local! {
    /// Compte des annulations au moment où la demande de la page est arrivée (`handle`). Hors d’une demande, le
    /// compte est pris au lancement du processus.
    static ASKED_AT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn cancels(data_dir: &Path) -> u64 {
    CANCELS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(data_dir).copied().unwrap_or(0)
}

fn cancelled_error() -> AppError {
    AppError::with_detail("Annulé : APM a été arrêté. Rien n’a changé dans l’espace de travail.", json!({ "cancelled": true }))
}

/// Arrête toute commande d’APM ou d’uv en cours ou en attente, avec ses descendants.
fn cancel(data_dir: &Path) -> usize {
    *CANCELS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).entry(data_dir.to_path_buf()).or_default() += 1;
    let stopped: Vec<_> = {
        let mut running = RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mine, others) = std::mem::take(&mut *running).into_iter().partition(|(_, dir, _)| dir == data_dir);
        *running = others;
        mine
    };
    for (_, _, process) in &stopped {
        let _ = process.terminate();
    }
    stopped.len()
}

/// Lance `command` sans entrée (aucune question ne peut l’attendre), lit ses sorties et l’arrête, avec tout son arbre,
/// passé `limit` ou sur « Annuler ». La réponse n’attend jamais un descendant resté en vie.
fn supervised(
    state: &AppState,
    mut command: Command,
    limit: Duration,
    who: &str,
) -> AppResult<(std::process::ExitStatus, String, String)> {
    let data_dir = state.data_dir.as_path();
    let asked_at = ASKED_AT.with(|cell| cell.get()).unwrap_or_else(|| cancels(data_dir));
    if cancels(data_dir) != asked_at {
        return Err(cancelled_error());
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let (mut child, process) =
        crate::platform::process_tree::spawn(&mut command).map_err(|error| AppError::new(format!("{who} ne démarre pas : {error}")))?;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((id, data_dir.to_path_buf(), process));
    let take = |id: u64| {
        let mut running = RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        running.iter().position(|(entry, ..)| *entry == id).map(|index| running.remove(index).2)
    };
    let (sender, receiver) = std::sync::mpsc::channel::<(usize, String)>();
    for (index, stream) in [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)]
        .into_iter()
        .enumerate()
    {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut stream = stream;
            let _ = sender.send((index, read_all(stream.as_mut())));
        });
    }
    drop(sender);
    let started = Instant::now();
    let ended = loop {
        match child.try_wait() {
            // Arrêté par « Annuler » : c’est une annulation, pas un échec d’APM.
            Ok(Some(_)) if cancels(data_dir) != asked_at => break Err(cancelled_error()),
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => break Err(AppError::new(format!("{who} : {error}"))),
        }
        let stop = if cancels(data_dir) != asked_at {
            Some(cancelled_error())
        } else if started.elapsed() > limit {
            Some(AppError::new(format!(
                "{who} n’a pas répondu en {} min : arrêté. Vérifiez la connexion au réseau (proxy compris), puis réessayez.",
                limit.as_secs() / 60
            )))
        } else {
            None
        };
        if let Some(error) = stop {
            if let Some(process) = take(id) {
                let _ = process.terminate();
            }
            let _ = child.kill();
            let _ = child.wait();
            break Err(error);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    take(id);
    let mut texts = [String::new(), String::new()];
    let deadline = Instant::now() + if ended.is_ok() { Duration::from_secs(10) } else { DRAIN };
    for _ in 0..2 {
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((index, text)) => texts[index] = text,
            Err(_) => break,
        }
    }
    let [stdout, stderr] = texts;
    Ok((ended?, stdout, stderr))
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
/// Version de l’APM utilisé, gardée pour la vie de l’app : `apm --version` coûte cher (un Python qui démarre, lent
/// sous Windows) et les onglets Skills et Marketplaces lisent l’état à chaque ouverture. La clé est le dossier de
/// données et le programme : un autre chemin réglé ou un APM installé ensuite se relit (`forget_version`).
static VERSIONS: std::sync::Mutex<BTreeMap<(PathBuf, PathBuf), Option<String>>> = std::sync::Mutex::new(BTreeMap::new());
#[cfg(test)]
static VERSION_RUNS: std::sync::Mutex<BTreeMap<PathBuf, usize>> = std::sync::Mutex::new(BTreeMap::new());

fn version_of(state: &AppState, bin: &Path) -> Option<String> {
    let key = (state.data_dir.clone(), bin.to_path_buf());
    if let Some(known) = VERSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&key) {
        return known.clone();
    }
    #[cfg(test)]
    {
        *VERSION_RUNS.lock().unwrap().entry(state.data_dir.clone()).or_default() += 1;
    }
    let version = run(state, &state.data_dir, &["--version"])
        .ok()
        .filter(|run| run.ok)
        .map(|run| run.output.rsplit(' ').next().unwrap_or_default().trim().to_string());
    VERSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key, version.clone());
    version
}

/// Oublie les versions lues pour ces données : le chemin réglé a changé, ou un APM vient d’être installé.
fn forget_version(state: &AppState) {
    VERSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|(dir, _), _| dir != &state.data_dir);
}

fn status(state: &AppState, space: &Space) -> Value {
    let installed = program(state).is_some();
    let (path, origin) = match located(state) {
        Some((path, origin)) => (Some(path.to_string_lossy().into_owned()), Some(origin.key())),
        None => (None, None),
    };
    let version = program(state).and_then(|(bin, _)| version_of(state, &bin));
    let secrets = state.port::<dyn crate::accounts::api::Secrets>();
    let tokens: serde_json::Map<String, Value> = HOSTS
        .iter()
        .map(|(host, _, label, url)| {
            let saved = secrets.read(&secret_id(host)).ok().flatten().is_some();
            (host.to_string(), json!({ "label": label, "saved": saved, "createUrl": url }))
        })
        .collect();
    let too_old = version.as_deref().and_then(semver).zip(semver(APM_MINIMUM)).is_some_and(|(have, need)| have < need);
    json!({
        "installed": installed,
        "version": version,
        "path": path,
        "origin": origin,
        "configured": configured_path(state).map(|path| path.to_string_lossy().into_owned()),
        "minimum": APM_MINIMUM,
        "tooOld": too_old,
        "uv": crate::platform::programs::uv().is_some(),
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
    let uv = crate::platform::programs::uv().ok_or_else(|| {
        AppError::new("APM s’installe avec uv, introuvable sur cet ordinateur. Installer uv (`brew install uv` sur Mac, ou https://docs.astral.sh/uv/getting-started/installation/), puis réessayer.")
    })?;
    let root = tool_root(state);
    fs::create_dir_all(&root)?;
    let mut command = Command::new(uv);
    command
        .args(["tool", "install", "--force", &format!("apm-cli=={APM_VERSION}")])
        .env("UV_TOOL_DIR", root.join("tools"))
        .env("UV_TOOL_BIN_DIR", root.join("bin"))
        .env("UV_NO_PROGRESS", "1")
        .env("PATH", crate::platform::programs::search_path());
    let (status, _, stderr) = supervised(state, command, SETUP_TIMEOUT, "L’installation d’APM")?;
    if !status.success() {
        let text = plain(&stderr);
        let tail: Vec<&str> = text.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(AppError::new(format!("Installation d’APM impossible : {}", tail.join("\n"))));
    }
    forget_version(state);
    crate::skills::journal(state, "skills", "apm", true, None, &format!("APM {APM_VERSION} installé"), None);
    Ok(json!({ "installed": program(state).is_some() }))
}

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
fn manifest_refs(manifest: &Path) -> BTreeMap<String, Option<String>> {
    let Some(value) = fs::read_to_string(manifest).ok().and_then(|text| serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&text).ok())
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
fn tag_of(dependency: &serde_yaml_ng::Value) -> Option<String> {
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
fn wanted_ref(package: &Package, policy: Policy) -> Option<String> {
    let version = package.version.as_deref()?;
    Some(match policy {
        Policy::Blocked => package.tag.clone().unwrap_or_else(|| format!("v{version}")),
        _ => format!("^{version}"),
    })
}

/// Clé d’une entrée de `apm.yml` (sans sa référence) et l’entrée elle-même.
fn entry_key(entry: &serde_yaml_ng::Value) -> String {
    let raw = entry.as_str().map(str::to_string).or_else(|| text(entry, "git")).unwrap_or_default();
    let bare = raw.split('#').next().unwrap_or_default().to_string();
    match text(entry, "path") {
        Some(path) if !path.is_empty() => format!("{bare}/{path}"),
        _ => bare,
    }
}

/// Change la référence d’un paquet dans `apm.yml` (`None` : plus de référence, la branche par défaut). Rien ne
/// change s’il n’y est pas.
fn set_ref(manifest: &Path, key: &str, reference: Option<&str>) -> AppResult<bool> {
    let source = fs::read_to_string(manifest)?;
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
        fs::write(manifest, serde_yaml_ng::to_string(&value).map_err(|error| AppError::new(error.to_string()))?)?;
    }
    Ok(changed)
}

/// Politique d’un paquet : la plus stricte de celles de ses skills.
fn package_policy(policies: &dyn UpdatePolicies, space: &Space, package: &Package) -> Policy {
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
fn install_locked(state: &AppState, project: &Path, moving: Option<&str>) -> AppResult<Run> {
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
fn pin_to_latest_tag(state: &AppState, space: &Space, key: &str) -> AppResult<()> {
    let staged = space.local_dir().join(STAGE);
    let pinned = pin_in(state, space, &staged, key).and_then(|pinned| {
        if !pinned {
            return Ok(());
        }
        carry_skills(&project_dir(space), &staged, key)?;
        // Une installation n’est pas une mise à jour : la version d’avant reste celle d’avant.
        swap_in(space, &staged, REPLACED)?;
        crate::kernel::adapters::best_effort::remove_dir_all(&space.local_dir().join(REPLACED));
        Ok(())
    });
    if staged.exists() {
        crate::kernel::adapters::best_effort::remove_dir_all(&staged);
    }
    pinned
}

/// Fixe le paquet dans le projet à part `staged`. Rend `false` s’il n’a pas de tag sémantique.
fn pin_in(state: &AppState, space: &Space, staged: &Path, key: &str) -> AppResult<bool> {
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
fn carry_skills(project: &Path, staged: &Path, key: &str) -> AppResult<()> {
    let own: BTreeSet<String> = packages(project)?
        .into_iter()
        .chain(packages(staged)?)
        .filter(|package| package.key == key)
        .flat_map(|package| package.skills)
        .collect();
    let (from, to) = (skills_root_of(project), skills_root_of(staged));
    if !from.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(&from)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || entry.file_name().to_str().is_some_and(|name| own.contains(name)) {
            continue;
        }
        let target = to.join(entry.file_name());
        if target.exists() {
            fs::remove_dir_all(&target)?;
        }
        crate::platform::files::copy_dir(&entry.path(), &target)?;
    }
    Ok(())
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
fn marketplaces(state: &AppState, space: &Space, refresh: bool) -> AppResult<Value> {
    if program(state).is_none() {
        return Ok(json!({ "installed": false, "marketplaces": [] }));
    }
    let home = space_home(space);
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
            match run(state, &space.local_dir(), &["marketplace", "browse", name]) {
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

fn add_marketplace(state: &AppState, space: &Space, source: &str) -> AppResult<Value> {
    let source = checked_source(source)?;
    fs::create_dir_all(space.local_dir())?;
    let result = run(state, &space.local_dir(), &["marketplace", "add", &source, "--yes"])?;
    if !result.ok {
        return Err(failure(&format!("Marketplace « {source} » impossible à ajouter"), &result));
    }
    crate::skills::journal(state, "skills", &format!("apm/marketplace/{source}"), true, None, "Marketplace de skills ajouté", None);
    marketplaces(state, space, false)
}

fn remove_marketplace(state: &AppState, space: &Space, name: &str) -> AppResult<Value> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) || name.is_empty() {
        return Err(AppError::new("Nom de source invalide."));
    }
    let result = run(state, &space.local_dir(), &["marketplace", "remove", name, "--yes"])?;
    if !result.ok {
        return Err(failure(&format!("Marketplace « {name} » impossible à retirer"), &result));
    }
    marketplaces(state, space, false)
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
    state.port::<dyn crate::accounts::api::Secrets>().write_async(&secret_id(host), json!({ "token": token })).await?;
    crate::skills::journal(state, "skills", "apm/jeton", true, None, &format!("Jeton {label} pour APM enregistré"), None);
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
    let value: Value = fs::read_to_string(dir.join(crate::skills::skill_modules::SKILL_MANIFEST))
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

/// Ce qu’APM propose comme mises à jour, résolues dans des projets à part et comparées au projet :
/// - dans la plage suivie (`apm.yml` tel quel : `^1.2.0` prend la plus haute 1.x ; un tag exact ne bouge pas ; une
///   branche prend sa pointe), dans `.alfred/apm-stage/` ;
/// - la dernière version, toutes majeures confondues (chaque paquet versionné visé par `>=<sa version>`), dans
///   `.alfred/apm-stage-latest/` : une majeure plus haute est une mise à jour à part, qui demande l’accord.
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
        crate::kernel::adapters::best_effort::remove_dir_all(&stage);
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
    crate::kernel::adapters::best_effort::remove_dir_all(&stage);
    crate::kernel::adapters::best_effort::remove_dir_all(&latest_stage);
    Ok(updates)
}

fn skills_root_of(project: &Path) -> PathBuf {
    project.join(".agents").join("skills")
}

/// Applique la mise à jour d’un paquet : APM le résout de nouveau dans un projet à part (les autres restent à leur
/// version du verrou), puis ce projet prend la place de l’ancien, gardé comme version d’avant. `major` : la
/// nouvelle version majeure acceptée, dont la plage remplace l’ancienne (`^2.0.0`).
fn apply(state: &AppState, space: &Space, key: &str, major: Option<&str>) -> AppResult<()> {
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
        crate::kernel::adapters::best_effort::remove_dir_all(&staged);
        return Err(failure(&format!("Mise à jour de « {key} » impossible"), &result));
    }
    carry_skills(&project, &staged, key)?;
    swap_in(space, &staged, PREVIOUS)
}

// Reçus d’APM (0.40.1) : pour chaque dossier de projet, `<maison>/deployment-receipts/<clé>.json` dit quels fichiers il
// y a posés. Le reçu est lié au chemin du dossier et à l’identité écrite dans `.apm-local/installation` ; s’il ne
// correspond pas, APM refuse toute installation (« Invalid local materialization evidence »). Sans reçu, il refuse une
// installation complète à côté d’un skill changé sur place. Le reçu suit donc le dossier quand Alfred le déplace.

/// Reçu rangé dans un dossier de projet, le temps qu’il change de place.
const RECEIPT: &str = "alfred-receipt.json";

/// Chemin d’un dossier comme APM l’écrit dans un reçu : résolu, avec des `/`.
fn receipt_root(dir: &Path) -> AppResult<String> {
    Ok(with_slashes(&crate::accounts::api::plain(&fs::canonicalize(dir)?).to_string_lossy()))
}

/// Sous Windows, `\` devient `/` ; ailleurs, `\` est un caractère de nom comme un autre.
fn with_slashes(path: &str) -> String {
    if cfg!(windows) { path.replace('\\', "/") } else { path.to_string() }
}

/// Fichier du reçu d’un dossier : la clé d’APM, l’empreinte du chemin (écrit comme sur le poste) et de la portée.
fn receipt_file(home: &Path, root: &str) -> PathBuf {
    let native = if cfg!(windows) { root.replace('/', "\\") } else { root.to_string() };
    home.join("deployment-receipts").join(format!("{:x}.json", Sha256::digest(format!("{native}|project"))))
}

/// Retire le reçu du projet s’il est d’un autre dossier (un échange fait par un Alfred d’avant). Rend celui qui reste.
fn valid_receipt(home: &Path, dir: &Path) -> AppResult<Option<PathBuf>> {
    let file = receipt_file(home, &receipt_root(dir)?);
    let Some(source) = crate::kernel::adapters::best_effort::read_if_exists(&file)? else { return Ok(None) };
    let identity = crate::kernel::adapters::best_effort::read_if_exists(&dir.join(".apm-local").join("installation"))?;
    let receipt: Value = serde_json::from_str(&source).unwrap_or_default();
    if identity.is_some_and(|identity| receipt["installation"] == identity.trim()) {
        return Ok(Some(file));
    }
    fs::remove_file(&file)?;
    Ok(None)
}

/// Range le reçu d’un dossier dans ce dossier, avant de le déplacer.
fn pack_receipt(home: &Path, dir: &Path) -> AppResult<()> {
    if let Some(file) = valid_receipt(home, dir)? {
        fs::copy(&file, dir.join(RECEIPT))?;
        fs::remove_file(&file)?;
    }
    Ok(())
}

/// Remet le reçu d’un dossier déplacé, à son nouveau chemin.
fn unpack_receipt(home: &Path, dir: &Path) -> AppResult<()> {
    let packed = dir.join(RECEIPT);
    let Some(source) = crate::kernel::adapters::best_effort::read_if_exists(&packed)? else { return Ok(()) };
    let mut receipt: Value = serde_json::from_str(&source)?;
    let root = receipt_root(dir)?;
    let before = receipt["root"].as_str().unwrap_or_default().to_string();
    for path in receipt["destinations"].as_object_mut().into_iter().flat_map(|paths| paths.values_mut()) {
        if let Some(rest) = path.as_str().map(with_slashes).and_then(|path| path.strip_prefix(&before).map(str::to_string)) {
            // Le chemin garde l’écriture qu’APM lui a donnée (séparateurs du poste).
            let native = cfg!(windows) && path.as_str().is_some_and(|path| path.contains('\\'));
            let moved = format!("{root}{rest}");
            *path = Value::String(if native { moved.replace('/', "\\") } else { moved });
        }
    }
    receipt["root"] = Value::String(root.clone());
    fs::write(receipt_file(home, &root), serde_json::to_string(&receipt)?)?;
    fs::remove_file(&packed)?;
    Ok(())
}

/// Un reçu qui ne suit pas n’empêche pas l’échange : APM repart alors sans reçu.
fn receipt_or_log(result: AppResult<()>) {
    if let Err(error) = result {
        log::warn!("reçu d’APM non suivi : {}", error.message);
    }
}

/// Le projet préparé devient le projet ; l’ancien est rangé dans `aside` (`PREVIOUS` : la version d’avant).
fn swap_in(space: &Space, staged: &Path, aside: &str) -> AppResult<()> {
    let project = project_dir(space);
    let previous = space.local_dir().join(aside);
    let home = space_home(space);
    if previous.exists() {
        fs::remove_dir_all(&previous)?;
    }
    receipt_or_log(pack_receipt(&home, &project));
    receipt_or_log(pack_receipt(&home, staged));
    let swapped = fs::rename(&project, &previous).and_then(|()| {
        fs::rename(staged, &project).inspect_err(|_| {
            if let Err(undo) = fs::rename(&previous, &project) {
                log::error!("projet APM non remis en place : il est dans {} ({undo})", previous.display());
            }
        })
    });
    // Échange fait ou défait : le dossier en place retrouve son reçu.
    receipt_or_log(unpack_receipt(&home, &project));
    Ok(swapped?)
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
    let home = space_home(space);
    receipt_or_log(pack_receipt(&home, &project));
    fs::rename(&project, &swap)?;
    fs::rename(&previous, &project)?;
    fs::rename(&swap, &previous)?;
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
    fs::create_dir_all(space.local_dir())?;
    fs::write(updates_path(space), serde_json::to_string_pretty(&saved)?)?;
    Ok(saved)
}

/// Accepte la mise à jour en attente d’un paquet (l’utilisateur a vu ses fonctions).
fn accept(state: &AppState, space: &Space, key: &str, major: bool) -> AppResult<Value> {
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
        // « Annuler » ne passe ni par l’espace ni par la file d’APM : il répond tout de suite.
        if command == "skillsApm.cancel" {
            let data_dir = state.data_dir.clone();
            let stopped = tokio::task::spawn_blocking(move || cancel(&data_dir)).await.unwrap_or(0);
            return Ok(json!({ "stopped": stopped }));
        }
        let space = state.space()?;
        let (state2, args, command) = (state.clone(), args.clone(), command.to_string());
        let asked_at = cancels(&state.data_dir);
        let (value, changed) = tokio::task::spawn_blocking(move || -> AppResult<(Value, bool)> {
            struct Asked;
            impl Drop for Asked {
                fn drop(&mut self) {
                    ASKED_AT.with(|cell| cell.set(None));
                }
            }
            ASKED_AT.with(|cell| cell.set(Some(asked_at)));
            let _asked = Asked;
            let state = state2.as_ref();
            let _work = matches!(
                command.as_str(),
                "skillsApm.install" | "skillsApm.checkUpdates" | "skillsApm.acceptUpdate" | "skillsApm.rollback"
            )
            .then(exclusive);
            match command.as_str() {
                "skillsApm.status" => Ok((status(state, &space), false)),
                "skillsApm.setup" => Ok((setup(state)?, false)),
                "skillsApm.setPath" => Ok((set_path(state, &arg::<String>(&args, "path")?)?, false)),
                "skillsApm.marketplaces" => {
                    Ok((marketplaces(state, &space, opt_arg::<bool>(&args, "refresh")?.unwrap_or(false))?, false))
                }
                "skillsApm.addMarketplace" => Ok((add_marketplace(state, &space, &arg::<String>(&args, "source")?)?, false)),
                "skillsApm.removeMarketplace" => Ok((remove_marketplace(state, &space, &arg::<String>(&args, "name")?)?, false)),
                "skillsApm.install" => {
                    let skills = opt_arg::<Vec<String>>(&args, "skills")?.unwrap_or_default();
                    Ok((install(state, &space, &arg::<String>(&args, "source")?, &skills)?, true))
                }
                "skillsApm.deleteToken" => {
                    let (host, ..) = host_entry(&arg::<String>(&args, "host")?)?;
                    state.port::<dyn crate::accounts::api::Secrets>().delete(&secret_id(host))?;
                    Ok((json!({ "saved": false }), false))
                }
                "skillsApm.checkUpdates" => Ok((check(state, &space)?, true)),
                "skillsApm.acceptUpdate" => Ok((accept(state, &space, &arg::<String>(&args, "package")?, args["major"].as_bool().unwrap_or(false))?, true)),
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
        let Some(python) = crate::functions::scripts::interpreter(crate::functions::scripts::Runtime::Python) else { return false };
        let script = data_dir.join("fake_apm.py");
        std::fs::create_dir_all(data_dir).unwrap();
        std::fs::write(&script, FAKE.replace("@REMOTE@", &remote.to_string_lossy().replace('\\', "/"))).unwrap();
        let mut args = python.args.clone();
        args.push(script.to_string_lossy().to_string());
        FAKES.lock().unwrap().get_or_insert_with(HashMap::new).insert(data_dir.to_path_buf(), (python.program, args));
        true
    }

    /// Un APM qui ne répond jamais : il lance un descendant qui garde ses sorties ouvertes, puis attend.
    pub fn fake_silent(data_dir: &Path) -> bool {
        let Some(python) = crate::functions::scripts::interpreter(crate::functions::scripts::Runtime::Python) else { return false };
        let mut args = python.args.clone();
        args.extend([
            "-c".to_string(),
            "import subprocess, sys, time\nsubprocess.Popen([sys.executable, '-c', 'import time; time.sleep(120)'])\ntime.sleep(120)".to_string(),
        ]);
        FAKES.lock().unwrap().get_or_insert_with(HashMap::new).insert(data_dir.to_path_buf(), (python.program, args));
        true
    }

    /// Le verrou est écrit en JSON : c’est aussi du YAML.
    const FAKE: &str = r#"
import hashlib, json, os, pathlib, shutil, sys, uuid
REMOTE = "@REMOTE@"
args = sys.argv[1:]
home = os.environ["APM_HOME"]
def load(path, default):
    return json.load(open(path, encoding="utf-8")) if os.path.exists(path) else default
def head(repo):
    return open(os.path.join(REMOTE, repo, "HEAD"), encoding="utf-8").read().strip()
def sha(path):
    return "sha256:" + hashlib.sha256(open(path, "rb").read()).hexdigest()
def tags(repo):
    return load(os.path.join(REMOTE, repo, "tags.json"), {})
def ver(tag):
    return tuple(int(p) for p in tag.lstrip("v").split("."))
def resolve(entry):
    # Comme APM 0.40.1 : une plage (^, >=) prend le plus haut tag qui la tient ; un tag exact, ce tag ; sinon HEAD.
    repo, ref = entry["git"], entry.get("ref") or ""
    known = tags(repo)
    if ref.startswith("^") or ref.startswith(">="):
        low = ver(ref.lstrip("^>="))
        fits = [t for t in known if ver(t) >= low and (ref.startswith(">=") or (ver(t)[0], ver(t)[1] if low[0] == 0 else 0) == (low[0], low[1] if low[0] == 0 else 0))]
        if not fits:
            print("[x] No tags on " + repo + " satisfy '" + ref + "'"); sys.exit(1)
        best = max(fits, key=ver)
        return known[best], {"resolved_ref": best, "constraint": ref, "resolved_tag": best, "version": best.lstrip("v")}
    if ref in known:
        return known[ref], {"resolved_ref": ref, "version": "9.9.9"}
    return head(repo), {"version": "9.9.9"}
def differs(src, target):
    for root, _, found in os.walk(src):
        for file in found:
            there = os.path.join(target, os.path.relpath(os.path.join(root, file), src))
            if os.path.exists(there) and sha(there) != sha(os.path.join(root, file)):
                return True
    return False
def plan(entry, was, managed):
    repo, skills = entry["git"], entry.get("skills") or []
    if was:
        commit, extra = was["resolved_commit"], {k: was[k] for k in ("resolved_ref", "constraint", "resolved_tag", "version") if k in was}
    else:
        commit, extra = resolve(entry)
    source = os.path.join(REMOTE, repo, "versions", commit, "skills")
    names = skills or sorted(os.listdir(source))
    for name in names:
        for root, _, found in os.walk(os.path.join(source, name)):
            for file in found:
                text = open(os.path.join(root, file), encoding="utf-8", errors="ignore").read()
                if "\u202e" in text:
                    print("[!] 1 critical security finding(s) -- hidden characters detected")
                    print("[x] Installation failed. No install transaction changes were committed.")
                    sys.exit(1)
    # Comme APM 0.40.1 : un fichier absent du verrou et différent n’est jamais écrasé. Le skill est laissé de côté ;
    # si aucun skill du paquet ne passe, l’installation échoue.
    refused = [n for n in names if n not in managed and differs(os.path.join(source, n), os.path.join(".agents", "skills", n))]
    if refused and len(refused) == len(names):
        print("[x] Installation refused: skill '" + refused[0] + "' conflicts with unmanaged file"); sys.exit(1)
    return entry, commit, extra, source, [n for n in names if n not in refused]
def deploy(entry, commit, extra, source, names):
    files, hashes = [], {}
    for name in names:
        target = os.path.join(".agents", "skills", name)
        if os.path.exists(target):
            shutil.rmtree(target)
        shutil.copytree(os.path.join(source, name), target)
        for root, _, found in os.walk(target):
            for file in found:
                rel = os.path.join(root, file).replace(os.sep, "/")
                files.append(rel); hashes[rel] = sha(os.path.join(root, file))
    row = {"repo_url": entry["git"], "resolved_commit": commit, "deployed_files": [".agents/skills/" + n for n in names] + files,
           "deployed_file_hashes": hashes, "discovered_via": entry.get("marketplace"), "marketplace_plugin_name": entry.get("plugin")}
    row.update(extra)
    return row
def read_manifest():
    # apm.yml lu ligne à ligne : celui qu’écrit ce faux, ou celui que réécrit Alfred (autre indentation).
    deps, current, in_skills = [], None, False
    if not os.path.exists("apm.yml"):
        return deps
    for line in open("apm.yml", encoding="utf-8"):
        text = line.strip()
        if text.startswith("- git:"):
            current = {"git": text[6:].strip(), "skills": []}; deps.append(current); in_skills = False
            if chr(35) in current["git"]:
                current["git"], current["ref"] = current["git"].split(chr(35), 1)
        elif current is not None and text.startswith("ref:"):
            current["ref"] = text[4:].strip().strip("'").strip('"'); in_skills = False
        elif current is not None and text.split(":")[0] in ("marketplace", "plugin") and text.split(":", 1)[1].strip().startswith('"'):
            key, value = text.split(":", 1); current[key] = json.loads(value.strip()); in_skills = False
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
        for key in ("marketplace", "plugin", "ref"):
            if entry.get(key):
                lines.append("      " + key + ": " + json.dumps(entry[key]))
        if entry.get("skills"):
            lines.append("      skills:")
            lines += ["        - " + s for s in entry["skills"]]
    open("apm.yml", "w", encoding="utf-8").write("\n".join(lines) + "\n")
def held(entry, was, update, only):
    # Comme APM 0.40.1 : un paquet nommé (install <source>, uninstall) ne fait pas bouger les autres. Une installation
    # complète garde un paquet dont le verrou a une plage ; un tag exact au verrou, face à une autre référence dans
    # apm.yml, est résolu de nouveau.
    if not was or update:
        return None
    ref = entry.get("ref")
    if (only is not None and entry["git"] != only) or not ref or ref == was.get("resolved_ref"):
        return was
    return was if was.get("constraint") and ref[0] in "^>" else None
def receipt():
    # Comme APM 0.40.1 : un reçu par dossier de projet, dans sa maison, lié à l’identité écrite dans le projet.
    root = os.path.realpath(os.getcwd()).replace(os.sep, "/")
    key = hashlib.sha256((str(pathlib.Path(root)) + "|project").encode()).hexdigest()
    return root, os.path.join(home, "deployment-receipts", key + ".json"), os.path.join(".apm-local", "installation")
def sync(deps, update, only=None):
    root, proof, identity = receipt()
    installation = open(identity).read().strip() if os.path.exists(identity) else None
    proven = installation is not None and os.path.exists(proof)
    if proven:
        data = load(proof, {})
        if data["root"] != root or data["installation"] != installation or not all(d.startswith(root + "/") for d in data["destinations"].values()):
            print("[x] Invalid local materialization evidence at " + proof + ": installation binding does not match"); sys.exit(1)
    old = {d["repo_url"]: d for d in load("apm.lock.yaml", {"dependencies": []})["dependencies"]}
    managed = {f.split("/")[2] for d in old.values() for f in d["deployed_files"]}
    plans = [plan(entry, held(entry, old.get(entry["git"]), update, only), managed) for entry in deps]
    known = {path: digest for d in old.values() for path, digest in d["deployed_file_hashes"].items()}
    kept = {}
    for name in managed:
        folder = os.path.join(".agents", "skills", name)
        for where, _, found in os.walk(folder):
            for file in found:
                path = os.path.join(where, file)
                if known.get(path.replace(os.sep, "/")) != sha(path):
                    kept[path] = open(path, "rb").read()
    if only is None and not proven and any(path.replace(os.sep, "/") in known for path in kept):
        print("[x] Installation failed: a modified file has no trustworthy evidence"); sys.exit(1)
    for name in managed:
        shutil.rmtree(os.path.join(".agents", "skills", name), ignore_errors=True)
    final = [deploy(*step) for step in plans]
    installation = installation or uuid.uuid4().hex
    for path in (proof, identity):
        os.makedirs(os.path.dirname(path), exist_ok=True)
    open(identity, "w").write(installation)
    paths = [path for row in final for path in row["deployed_file_hashes"]]
    json.dump({"version": 1, "root": root, "scope": "project", "installation": installation, "destinations": {path: root + "/" + path for path in paths}}, open(proof, "w"))
    # Comme APM 0.40.1 : un fichier changé ou ajouté sur place est gardé, le verrou dit l’empreinte d’origine.
    for path, content in kept.items():
        if os.path.isdir(os.path.dirname(path)):
            open(path, "wb").write(content)
    json.dump({"lockfile_version": "4", "dependencies": final}, open("apm.lock.yaml", "w", encoding="utf-8"))
    write_manifest(deps)
if args[0] == "--version":
    print("Agent Package Manager (APM) CLI version 0.40.1")
elif args[0] == "install":
    rest = [a for a in args[1:] if a not in ("--update", "--no-frozen")]
    update = "--update" in args
    deps, only = read_manifest(), None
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
        only = entry["git"]
    sync(deps, update, only)
    print("[*] Installed")
elif args[0] == "uninstall":
    sync([d for d in read_manifest() if d["git"] != args[1]], False, args[1])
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

    /// Donne le tag `tag` (`v1.2.0`) à la version `commit` d’un dépôt du faux APM.
    pub fn tag(remote: &Path, repo: &str, tag: &str, commit: &str) {
        let path = remote.join(repo).join("tags.json");
        let mut tags: serde_json::Map<String, serde_json::Value> =
            std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        tags.insert(tag.to_string(), serde_json::Value::String(commit.to_string()));
        std::fs::write(path, serde_json::to_string(&tags).unwrap()).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{fake, publish, tag};
    use super::*;
    use crate::accounts::clients::testing::{invoke, test_state};

    const SKILL: &str = "---\nname: pdf\ndescription: Lit les PDF.\n---\n# PDF\n";

    #[cfg(unix)]
    #[test]
    fn a_path_that_cannot_be_cleared_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let (state, _dir) = test_state();
        let root = tool_root(&state);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(PATH_FILE), "/opt/apm").unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).unwrap();
        let result = set_path(&state, "");
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err(), "{result:?}");
        assert_eq!(set_path(&state, "").unwrap()["saved"], false);
        assert!(!root.join(PATH_FILE).exists());
    }

    fn setup() -> Option<(Arc<AppState>, tempfile::TempDir, PathBuf)> {
        let (state, dir) = test_state();
        let remote = dir.path().join("remote");
        if !fake(&state.data_dir, &remote) {
            eprintln!("Python absent : test sauté.");
            return None;
        }
        Some((state, dir, remote))
    }

    /// APM ne répond pas (réseau bloqué, question en attente) : « Annuler » l’arrête, lui et ses descendants, et la
    /// demande de la page répond aussitôt, même si un descendant gardait ses sorties ouvertes. Une demande suivante
    /// n’est pas annulée.
    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_stops_an_apm_that_never_answers() {
        let (state, _dir) = test_state();
        if !super::testing::fake_silent(&state.data_dir) {
            eprintln!("Python absent : test sauté.");
            return;
        }
        let started = Instant::now();
        let pending = {
            let state = state.clone();
            tokio::spawn(async move { invoke(&state, "skillsApm.install", json!({ "source": "a/lent" })).await })
        };
        // Attend que le faux APM tourne, puis l’annule.
        while !RUNNING.lock().unwrap().iter().any(|(_, dir, _)| dir == &state.data_dir) {
            assert!(started.elapsed() < Duration::from_secs(20), "APM ne démarre pas");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let cancelled_at = Instant::now();
        let stopped = invoke(&state, "skillsApm.cancel", json!({})).await.unwrap();
        assert_eq!(stopped["stopped"], 1);
        let error = tokio::time::timeout(Duration::from_secs(15), pending).await.expect("la demande répond").unwrap().unwrap_err();
        assert!(error.message.starts_with("Annulé"), "{}", error.message);
        assert!(cancelled_at.elapsed() < Duration::from_secs(10), "{:?}", cancelled_at.elapsed());
        assert!(!RUNNING.lock().unwrap().iter().any(|(_, dir, _)| dir == &state.data_dir));

        // Une nouvelle demande n’hérite pas de l’annulation : elle lance APM (ici encore muet), puis s’annule à son tour.
        let again = {
            let state = state.clone();
            tokio::spawn(async move { invoke(&state, "skillsApm.install", json!({ "source": "a/lent" })).await })
        };
        while !RUNNING.lock().unwrap().iter().any(|(_, dir, _)| dir == &state.data_dir) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        invoke(&state, "skillsApm.cancel", json!({})).await.unwrap();
        let error = tokio::time::timeout(Duration::from_secs(15), again).await.unwrap().unwrap().unwrap_err();
        assert!(error.message.starts_with("Annulé"), "{}", error.message);
    }

    /// L’APM du poste passe avant celui qu’Alfred installe pour lui seul ; un chemin réglé passe avant tout ; sans
    /// rien, aucun APM (la fenêtre guide l’utilisateur).
    #[test]
    fn the_apm_of_the_desk_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let windows = cfg!(windows);
        let name = if windows { "apm.exe" } else { "apm" };
        let make = |folder: &str| {
            let path = dir.path().join(folder);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join(name), "").unwrap();
            path
        };
        let own = make("alfred/bin").join(name);
        let on_path = make("path-bin");
        let usual = make("local-bin");
        let separator = if windows { ";" } else { ":" };
        let path_var = format!("{}{separator}{}", dir.path().join("vide").display(), on_path.display());

        assert_eq!(locate(None, &path_var, windows, std::slice::from_ref(&usual), &own), Some((on_path.join(name), Origin::Desk)));
        assert_eq!(locate(None, "", windows, std::slice::from_ref(&usual), &own), Some((usual.join(name), Origin::Desk)));
        assert_eq!(locate(None, "", windows, &[], &own), Some((own.clone(), Origin::Alfred)));
        let chosen = make("ailleurs").join(name);
        assert_eq!(locate(Some(chosen.clone()), &path_var, windows, &[usual], &own), Some((chosen, Origin::Configured)));
        // Un chemin réglé qui n’existe plus est ignoré ; sans rien, pas d’APM.
        assert_eq!(locate(Some(dir.path().join("parti")), "", windows, &[], &dir.path().join("rien")), None);
        let windows_dirs = desk_dirs(true, |name| match name {
            "USERPROFILE" => Some("C:/Users/lea".into()),
            "LOCALAPPDATA" => Some("C:/Users/lea/AppData/Local".into()),
            _ => None,
        });
        assert!(windows_dirs.contains(&PathBuf::from("C:/Users/lea/scoop/shims")));
        assert!(windows_dirs.contains(&PathBuf::from("C:/Users/lea/AppData/Local/Microsoft/WinGet/Links")));
    }

    /// Les onglets lisent l’état d’APM à chaque ouverture : `apm --version` ne part qu’une fois.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_version_of_apm_is_read_once() {
        let Some((state, _dir, _remote)) = setup() else { return };
        let first = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        let second = invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(first["version"], second["version"]);
        assert_eq!(VERSION_RUNS.lock().unwrap().get(&state.data_dir).copied(), Some(1));
        // Un chemin réglé autrement : la version se relit.
        forget_version(&state);
        invoke(&state, "skillsApm.status", json!({})).await.unwrap();
        assert_eq!(VERSION_RUNS.lock().unwrap().get(&state.data_dir).copied(), Some(2));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_path_to_apm_is_checked_then_kept() {
        let (state, dir) = test_state();
        let refused = invoke(&state, "skillsApm.setPath", json!({ "path": dir.path().join("absent").to_string_lossy() })).await.unwrap_err();
        assert!(refused.message.contains("Aucun fichier"), "{}", refused.message);
        let Some(python) = crate::functions::scripts::interpreter(crate::functions::scripts::Runtime::Python) else { return };
        if !python.args.is_empty() {
            return;
        }
        // Un programme qui répond à --version : Python lui-même.
        invoke(&state, "skillsApm.setPath", json!({ "path": python.program.to_string_lossy() })).await.unwrap();
        assert_eq!(configured_path(&state), Some(python.program.clone()));
        assert_eq!(located(&state).map(|(_, origin)| origin), Some(Origin::Configured));
        invoke(&state, "skillsApm.setPath", json!({ "path": "" })).await.unwrap();
        assert_eq!(configured_path(&state), None);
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
        assert!(crate::skills::instructions(&space.root, &[], false).unwrap().contains("- pdf : Lit les PDF."));

        // Retirer un skill d’un paquet qui en a deux : le second reste ; puis le dernier emporte le paquet.
        invoke(&state, "skills.remove", json!({ "name": "pdf" })).await.unwrap();
        assert!(skill_dir(&space.root, "pdf").is_none());
        assert!(skill_dir(&space.root, "docx").is_some());
        assert!(!space.manifest().unwrap().active_skills.contains(&"pdf".to_string()));
        invoke(&state, "skills.remove", json!({ "name": "docx" })).await.unwrap();
        assert!(packages(&project_dir(&space)).unwrap().is_empty());

        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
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
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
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
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert!(format!("{journal:?}").contains("appliquée à la main"), "{journal:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_tagged_package_follows_the_range_of_its_policy_and_a_new_major_waits() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let skill = |description: &str| format!("---\nname: guide\ndescription: {description}\n---\n");
        let (v1, v11, v2) = (skill("v1.0"), skill("v1.1"), skill("v2.0"));
        publish(&remote, "a/guide", "c1", &[("guide", &[("SKILL.md", v1.as_str())])]);
        tag(&remote, "a/guide", "v1.0.0", "c1");
        publish(&remote, "a/guide", "c-main", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: main\n---\n")])]);
        // La référence demandée dans apm.yml (l’entrée du paquet, chaîne `clé#réf` ou objet avec `ref`).
        let manifest = || {
            let value: serde_yaml_ng::Value =
                serde_yaml_ng::from_str(&std::fs::read_to_string(project_dir(&space).join("apm.yml")).unwrap()).unwrap();
            let entry = value["dependencies"]["apm"][0].clone();
            format!("a/guide#{}", text(&entry, "ref").unwrap_or_default())
        };
        let read = || std::fs::read_to_string(skill_dir(&space.root, "guide").unwrap().join("SKILL.md")).unwrap();
        let version = || packages(&project_dir(&space)).unwrap()[0].version.clone();

        // À l’installation : le dernier tag, pas la branche par défaut ; Manuelle par défaut, donc la plage ^.
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        assert!(read().contains("v1.0"), "{}", read());
        assert_eq!(version().as_deref(), Some("1.0.0"));
        assert_eq!(manifest(), "a/guide#^1.0.0");

        // Bloquée : la version exacte ; revenir à Manuelle remet la plage.
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": "blocked" })).await.unwrap();
        assert_eq!(manifest(), "a/guide#v1.0.0");
        invoke(&state, "updatePolicy.set", json!({ "scope": "skill", "id": "guide", "policy": "auto" })).await.unwrap();
        assert_eq!(manifest(), "a/guide#^1.0.0");
        assert_eq!(version().as_deref(), Some("1.0.0"), "la plage change, pas la version");

        // Automatique : une mineure sans fonction changée s’applique seule ; la majeure attend l’accord.
        publish(&remote, "a/guide", "c11", &[("guide", &[("SKILL.md", v11.as_str())])]);
        tag(&remote, "a/guide", "v1.1.0", "c11");
        publish(&remote, "a/guide", "c2", &[("guide", &[("SKILL.md", v2.as_str())])]);
        tag(&remote, "a/guide", "v2.0.0", "c2");
        let checked = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(checked["applied"][0]["toVersion"], "1.1.0", "{checked}");
        assert!(read().contains("v1.1"));
        let major = &checked["pending"][0];
        assert_eq!((major["major"].as_bool(), major["toVersion"].as_str()), (Some(true), Some("2.0.0")), "{checked}");

        // L’accepter réécrit la plage sur la nouvelle majeure.
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/guide", "major": true })).await.unwrap();
        assert!(read().contains("v2.0"));
        assert_eq!(manifest(), "a/guide#^2.0.0");
        let journal = {
            let db = state.app_db.lock().unwrap();
            crate::kernel::app_db::read_journal(&db, &space.root.to_string_lossy(), Some("skills"), 10).unwrap()
        };
        assert!(format!("{journal:?}").contains("Nouvelle version majeure acceptée (1.1.0 → 2.0.0)"), "{journal:?}");
    }

    /// Un paquet dont la branche par défaut a avancé depuis son dernier tag : APM refuse d’écraser les fichiers qu’il
    /// vient de poser depuis la branche. Tous ses skills arrivent pourtant à la version du tag, rattachés au paquet.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_branch_ahead_of_its_tag_still_installs_every_skill_at_the_tag() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let skill = |name: &str, text: &str| format!("---\nname: {name}\ndescription: {text}\n---\n");
        let (same, tagged, ahead) = (skill("pareil", "x"), skill("change", "tag"), skill("change", "main"));
        publish(&remote, "a/avance", "c1", &[("pareil", &[("SKILL.md", same.as_str())]), ("change", &[("SKILL.md", tagged.as_str())])]);
        tag(&remote, "a/avance", "v1.3.2", "c1");
        publish(&remote, "a/avance", "c-main", &[("pareil", &[("SKILL.md", same.as_str())]), ("change", &[("SKILL.md", ahead.as_str())])]);

        invoke(&state, "skillsApm.install", json!({ "source": "a/avance" })).await.unwrap();
        let package = packages(&project_dir(&space)).unwrap().remove(0);
        assert_eq!((package.version.as_deref(), package.reference.as_deref()), (Some("1.3.2"), Some("^1.3.2")));
        assert_eq!(package.skills, ["change", "pareil"], "aucun skill sans paquet");
        assert!(std::fs::read_to_string(skill_dir(&space.root, "change").unwrap().join("SKILL.md")).unwrap().contains("tag"));
        // Une installation n’est pas une mise à jour : pas de version d’avant, pas de dossier de travail laissé.
        for left in [PREVIOUS, STAGE, REPLACED] {
            assert!(!space.local_dir().join(left).exists(), "{left}");
        }
    }

    /// Le verrou tient un tag exact, apm.yml suit une plage : une installation complète d’APM résout de nouveau ce
    /// paquet. Ni la mise à jour d’un autre, ni son installation, ni le retrait d’un skill ne le font monter sans accord.
    #[tokio::test(flavor = "multi_thread")]
    async fn accepting_one_package_never_moves_another() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let version = |key: &str| packages(&project_dir(&space)).unwrap().into_iter().find(|package| package.key == key).unwrap().version.unwrap();
        let release = |repo: &str, names: [&str; 2], number: &str| {
            let text = format!("---\nname: x\ndescription: {number}\n---\n");
            let files = [("SKILL.md", text.as_str())];
            publish(&remote, repo, number, &[(names[0], &files), (names[1], &files)]);
            tag(&remote, repo, &format!("v{number}"), number);
        };
        release("a/guide", ["guide", "guide-bis"], "1.0.0");
        release("a/notes", ["notes", "notes-bis"], "1.0.0");
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide", "skills": ["guide", "guide-bis"] })).await.unwrap();
        // Le verrou d’un paquet installé à un tag exact : pas de plage.
        let lock = project_dir(&space).join("apm.lock.yaml");
        let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&lock).unwrap()).unwrap();
        for field in ["constraint", "resolved_tag"] {
            value["dependencies"][0].as_object_mut().unwrap().remove(field).unwrap();
        }
        std::fs::write(&lock, value.to_string()).unwrap();
        release("a/guide", ["guide", "guide-bis"], "1.1.0");
        let range = || manifest_refs(&project_dir(&space).join("apm.yml"))["a/guide"].clone();
        assert_eq!(range().as_deref(), Some("^1.0.0"));

        invoke(&state, "skillsApm.install", json!({ "source": "a/notes", "skills": ["notes", "notes-bis"] })).await.unwrap();
        assert_eq!(version("a/guide"), "1.0.0", "installer un autre paquet");
        release("a/notes", ["notes", "notes-bis"], "1.1.0");
        let checked = invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        assert_eq!(checked["pending"].as_array().unwrap().len(), 2, "{checked}");
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.unwrap();
        assert_eq!((version("a/notes").as_str(), version("a/guide").as_str()), ("1.1.0", "1.0.0"), "accepter un autre paquet");
        invoke(&state, "skills.remove", json!({ "name": "notes" })).await.unwrap();
        assert_eq!(version("a/guide"), "1.0.0", "retirer un skill d’un autre paquet");
        // La plage suivie reste celle de la politique, et l’accord fait bien monter le paquet.
        assert_eq!(range().as_deref(), Some("^1.0.0"));
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/guide" })).await.unwrap();
        assert_eq!(version("a/guide"), "1.1.0");
    }

    /// Installer ou mettre à jour un paquet refait le projet à part : un skill d’un autre paquet, modifié sur place,
    /// garde ses changements et ses fichiers ajoutés.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_skill_changed_in_place_survives_the_work_on_another_package() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "a/guide", "g1", &[("guide", &[("SKILL.md", "---\nname: guide\ndescription: v1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/guide" })).await.unwrap();
        let guide = skill_dir(&space.root, "guide").unwrap();
        std::fs::write(guide.join("SKILL.md"), "à moi").unwrap();
        std::fs::write(guide.join("ajout.md"), "ajouté").unwrap();
        publish(&remote, "a/notes", "n1", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v1\n---\n")])]);
        tag(&remote, "a/notes", "v1.0.0", "n1");
        invoke(&state, "skillsApm.install", json!({ "source": "a/notes" })).await.unwrap();
        assert_eq!(std::fs::read_to_string(guide.join("SKILL.md")).unwrap(), "à moi", "installer un autre paquet");
        publish(&remote, "a/notes", "n2", &[("notes", &[("SKILL.md", "---\nname: notes\ndescription: v2\n---\n")])]);
        tag(&remote, "a/notes", "v1.1.0", "n2");
        invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/notes" })).await.unwrap();
        assert!(std::fs::read_to_string(skill_dir(&space.root, "notes").unwrap().join("SKILL.md")).unwrap().contains("v2"));
        assert_eq!(std::fs::read_to_string(guide.join("SKILL.md")).unwrap(), "à moi");
        assert_eq!(std::fs::read_to_string(guide.join("ajout.md")).unwrap(), "ajouté");
    }

    /// APM lie ses reçus au dossier du projet : ils suivent l’échange de dossiers d’une mise à jour et d’un retour
    /// arrière, sinon toute installation suivante est refusée. Un reçu périmé, laissé par un Alfred d’avant, est retiré.
    #[tokio::test(flavor = "multi_thread")]
    async fn apm_still_works_after_an_update_and_a_rollback() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        let release = |repo: &str, names: &[&str], number: &str| {
            let text = format!("---\nname: x\ndescription: {number}\n---\n");
            let files = [("SKILL.md", text.as_str())];
            let skills: Vec<(&str, &[(&str, &str)])> = names.iter().map(|name| (*name, &files[..])).collect();
            publish(&remote, repo, number, &skills);
            tag(&remote, repo, &format!("v{number}"), number);
        };
        for (repo, names) in [("a/guide", &["guide"][..]), ("a/duo", &["un", "deux", "trois"]), ("a/apres", &["apres"]), ("a/retour", &["retour"]), ("a/ancien", &["ancien"])] {
            release(repo, names, "1.0.0");
        }
        let install = |source: &'static str| {
            let state = state.clone();
            async move { invoke(&state, "skillsApm.install", json!({ "source": source })).await.unwrap_or_else(|error| panic!("{source} : {}", error.message)) }
        };
        install("a/guide").await;
        invoke(&state, "skillsApm.install", json!({ "source": "a/duo", "skills": ["un", "deux", "trois"] })).await.unwrap();
        let mine = || skill_dir(&space.root, "guide").unwrap().join("SKILL.md");
        std::fs::write(mine(), "à moi").unwrap();
        release("a/duo", &["un", "deux", "trois"], "1.1.0");
        invoke(&state, "skillsApm.checkUpdates", json!({})).await.unwrap();
        invoke(&state, "skillsApm.acceptUpdate", json!({ "package": "a/duo" })).await.unwrap();
        // Retirer un skill relance une installation complète, à côté d’un skill changé sur place.
        invoke(&state, "skills.remove", json!({ "name": "un" })).await.unwrap();
        install("a/apres").await;
        invoke(&state, "skillsApm.rollback", json!({})).await.unwrap();
        invoke(&state, "skills.remove", json!({ "name": "deux" })).await.unwrap();
        install("a/retour").await;
        assert_eq!(std::fs::read_to_string(mine()).unwrap(), "à moi");
        // Un Alfred d’avant échangeait les dossiers sans les reçus : l’identité du projet n’est plus celle du reçu.
        std::fs::write(project_dir(&space).join(".apm-local/installation"), "0".repeat(32)).unwrap();
        install("a/ancien").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_package_without_tag_stays_on_its_branch() {
        let Some((state, _dir, remote)) = setup() else { return };
        let space = state.space().unwrap();
        publish(&remote, "a/notag", "n1", &[("notag", &[("SKILL.md", "---\nname: notag\ndescription: n1\n---\n")])]);
        invoke(&state, "skillsApm.install", json!({ "source": "a/notag" })).await.unwrap();
        let package = packages(&project_dir(&space)).unwrap().remove(0);
        // Le verrou dit « version: 9.9.9 » (celle du paquet) : ce n’est pas une version suivie.
        assert_eq!((package.version, package.reference), (None, None));
        assert!(!std::fs::read_to_string(project_dir(&space).join("apm.yml")).unwrap().contains("ref"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn marketplaces_policies_and_skills_belong_to_one_space() {
        let Some((state, dir, remote)) = setup() else { return };
        let first = state.space().unwrap();
        std::fs::create_dir_all(remote.join("anthropics/catalogue")).unwrap();
        std::fs::write(
            remote.join("anthropics/catalogue/marketplace.json"),
            json!({ "name": "docs", "plugins": [{ "name": "pdf", "repo": "anthropics/skills", "skills": ["./skills/pdf"] }] }).to_string(),
        )
        .unwrap();
        publish(&remote, "anthropics/skills", "s1", &[("pdf", &[("SKILL.md", SKILL)])]);
        invoke(&state, "skillsApm.addMarketplace", json!({ "source": "anthropics/catalogue" })).await.unwrap();
        invoke(&state, "updatePolicy.set", json!({ "scope": "marketplace", "kind": "skills", "id": "docs", "policy": "auto" })).await.unwrap();
        invoke(&state, "skillsApm.install", json!({ "source": "pdf@docs" })).await.unwrap();
        // Le marketplace est branché dans la maison d’APM de l’espace, pas dans celle d’Alfred.
        assert!(space_home(&first).join("marketplaces.json").is_file());
        assert!(!apm_home(&state).join("marketplaces.json").exists());

        // Un autre espace : aucun marketplace, aucune politique, aucun skill APM.
        let second = Space::open_or_create(&dir.path().join("autre"), Some("Autre")).unwrap();
        state.set_space(Some(second.clone()));
        let listed = invoke(&state, "skillsApm.marketplaces", json!({})).await.unwrap();
        assert_eq!(listed["marketplaces"], json!([]), "{listed}");
        let policies = invoke(&state, "updatePolicy.get", json!({})).await.unwrap();
        assert_eq!(policies["marketplaces"], json!({}), "{policies}");
        assert_eq!(crate::marketplace::update_policy::of_marketplace(&second, "skills", Some("docs")), crate::marketplace::update_policy::Policy::Manual);
        assert!(skill_dir(&second.root, "pdf").is_none());

        // De retour dans le premier : tout y est encore.
        state.set_space(Some(first.clone()));
        let listed = invoke(&state, "skillsApm.marketplaces", json!({})).await.unwrap();
        assert_eq!(listed["marketplaces"][0]["name"], "docs", "{listed}");
        assert_eq!(crate::marketplace::update_policy::of_marketplace(&first, "skills", Some("docs")), crate::marketplace::update_policy::Policy::Auto);
        assert!(skill_dir(&first.root, "pdf").is_some());
    }

    #[test]
    fn versions_read_like_apm_reads_them() {
        assert_eq!(semver("v1.2.3"), Some([1, 2, 3]));
        assert_eq!(semver("guide-v0.4.1"), Some([0, 4, 1]));
        assert_eq!(semver("main"), None);
        assert_eq!(semver("1234567"), None, "un commit n’est pas une version");
        // ^0.39.0 exclut 0.40.0 (vérifié avec APM 0.40.1) : passer de 0.39 à 0.40 est une nouvelle majeure.
        assert!(compatibility("0.40.2") > compatibility("0.39.4"));
        assert_eq!(compatibility("1.9.0"), compatibility("1.0.0"));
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
