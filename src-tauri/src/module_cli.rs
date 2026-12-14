//! Outils en ligne de commande d’un module (`"cli"` de `module.json`, ou de `alfred.skill.json` de son skill) : des
//! programmes installés sur le poste (`gws`, `gh`…) que les pages du module appellent directement, sans fonction
//! écrite à la main (`cli("gws", ["gmail", "list"])` du SDK).
//!
//! Garde-fous : seuls les programmes déclarés par le module ; leur chemin trouvé par Alfred (PATH de connexion et
//! dossiers usuels, ou celui que l’utilisateur a choisi, gardé dans la base d’Alfred et jamais dans `module.json`) ;
//! jamais de shell, les arguments passent tels quels ; `allow` borne le premier argument ; environnement réduit, sans
//! secret ; délai ; chaque appel au Journal.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::Subject;
use crate::space::{ModuleManifest, Space};
use crate::state::AppState;

/// Délai d’un appel sans `timeout` donné, et délai maximal.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_TIMEOUT: Duration = Duration::from_secs(600);
/// Délai de `--version`.
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
/// Arguments au plus, et taille au plus de chacun.
const MAX_ARGS: usize = 200;
const MAX_ARG: usize = 32 * 1024;

/// Un outil en ligne de commande déclaré par un module.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CliDecl {
    /// Nom du programme, cherché dans le PATH (`gws`). Par défaut, le nom de l’outil.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Version attendue : `>=0.4`, `^1.2`, `1.2.3` (au moins celle-ci).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Commande d’installation par système : `mac`, `windows`, `linux`. Alfred la montre, ne la lance jamais.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub install: BTreeMap<String, String>,
    /// Premiers arguments permis (`["gmail", "drive"]`). Vide : tous.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
}

impl CliDecl {
    pub fn program(&self, name: &str) -> String {
        if self.command.trim().is_empty() { name.to_string() } else { self.command.trim().to_string() }
    }
}

/// Problèmes de forme d’une déclaration (`check`, `structure`).
pub fn declaration_problems(owner: &str, name: &str, decl: &CliDecl) -> Vec<String> {
    let mut problems = Vec::new();
    if !crate::space::valid_id(name) {
        problems.push(format!("{owner} : `cli` « {name} » n’est pas un nom valide (lettres minuscules, chiffres, tirets)."));
    }
    let program = decl.program(name);
    if program.contains(['/', '\\', ' ']) || program.starts_with('-') || program.starts_with('.') {
        problems.push(format!(
            "{owner} : `cli.{name}.command` doit être un nom de programme (« {program} ») ; le chemin, Alfred le trouve, ou l’utilisateur le choisit."
        ));
    }
    if let Some(version) = &decl.version {
        if requirement(version).is_none() {
            problems.push(format!("{owner} : `cli.{name}.version` « {version} » illisible (attendu : `>=0.4`, `^1.2`, `1.2.3`)."));
        }
    }
    for first in &decl.allow {
        if first.is_empty() || first.starts_with('-') || first.chars().any(|c| c.is_whitespace() || "*\"'`$;&|<>()".contains(c)) {
            problems.push(format!("{owner} : `cli.{name}.allow` : « {first} » n’est pas un nom de sous-commande."));
        }
    }
    for key in decl.install.keys() {
        if !["mac", "windows", "linux"].contains(&key.as_str()) {
            problems.push(format!("{owner} : `cli.{name}.install` : système inconnu « {key} » (mac, windows, linux)."));
        }
    }
    problems
}

// --- Versions ------------------------------------------------------------------------------------------------------

