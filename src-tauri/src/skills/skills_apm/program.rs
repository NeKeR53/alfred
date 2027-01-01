//! Le programme APM : lequel, sa version, son installation, et ce que dit un arrêt.

#[cfg(test)]
use super::testing;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::skills::adapters::{apm_files, apm_process, programs, skill_dirs};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Version d’apm-cli installée par Alfred : celle qu’il connaît.
pub const APM_VERSION: &str = "0.40.1";

/// Une commande d’APM qui ne finit pas (réseau bloqué) est arrêtée.
const TIMEOUT: Duration = Duration::from_secs(600);

/// L’installation d’APM par uv (téléchargement de Python et d’apm-cli) : arrêtée passé ce délai.
const SETUP_TIMEOUT: Duration = Duration::from_secs(300);

/// Hébergeurs dont Alfred garde un jeton pour APM : identifiant, variable d’APM, libellé, page de création.
pub const HOSTS: [(&str, &str, &str, &str); 3] = [
    ("github", "GITHUB_APM_PAT", "GitHub", "https://github.com/settings/personal-access-tokens/new"),
    ("gitlab", "GITLAB_APM_PAT", "GitLab", "https://gitlab.com/-/user_settings/personal_access_tokens"),
    ("ado", "ADO_APM_PAT", "Azure DevOps", "https://dev.azure.com/_usersSettings/tokens"),
];

pub(super) fn secret_id(host: &str) -> String {
    format!("apm-{host}")
}

// ---------------------------------------------------------------------------------------------------------------
// Programme APM
// ---------------------------------------------------------------------------------------------------------------

/// Dossier d’APM dans les données d’Alfred.
pub(super) fn tool_root(state: &AppState) -> PathBuf {
    state.data_dir.join("apm")
}

/// Maison d’APM hors de tout espace (sa version, son installation) : rien n’y est branché.
pub(super) fn apm_home(state: &AppState) -> PathBuf {
    tool_root(state).join("home")
}

pub(super) const SPACE_HOME: &str = "apm-home";

/// Maison d’APM d’un espace : ses marketplaces de skills et leurs catalogues.
pub fn space_home(space: &Space) -> PathBuf {
    space.local_dir().join(SPACE_HOME)
}

/// Maison d’APM pour une commande lancée dans `cwd` : celle de l’espace dont `cwd` est un dossier local (le projet
/// APM, un projet à part, ou `.alfred/` lui-même), sinon celle d’Alfred.
pub(super) fn home_for(state: &AppState, cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == crate::kernel::space::LOCAL_DIR))
        .map(|local| local.join(SPACE_HOME))
        .unwrap_or_else(|| apm_home(state))
}

/// Version la plus ancienne d’APM dont Alfred connaît les commandes et le verrou.
pub const APM_MINIMUM: &str = "0.40.0";
/// Chemin d’APM réglé par l’utilisateur, dans les données d’Alfred.
pub(super) const PATH_FILE: &str = "program.txt";

/// D’où vient l’APM utilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// Chemin réglé dans Alfred.
    Configured,
    /// APM installé sur le poste par l’utilisateur (PATH ou dossier habituel d’un installeur).
    Desk,
    /// APM installé par Alfred, pour lui seul (uv, dans ses données).
    Alfred,
}

impl Origin {
    pub(super) fn key(self) -> &'static str {
        match self {
            Origin::Configured => "configured",
            Origin::Desk => "desk",
            Origin::Alfred => "alfred",
        }
    }
}