/// Première version `x.y[.z]` d’un texte (`gws 0.4.2 (abc)` → `[0, 4, 2]`).
pub fn version_in(text: &str) -> Option<Vec<u64>> {
    let bytes = text.as_bytes();
    let mut start = 0;
    while start < bytes.len() {
        if bytes[start].is_ascii_digit() && (start == 0 || !bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'v') {
            let rest = &text[start..];
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
            let parts: Vec<u64> = rest[..end].trim_end_matches('.').split('.').filter_map(|part| part.parse().ok()).collect();
            if parts.len() >= 2 {
                return Some(parts);
            }
            start += end.max(1);
        } else {
            start += 1;
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    AtLeast,
    Above,
    AtMost,
    Below,
    Exact,
    Caret,
    Tilde,
}

fn requirement(text: &str) -> Option<(Op, Vec<u64>)> {
    let text = text.trim();
    let (op, rest) = [(">=", Op::AtLeast), ("<=", Op::AtMost), (">", Op::Above), ("<", Op::Below), ("=", Op::Exact), ("^", Op::Caret), ("~", Op::Tilde)]
        .into_iter()
        .find_map(|(prefix, op)| text.strip_prefix(prefix).map(|rest| (op, rest)))
        .unwrap_or((Op::AtLeast, text));
    let rest = rest.trim().trim_start_matches('v');
    let parts: Vec<u64> = rest.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    (!parts.is_empty()).then_some((op, parts))
}

fn compare(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let length = a.len().max(b.len());
    let at = |list: &[u64], index: usize| list.get(index).copied().unwrap_or(0);
    (0..length).map(|index| at(a, index).cmp(&at(b, index))).find(|order| order.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
}

/// La version trouvée satisfait-elle l’attente ? `None` : attente illisible.
pub fn satisfies(found: &[u64], wanted: &str) -> Option<bool> {
    use std::cmp::Ordering::*;
    let (op, base) = requirement(wanted)?;
    let order = compare(found, &base);
    Some(match op {
        Op::AtLeast => order != Less,
        Op::Above => order == Greater,
        Op::AtMost => order != Greater,
        Op::Below => order == Less,
        Op::Exact => order == Equal,
        Op::Caret | Op::Tilde => {
            // ^1.2 : même majeure (ou même mineure sous 1.0) ; ~1.2 : même mineure.
            let fixed = if op == Op::Tilde || base.first() == Some(&0) { 2.min(base.len()) } else { 1 };
            order != Less && found.iter().take(fixed).eq(base.iter().take(fixed))
        }
    })
}

// --- Résolution ----------------------------------------------------------------------------------------------------

fn space_key(space: &Space) -> String {
    space.root.to_string_lossy().to_string()
}

fn path_key(space: &Space, module: &str, name: &str) -> String {
    format!("cli.path\u{1f}{}\u{1f}{module}\u{1f}{name}", space_key(space))
}

fn db(state: &AppState) -> AppResult<std::sync::MutexGuard<'_, rusqlite::Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

/// Chemin choisi par l’utilisateur pour cet outil (Réglages du module), s’il y en a un.
fn chosen_path(state: &AppState, space: &Space, module: &str, name: &str) -> Option<PathBuf> {
    let db = db(state).ok()?;
    crate::app_db::get_setting(&db, &path_key(space, module, name)).ok().flatten()?.as_str().map(PathBuf::from)
}

/// Le programme d’un outil : celui choisi par l’utilisateur, sinon celui du PATH de connexion et des dossiers usuels.
fn locate(state: &AppState, space: &Space, module: &str, name: &str, decl: &CliDecl) -> (Option<PathBuf>, bool) {
    if let Some(path) = chosen_path(state, space, module, name) {
        return (path.is_file().then_some(path), true);
    }
    (crate::agents::resolve_program(&decl.program(name)), false)
}

/// État d’un outil : trouvé ou non, sa version, l’attente, la commande d’installation de ce système.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliStatus {
    pub name: String,
    pub command: String,
    pub path: Option<String>,
    /// Le chemin vient de l’utilisateur.
    pub chosen: bool,
    pub version: Option<String>,
    pub expected: Option<String>,
    /// `ok`, `missing` (introuvable), `outdated` (trop vieux), `unknownVersion` (version illisible).
    pub state: &'static str,
    pub install: Option<String>,
    /// Commandes d’installation de chaque système, telles que déclarées (création du module).
    pub installs: BTreeMap<String, String>,
    pub allow: Vec<String>,
    /// L’outil vient du skill du module.
    pub from_skill: bool,
}

fn system() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

/// `--version` du programme, lancé sans shell.
fn probe_version(program: &Path) -> Option<String> {
    let output = crate::scripts::execute(&crate::scripts::Process {
        program: program.to_path_buf(),
        args: vec!["--version".to_string()],
        dir: std::env::temp_dir(),
        env: Vec::new(),
        input: Vec::new(),
        timeout: VERSION_TIMEOUT,
        timeout_message: "La version n’a pas répondu.".to_string(),
    })
    .ok()?;
    let text = format!("{}\n{}", output.stdout, output.stderr);
    version_in(&text).map(|parts| parts.iter().map(u64::to_string).collect::<Vec<_>>().join("."))
}

/// État de chaque outil du module (bloquant : lance `--version`).
pub fn statuses(state: &AppState, space: &Space, manifest: &ModuleManifest) -> Vec<CliStatus> {
    let from_skill = |name: &str| manifest.skill_link.as_ref().is_some_and(|link| link.cli.contains(&name.to_string()));
    manifest
        .cli
        .iter()
        .map(|(name, decl)| {
            let (path, chosen) = locate(state, space, &manifest.id, name, decl);
            let version = path.as_deref().and_then(probe_version);
            let state = match (&path, &version, &decl.version) {
                (None, _, _) => "missing",
                (Some(_), _, None) => "ok",
                (Some(_), None, Some(_)) => "unknownVersion",
                (Some(_), Some(found), Some(wanted)) => match version_in(found).and_then(|found| satisfies(&found, wanted)) {
                    Some(true) => "ok",
                    Some(false) => "outdated",
                    None => "unknownVersion",
                },
            };
            CliStatus {
                name: name.clone(),
                command: decl.program(name),
                path: path.map(|path| path.to_string_lossy().to_string()),
                chosen,
                version,
                expected: decl.version.clone(),
                state,
                install: decl.install.get(system()).cloned(),
                installs: decl.install.clone(),
                allow: decl.allow.clone(),
                from_skill: from_skill(name),
            }
        })
        .collect()
}

/// Ce que `check` signale : un outil introuvable ou trop vieux, avec la commande d’installation.
pub fn check_problems(state: &AppState, space: &Space, manifest: &ModuleManifest) -> Vec<String> {
    statuses(state, space, manifest)
        .into_iter()
        .filter_map(|status| {
            let install = status.install.as_deref().map(|command| format!(" Installation : `{command}`.")).unwrap_or_default();
            match status.state {
                "missing" => Some(format!(
                    "Module « {} » : l’outil `{}` est introuvable sur ce poste. L’installer, ou choisir son programme dans les Réglages du module.{install}",
                    manifest.id, status.command
                )),
                "outdated" => Some(format!(
                    "Module « {} » : `{}` {} est trop vieux (attendu {}).{install}",
                    manifest.id,
                    status.command,
                    status.version.unwrap_or_default(),
                    status.expected.unwrap_or_default()
                )),
                _ => None,
            }
        })
        .collect()
}

// --- Appel ---------------------------------------------------------------------------------------------------------

/// Arguments d’un appel : une liste de textes, sans octet nul ; le premier dans `allow` s’il est donné.
fn checked_args(name: &str, decl: &CliDecl, args: &Value) -> AppResult<Vec<String>> {
    let list = match args {
        Value::Null => Vec::new(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => Ok(text.clone()),
                Value::Number(_) | Value::Bool(_) => Ok(item.to_string()),
                _ => Err(AppError::new("`args` : chaque argument est un texte.")),
            })
            .collect::<AppResult<Vec<_>>>()?,
        _ => return Err(AppError::new("`args` : une liste d’arguments est attendue, par exemple [\"--titre\", \"Bilan\"].")),
    };
    if list.len() > MAX_ARGS || list.iter().any(|arg| arg.len() > MAX_ARG || arg.contains('\0')) {
        return Err(AppError::new(format!("`{name}` : arguments trop nombreux, trop longs ou invalides.")));
    }
    if !decl.allow.is_empty() && !list.first().is_some_and(|first| decl.allow.contains(first)) {
        return Err(AppError::new(format!(
            "`{name}` : le module ne permet que ces commandes : {}.",
            decl.allow.join(", ")
        )));
    }
    Ok(list)
}

/// Lance l’outil `name` du module pour une page : `{ code, stdout, stderr }`, ou la sortie JSON avec `json`.
pub async fn run(state: &Arc<AppState>, module: &str, caller: &str, args: &Value) -> AppResult<Value> {
    let name: String = arg(args, "name")?;
    let space = state.space()?;
    let manifest = space.module(module)?;
    let Some(decl) = manifest.cli.get(&name).cloned() else {
        return Err(AppError::new(format!(
            "Le module « {module} » ne déclare pas l’outil « {name} » : l’ajouter à `cli` de son module.json."
        )));
    };
    let list = checked_args(&name, &decl, args.get("args").unwrap_or(&Value::Null))?;
    let stdin: Option<String> = opt_arg(args, "stdin")?;
    let as_json = opt_arg::<bool>(args, "json")?.unwrap_or(false);
    let timeout = opt_arg::<f64>(args, "timeout")?
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .map(|seconds| Duration::from_secs_f64(seconds).min(MAX_TIMEOUT))
        .unwrap_or(DEFAULT_TIMEOUT);
    let (path, _) = locate(state, &space, module, &name, &decl);
    let Some(program) = path else {
        let install = decl.install.get(system()).map(|command| format!(" Installation : `{command}`.")).unwrap_or_default();
        return Err(AppError::new(format!(
            "L’outil `{}` est introuvable sur ce poste : l’installer, ou choisir son programme dans les Réglages du module.{install}",
            decl.program(&name)
        )));
    };
    let dir = space.module_dir(module);
    let started = Instant::now();
    let shown = format!("{} {}", decl.program(&name), list.first().map(String::as_str).unwrap_or_default()).trim().to_string();
    let process = crate::scripts::Process {
        program,
        args: list,
        dir,
        env: vec![("ALFRED_MODULE".to_string(), module.to_string())],
        input: stdin.unwrap_or_default().into_bytes(),
        timeout,
        timeout_message: format!("`{shown}` n’a pas répondu en {} s : il a été arrêté.", timeout.as_secs()),
    };
    let output = tokio::task::spawn_blocking(move || crate::scripts::execute(&process))
        .await
        .map_err(|_| AppError::new("L’appel de l’outil a été interrompu."))?;
    let duration = Some(started.elapsed().as_millis() as u64);
    let reference = format!("{module}/cli:{name}");
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            crate::functions::journal(state, "cli", &reference, false, duration, &format!("`{shown}` : {}", error.message), Some(&json!({ "caller": caller })));
            return Err(error);
        }
    };
    let code = output.code;
    let ok = output.success && !output.overflow;
    crate::functions::journal(
        state,
        "cli",
        &reference,
        ok,
        duration,
        &format!("`{shown}` appelé par {caller}, code {}", code.map(|code| code.to_string()).unwrap_or_else(|| "signal".into())),
        Some(&json!({ "caller": caller })),
    );
    if output.overflow {
        return Err(AppError::new(format!("La sortie de `{shown}` dépasse la taille permise.")));
    }
    if as_json {
        if !output.success {
            let message = output.stderr.trim().lines().last().unwrap_or_default().to_string();
            return Err(AppError::with_detail(
                format!("`{shown}` a échoué (code {}) : {message}", code.unwrap_or(-1)),
                json!({ "code": code, "stderr": output.stderr }),
            ));
        }
        return serde_json::from_str(output.stdout.trim()).map_err(|error| {
            AppError::with_detail(format!("`{shown}` n’a pas rendu du JSON : {error}"), json!({ "stdout": output.stdout }))
        });
    }
    Ok(json!({ "code": code, "stdout": output.stdout, "stderr": output.stderr }))
}

// --- Commandes -----------------------------------------------------------------------------------------------------

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(AppError::new("L’opération a été interrompue.")))
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        // Page du module : `cli(name, args, options)` du SDK.
        "frame.cli.run" => Some(
            async {
                let subject: Subject = arg(args, "subject")?;
                run(state, &subject.module, &subject.reference, args).await
            }
            .await,
        ),
        // Réglages du module : l’état de chaque outil (lance `--version`, hors du fil principal).
        "cli.list" => Some(
            async {
                let module: String = arg(args, "module")?;
                let state = state.clone();
                blocking(move || {
                    let space = state.space()?;
                    let manifest = space.module(&module)?;
                    Ok(json!(statuses(&state, &space, &manifest)))
                })
                .await
            }
            .await,
        ),
        // Création du module : ajoute, remplace (`decl`) ou retire (`decl: null`) un outil de `cli` dans module.json.
        "cli.declare" => Some(declare(state, args)),
        // Réglages du module : le programme choisi par l’utilisateur (sélecteur du système), ou `null` pour l’oublier.
        "cli.choose" => Some((|| {
            let module: String = arg(args, "module")?;
            let name: String = arg(args, "name")?;
            let path: Option<String> = opt_arg(args, "path")?;
            let space = state.space()?;
            if !space.module(&module)?.cli.contains_key(&name) {
                return Err(AppError::new(format!("Le module « {module} » ne déclare pas l’outil « {name} ».")));
            }
            if let Some(path) = &path {
                if !Path::new(path).is_file() {
                    return Err(AppError::new("Ce fichier n’existe pas."));
                }
            }
            let db = db(state)?;
            crate::app_db::set_setting(&db, &path_key(&space, &module, &name), &path.map_or(Value::Null, Value::String))?;
            Ok(Value::Null)
        })()),
        _ => None,
    }
}