/// Dossiers où les installeurs d’APM posent `apm`, en plus du PATH : script officiel et uv/pipx (`~/.local/bin`),
/// Homebrew, Scoop, et le dossier des programmes de l’utilisateur sous Windows.
pub(super) fn desk_dirs(windows: bool, env: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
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
pub(super) fn locate(configured: Option<PathBuf>, path: &str, windows: bool, extra: &[PathBuf], own: &Path) -> Option<(PathBuf, Origin)> {
    if let Some(configured) = configured.filter(|file| skill_dirs::has_file(file)) {
        return Some((configured, Origin::Configured));
    }
    if let Some(found) = programs::apm(path, windows, extra) {
        return Some((found, Origin::Desk));
    }
    skill_dirs::has_file(own).then(|| (own.to_path_buf(), Origin::Alfred))
}

pub(super) fn configured_path(state: &AppState) -> Option<PathBuf> {
    let text = apm_files::text(&tool_root(state).join(PATH_FILE)).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

pub(super) fn own_program(state: &AppState) -> PathBuf {
    tool_root(state).join("bin").join(if cfg!(windows) { "apm.exe" } else { "apm" })
}

pub(super) fn located(state: &AppState) -> Option<(PathBuf, Origin)> {
    let windows = cfg!(windows);
    let extra = desk_dirs(windows, programs::variable);
    locate(configured_path(state), programs::search_path(), windows, &extra, &own_program(state))
}

/// Programme `apm` et ses premiers arguments. Les tests le remplacent par un faux (`testing::fake`).
pub(super) fn program(state: &AppState) -> Option<(PathBuf, Vec<String>)> {
    #[cfg(test)]
    if let Some(fake) = testing::fake_for(&state.data_dir) {
        return Some(fake);
    }
    located(state).map(|(bin, _)| (bin, Vec::new()))
}

/// Règle le chemin d’APM (vide : le retire). Le programme doit répondre à `--version`.
pub(super) fn set_path(state: &AppState, path: &str) -> AppResult<Value> {
    let file = tool_root(state).join(PATH_FILE);
    let path = path.trim().trim_matches('"');
    if path.is_empty() {
        // Un chemin resté sur le disque serait encore utilisé : l’échec remonte.
        apm_files::remove_file(&file)?;
        forget_version(state);
        return Ok(json!({ "saved": false }));
    }
    let program = PathBuf::from(path);
    if !skill_dirs::has_file(&program) {
        let exe = if cfg!(windows) { ".exe" } else { "" };
        return Err(AppError::new(format!("Aucun fichier à « {path} ». Donnez le chemin complet d’apm{exe}.")));
    }
    let tool = apm_process::Tool { program: &program, args: vec!["--version".into()], cwd: None, env: vec![("NO_COLOR", "1".into())], env_remove: Vec::new() };
    let answer = supervised(state, tool, Duration::from_secs(30), "APM")?;
    if !answer.ok {
        return Err(AppError::new(format!("Ce programme ne répond pas comme APM : {}", plain(&format!("{}\n{}", answer.stdout, answer.stderr)))));
    }
    apm_files::folder(&tool_root(state))?;
    apm_files::write(&file, path)?;
    forget_version(state);
    Ok(json!({ "saved": true }))
}

/// Résultat d’une commande d’APM.
#[derive(Debug)]
pub(super) struct Run {
    pub(super) ok: bool,
    pub(super) output: String,
}

/// Sortie d’APM sans ses couleurs ni ses cadres : le texte d’une erreur, lisible.
pub(super) fn plain(text: &str) -> String {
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
pub(super) fn run(state: &AppState, cwd: &Path, args: &[&str]) -> AppResult<Run> {
    let (bin, prefix) = program(state).ok_or_else(|| AppError::new("APM n’est pas installé : « Installer APM » d’abord."))?;
    let home = home_for(state, cwd);
    apm_files::folder(&home)?;
    let mut env: Vec<(&'static str, OsString)> = vec![
        ("APM_HOME", home.into()),
        ("APM_NON_INTERACTIVE", "1".into()),
        ("APM_NO_SCRIPTS", "1".into()),
        ("NO_COLOR", "1".into()),
        ("COLUMNS", "200".into()),
        ("PYTHONIOENCODING", "utf-8".into()),
        ("PATH", programs::search_path().into()),
    ];
    // Un verrou présent ferait de chaque `apm install` un `--frozen` sous CI.
    let mut env_remove = vec!["CI"];
    let secrets = state.port::<dyn crate::accounts::api::Secrets>();
    for (host, variable, _, _) in HOSTS {
        match secrets.read(&secret_id(host)) {
            Ok(Some(secret)) => {
                if let Some(token) = crate::accounts::api::field(Some(&secret), "token") {
                    env.push((variable, token.into()));
                }
            }
            _ => env_remove.push(variable),
        }
    }
    let args = prefix.into_iter().chain(args.iter().map(|arg| arg.to_string())).collect();
    let answer = supervised(state, apm_process::Tool { program: &bin, args, cwd: Some(cwd), env, env_remove }, TIMEOUT, "APM")?;
    let output = plain(&format!("{}\n{}", answer.stdout, answer.stderr));
    Ok(Run { ok: answer.ok, output })
}

// ---------------------------------------------------------------------------------------------------------------
// Processus d’APM et d’uv : ce que dit un arrêt
// ---------------------------------------------------------------------------------------------------------------

pub(super) fn cancelled_error() -> AppError {
    AppError::with_detail("Annulé : APM a été arrêté. Rien n’a changé dans l’espace de travail.", json!({ "cancelled": true }))
}

/// Lance l’outil, délai et « Annuler » compris ; `who` le nomme dans le message d’un arrêt.
pub(super) fn supervised(state: &AppState, tool: apm_process::Tool, limit: Duration, who: &str) -> AppResult<apm_process::Output> {
    apm_process::run(&state.data_dir, tool, limit).map_err(|stopped| match stopped {
        apm_process::Stopped::Cancelled => cancelled_error(),
        apm_process::Stopped::Start(error) => AppError::new(format!("{who} ne démarre pas : {error}")),
        apm_process::Stopped::Lost(error) => AppError::new(format!("{who} : {error}")),
        apm_process::Stopped::Late => AppError::new(format!(
            "{who} n’a pas répondu en {} min : arrêté. Vérifiez la connexion au réseau (proxy compris), puis réessayez.",
            limit.as_secs() / 60
        )),
    })
}

/// Le texte d’un échec d’APM : ses lignes d’erreur et d’alerte, sinon sa fin.
pub(super) fn failure(what: &str, run: &Run) -> AppError {
    let lines: Vec<&str> = run.output.lines().collect();
    let marked: Vec<&str> =
        lines.iter().copied().filter(|line| line.contains("[x]") || line.contains("[!]") || line.contains("Error")).collect();
    let shown = if marked.is_empty() { lines[lines.len().saturating_sub(8)..].to_vec() } else { marked };
    AppError::with_detail(format!("{what} : {}", shown.join("\n").trim()), json!({ "output": run.output, "scan": scan_blocked(run) }))
}

/// Le scan de sécurité d’APM a refusé le paquet (caractères cachés).
pub(super) fn scan_blocked(run: &Run) -> bool {
    let text = run.output.to_lowercase();
    text.contains("security finding") || text.contains("hidden characters")
}

/// État d’APM pour la page : installé ou non, uv présent, jetons enregistrés, mises à jour en attente.
/// Version de l’APM utilisé, gardée pour la vie de l’app : `apm --version` coûte cher (un Python qui démarre, lent
/// sous Windows) et les onglets Skills et Marketplaces lisent l’état à chaque ouverture. La clé est le dossier de
/// données et le programme : un autre chemin réglé ou un APM installé ensuite se relit (`forget_version`).
pub(super) static VERSIONS: std::sync::Mutex<BTreeMap<(PathBuf, PathBuf), Option<String>>> = std::sync::Mutex::new(BTreeMap::new());
#[cfg(test)]
pub(super) static VERSION_RUNS: std::sync::Mutex<BTreeMap<PathBuf, usize>> = std::sync::Mutex::new(BTreeMap::new());

pub(super) fn version_of(state: &AppState, bin: &Path) -> Option<String> {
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
pub(super) fn forget_version(state: &AppState) {
    VERSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|(dir, _), _| dir != &state.data_dir);
}

/// Installe APM par uv dans les données d’Alfred, à la version qu’Alfred connaît.
pub(super) fn setup(state: &AppState) -> AppResult<Value> {
    #[cfg(test)]
    if testing::fake_for(&state.data_dir).is_some() {
        return Ok(json!({ "installed": true }));
    }
    let uv = programs::uv().ok_or_else(|| {
        AppError::new("APM s’installe avec uv, introuvable sur cet ordinateur. Installer uv (`brew install uv` sur Mac, ou https://docs.astral.sh/uv/getting-started/installation/), puis réessayer.")
    })?;
    let root = tool_root(state);
    apm_files::folder(&root)?;
    let tool = apm_process::Tool {
        program: &uv,
        args: ["tool", "install", "--force", &format!("apm-cli=={APM_VERSION}")].map(str::to_string).to_vec(),
        cwd: None,
        env: vec![
            ("UV_TOOL_DIR", root.join("tools").into()),
            ("UV_TOOL_BIN_DIR", root.join("bin").into()),
            ("UV_NO_PROGRESS", "1".into()),
            ("PATH", programs::search_path().into()),
        ],
        env_remove: Vec::new(),
    };
    let answer = supervised(state, tool, SETUP_TIMEOUT, "L’installation d’APM")?;
    if !answer.ok {
        let text = plain(&answer.stderr);
        let tail: Vec<&str> = text.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(AppError::new(format!("Installation d’APM impossible : {}", tail.join("\n"))));
    }
    forget_version(state);
    crate::skills::notices::journal(state, "skills", "apm", true, None, &format!("APM {APM_VERSION} installé"), None);
    Ok(json!({ "installed": program(state).is_some() }))
}