/// Écrit la déclaration d’un outil dans `module.json` (création du module). Un outil du skill ne s’y change pas.
fn declare(state: &AppState, args: &Value) -> AppResult<Value> {
    let module: String = arg(args, "module")?;
    let name: String = arg(args, "name")?;
    let decl: Option<CliDecl> = match args.get("decl") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            serde_json::from_value(value.clone()).map_err(|error| AppError::new(format!("`decl` invalide : {error}")))?,
        ),
    };
    let space = state.space()?;
    let mut manifest = space.module(&module)?;
    if manifest.read_only() {
        return Err(AppError::new(format!(
            "Le module « {} » vient d’un marketplace : ses outils se règlent chez son auteur.",
            manifest.name
        )));
    }
    if manifest.skill_link.as_ref().is_some_and(|link| link.cli.contains(&name)) {
        return Err(AppError::new(format!("L’outil « {name} » vient du skill du module : il se change dans son alfred.skill.json.")));
    }
    match decl {
        Some(mut decl) => {
            decl.allow.retain(|first| !first.trim().is_empty());
            decl.install.retain(|_, command| !command.trim().is_empty());
            if let Some(problem) = declaration_problems("module.json", &name, &decl).into_iter().next() {
                return Err(AppError::new(problem));
            }
            manifest.cli.insert(name, decl);
        }
        None => {
            manifest.cli.remove(&name);
        }
    }
    space.write_module(&manifest)?;
    state.emit("space:changed", Value::Null);
    Ok(Value::Null)
}

/// Préfixes de commande que l’agent d’une conversation liée au module lance sans demande : `gws gmail`, ou `gws`
/// sans `allow`. Seulement les outils trouvés sur le poste.
pub fn agent_commands(state: &AppState, space: &Space, manifest: &ModuleManifest) -> Vec<String> {
    manifest
        .cli
        .iter()
        .filter(|(name, decl)| locate(state, space, &manifest.id, name, decl).0.is_some())
        .flat_map(|(name, decl)| {
            let program = decl.program(name);
            if decl.allow.is_empty() {
                vec![program]
            } else {
                decl.allow.iter().map(|first| format!("{program} {first}")).collect()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> (Arc<AppState>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("alfred")).unwrap();
        state.set_space(Some(Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap()));
        (state, dir)
    }

    fn module_with(state: &AppState, cli: Value) {
        let space = state.space().unwrap();
        let manifest: ModuleManifest = serde_json::from_value(json!({
            "id": "courrier", "name": "Courrier", "version": "0.1.0", "cli": cli
        }))
        .unwrap();
        space.write_module(&manifest).unwrap();
    }

    fn page() -> String {
        "courrier/accueil".to_string()
    }

    #[test]
    fn a_version_is_read_and_compared() {
        assert_eq!(version_in("gws 0.4.2 (abc123)"), Some(vec![0, 4, 2]));
        assert_eq!(version_in("gh version 2.62.0 (2024-11-14)"), Some(vec![2, 62, 0]));
        assert_eq!(version_in("v1.10"), Some(vec![1, 10]));
        assert_eq!(version_in("pas de version"), None);
        assert_eq!(satisfies(&[0, 4, 2], ">=0.4"), Some(true));
        // Comparaison numérique, pas en texte : 1.139.0 dépasse 1.40, écrit sans correctif.
        assert_eq!(satisfies(&[1, 139, 0], ">=1.40"), Some(true));
        assert_eq!(satisfies(&[1, 39, 9], ">=1.40"), Some(false));
        assert_eq!(satisfies(&[0, 3, 9], ">=0.4"), Some(false));
        assert_eq!(satisfies(&[1, 9, 0], "^1.2"), Some(true));
        assert_eq!(satisfies(&[2, 0, 0], "^1.2"), Some(false));
        assert_eq!(satisfies(&[0, 5, 0], "^0.4"), Some(false));
        assert_eq!(satisfies(&[1, 2, 7], "~1.2"), Some(true));
        assert_eq!(satisfies(&[1, 2, 0], "1.2.0"), Some(true));
        assert_eq!(satisfies(&[1, 2, 0], "<1.2"), Some(false));
        assert_eq!(satisfies(&[1, 2, 0], "plus récent"), None);
    }

    #[test]
    fn a_declaration_is_checked() {
        let good: CliDecl = serde_json::from_value(json!({ "version": ">=0.4", "install": { "mac": "brew install gws" }, "allow": ["gmail"] })).unwrap();
        assert!(declaration_problems("module.json", "gws", &good).is_empty());
        let bad: CliDecl = serde_json::from_value(json!({
            "command": "/usr/bin/gws", "version": "récent", "install": { "amiga": "x" }, "allow": ["gmail; rm -rf ~", "--force"]
        }))
        .unwrap();
        let problems = declaration_problems("module.json", "gws", &bad);
        assert_eq!(problems.len(), 5, "{problems:?}");
        // La forme fausse se voit dans `structure` de check.
        let (state, _dir) = test_state();
        module_with(&state, json!({ "gws": { "command": "../gws" } }));
        let snapshot = state.space().unwrap().snapshot().unwrap();
        assert!(snapshot.problems.iter().any(|problem| problem.message.contains("cli.gws.command")), "{:?}", snapshot.problems);
    }

    #[test]
    fn a_page_calls_only_the_tools_its_module_declares_and_their_allowed_commands() {
        let decl: CliDecl = serde_json::from_value(json!({ "allow": ["gmail", "drive"] })).unwrap();
        assert_eq!(checked_args("gws", &decl, &json!(["gmail", "list", 10, true])).unwrap(), ["gmail", "list", "10", "true"]);
        assert!(checked_args("gws", &decl, &json!(["admin", "delete"])).unwrap_err().message.contains("gmail, drive"));
        assert!(checked_args("gws", &decl, &json!([])).is_err());
        assert!(checked_args("gws", &decl, &json!(["--help"])).is_err());
        assert!(checked_args("gws", &decl, &json!("gmail list")).is_err());
        assert!(checked_args("gws", &decl, &json!(["gmail", { "a": 1 }])).is_err());
        assert!(checked_args("gws", &decl, &json!(["gmail", "a\0b"])).is_err());
        let open = CliDecl::default();
        assert!(checked_args("gws", &open, &json!([])).unwrap().is_empty());

        let (state, _dir) = test_state();
        module_with(&state, json!({ "gws": { "allow": ["gmail"] } }));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let error = runtime.block_on(run(&state, "courrier", &page(), &json!({ "name": "gh", "args": [] }))).unwrap_err();
        assert!(error.message.contains("ne déclare pas l’outil « gh »"), "{}", error.message);
        let error = runtime.block_on(run(&state, "courrier", &page(), &json!({ "name": "gws", "args": ["drive"] }))).unwrap_err();
        assert!(error.message.contains("ne permet que"), "{}", error.message);
    }

    #[test]
    fn a_missing_tool_is_reported_with_its_install_command() {
        let (state, _dir) = test_state();
        let install = if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "mac" } else { "linux" };
        module_with(&state, json!({ "absent": { "command": "alfred-outil-absent-xyz", "install": { install: "brew install absent" } } }));
        let space = state.space().unwrap();
        let manifest = space.module("courrier").unwrap();
        let status = &statuses(&state, &space, &manifest)[0];
        assert_eq!((status.state, status.install.as_deref()), ("missing", Some("brew install absent")));
        let problems = check_problems(&state, &space, &manifest);
        assert!(problems[0].contains("alfred-outil-absent-xyz") && problems[0].contains("brew install absent"), "{problems:?}");
        assert!(agent_commands(&state, &space, &manifest).is_empty());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let error = runtime.block_on(run(&state, "courrier", &page(), &json!({ "name": "absent", "args": [] }))).unwrap_err();
        assert!(error.message.contains("introuvable") && error.message.contains("brew install absent"), "{}", error.message);
    }

    /// Un faux outil : un script choisi par l’utilisateur, qui écrit chaque argument sur une ligne.
    #[cfg(unix)]
    fn fake_tool(state: &AppState, dir: &Path, version: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.join("faux-gws");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo \"faux-gws {version}\"; exit 0; fi\n\
                 if [ \"$2\" = json ]; then echo '{{\"messages\": 2}}'; exit 0; fi\n\
                 if [ \"$2\" = echec ]; then echo 'refusé' >&2; exit 3; fi\n\
                 if [ \"$2\" = stdin ]; then cat; exit 0; fi\n\
                 printf '%s\\n' \"$@\"\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let space = state.space().unwrap();
        let db = state.app_db.lock().unwrap();
        crate::app_db::set_setting(&db, &path_key(&space, "courrier", "gws"), &json!(program.to_string_lossy())).unwrap();
        program
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_runs_without_a_shell_and_each_call_goes_to_the_journal() {
        let (state, dir) = test_state();
        module_with(&state, json!({ "gws": { "version": ">=0.4", "allow": ["gmail"] } }));
        fake_tool(&state, dir.path(), "0.4.2");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let call = |args: Value| runtime.block_on(run(&state, "courrier", &page(), &args));
        // Les arguments passent tels quels : ni `;`, ni `$( )`, ni `*` ne sont lus par un shell.
        let marker = dir.path().join("pirate");
        let tricky = format!("; touch {}", marker.display());
        let result = call(json!({ "name": "gws", "args": ["gmail", tricky, "$(whoami)", "*"] })).unwrap();
        assert_eq!(result["code"], 0);
        assert_eq!(result["stdout"], format!("gmail\n{tricky}\n$(whoami)\n*\n"));
        assert!(!marker.exists());
        // JSON lu ; entrée standard ; un code non nul rejette la promesse avec `json`, et se rend sans.
        assert_eq!(call(json!({ "name": "gws", "args": ["gmail", "json"], "json": true })).unwrap(), json!({ "messages": 2 }));
        assert_eq!(call(json!({ "name": "gws", "args": ["gmail", "stdin"], "stdin": "bonjour" })).unwrap()["stdout"], "bonjour");
        assert_eq!(call(json!({ "name": "gws", "args": ["gmail", "echec"] })).unwrap()["code"], 3);
        let error = call(json!({ "name": "gws", "args": ["gmail", "echec"], "json": true })).unwrap_err();
        assert!(error.message.contains("code 3") && error.message.contains("refusé"), "{}", error.message);
        assert!(call(json!({ "name": "gws", "args": ["gmail"], "json": true })).unwrap_err().message.contains("JSON"));
        // Chaque appel au Journal, avec la page qui l’a fait.
        let space = state.space().unwrap();
        let entries = {
            let db = state.app_db.lock().unwrap();
            crate::app_db::read_journal(&db, &space_key(&space), Some("cli"), 20).unwrap()
        };
        assert_eq!(entries.len(), 6, "{entries:?}");
        assert!(entries.iter().all(|entry| entry["subject"] == "courrier/cli:gws"), "{entries:?}");
        assert!(entries.iter().any(|entry| entry["status"] == "error"));
        // Les Réglages et `check` : trouvé, à la bonne version ; l’agent lance `gws gmail` sans demande.
        let manifest = space.module("courrier").unwrap();
        let status = &statuses(&state, &space, &manifest)[0];
        assert_eq!((status.state, status.version.as_deref(), status.chosen), ("ok", Some("0.4.2"), true));
        assert!(check_problems(&state, &space, &manifest).is_empty());
        assert_eq!(agent_commands(&state, &space, &manifest), ["gws gmail"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_too_old_is_reported() {
        let (state, dir) = test_state();
        module_with(&state, json!({ "gws": { "version": ">=0.4", "install": { "mac": "brew upgrade gws", "linux": "x" } } }));
        fake_tool(&state, dir.path(), "0.3.1");
        let space = state.space().unwrap();
        let manifest = space.module("courrier").unwrap();
        assert_eq!(statuses(&state, &space, &manifest)[0].state, "outdated");
        let problems = check_problems(&state, &space, &manifest);
        assert!(problems[0].contains("0.3.1") && problems[0].contains(">=0.4"), "{problems:?}");
    }

    #[test]
    fn the_tools_of_a_skill_join_its_module_without_being_written() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        let skill = space.root.join("skills/courriel");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: courriel\ndescription: Courriel\n---\n# Courriel\n").unwrap();
        std::fs::write(skill.join("alfred.skill.json"), json!({ "cli": { "gws": { "allow": ["gmail"] } } }).to_string()).unwrap();
        let manifest: ModuleManifest = serde_json::from_value(json!({
            "id": "courrier", "name": "Courrier", "version": "0.1.0", "skill": "courriel",
            "cli": { "gh": {} }
        }))
        .unwrap();
        space.write_module(&manifest).unwrap();
        let read = space.module("courrier").unwrap();
        assert_eq!(read.cli.keys().collect::<Vec<_>>(), ["gh", "gws"]);
        assert!(crate::skill_modules::problems(&read).is_empty(), "{:?}", crate::skill_modules::problems(&read));
        let status = statuses(&state, &space, &read);
        assert!(status.iter().any(|tool| tool.name == "gws" && tool.from_skill));
        space.write_module(&read).unwrap();
        let written: Value = serde_json::from_str(&std::fs::read_to_string(space.module_dir("courrier").join("module.json")).unwrap()).unwrap();
        assert_eq!(written["cli"], json!({ "gh": {} }));
    }

    #[test]
    fn the_creator_declares_a_tool_in_module_json_but_not_one_of_the_skill() {
        let (state, _dir) = test_state();
        module_with(&state, json!({}));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let invoke = |args: Value| runtime.block_on(crate::dispatch::dispatch(state.clone(), "cli.declare", args));
        let decl = json!({ "version": ">=0.4", "install": { "mac": "brew install gws", "windows": "" }, "allow": ["gmail", ""] });
        invoke(json!({ "module": "courrier", "name": "gws", "decl": decl })).unwrap();
        let space = state.space().unwrap();
        let written: Value = serde_json::from_str(&std::fs::read_to_string(space.module_dir("courrier").join("module.json")).unwrap()).unwrap();
        assert_eq!(written["cli"], json!({ "gws": { "version": ">=0.4", "install": { "mac": "brew install gws" }, "allow": ["gmail"] } }));
        assert!(invoke(json!({ "module": "courrier", "name": "gws", "decl": { "command": "/bin/sh" } })).unwrap_err().message.contains("nom de programme"));
        assert!(invoke(json!({ "module": "courrier", "name": "Pas Bon", "decl": {} })).is_err());
        invoke(json!({ "module": "courrier", "name": "gws", "decl": null })).unwrap();
        assert!(space.module("courrier").unwrap().cli.is_empty());
    }

    #[test]
    fn the_settings_choice_of_a_program_is_checked_and_can_be_forgotten() {
        let (state, dir) = test_state();
        module_with(&state, json!({ "gws": {} }));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let invoke = |command: &str, args: Value| runtime.block_on(crate::dispatch::dispatch(state.clone(), command, args));
        assert!(invoke("cli.choose", json!({ "module": "courrier", "name": "gh", "path": null })).is_err());
        let missing = dir.path().join("absent");
        assert!(invoke("cli.choose", json!({ "module": "courrier", "name": "gws", "path": missing })).is_err());
        let program = dir.path().join("gws-choisi");
        std::fs::write(&program, "").unwrap();
        invoke("cli.choose", json!({ "module": "courrier", "name": "gws", "path": program })).unwrap();
        let listed = invoke("cli.list", json!({ "module": "courrier" })).unwrap();
        assert_eq!((listed[0]["chosen"].as_bool(), listed[0]["path"].as_str()), (Some(true), program.to_str()));
        // Rien n’est écrit dans module.json.
        let written = std::fs::read_to_string(state.space().unwrap().module_dir("courrier").join("module.json")).unwrap();
        assert!(!written.contains("gws-choisi"), "{written}");
        invoke("cli.choose", json!({ "module": "courrier", "name": "gws", "path": null })).unwrap();
        assert_eq!(invoke("cli.list", json!({ "module": "courrier" })).unwrap()[0]["chosen"], false);
    }
}
