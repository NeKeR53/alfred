//! Faire tourner un module : fonctions, scripts, états, tâches, événements, fichiers, recherche.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn functions::api::…>()` (`docs/domaines.md`).
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

use crate::accounts::api::AccountDecl;
use crate::error::{AppError, AppResult};
use crate::space::types::{ClientNeed, Space};
use crate::state::AppState;

// --- Fonctions, passages et appels entrants ----------------------------------------------------------------------

/// Une ligne du journal d’exécution de l’espace.
pub struct Line<'a> {
    pub kind: &'a str,
    pub subject: &'a str,
    pub ok: bool,
    pub duration_ms: Option<u64>,
    pub summary: &'a str,
    pub detail: Option<&'a Value>,
}

/// Les tâches de fond retenues le restent tant que la valeur vit.
pub type Held = Box<dyn std::any::Any + Send>;

/// En-têtes d’un appel entrant, dans leur ordre.
pub type Headers = [(String, Vec<u8>)];

/// Lancer une fonction de l’espace, la déclarer, journaliser, arrêter ce qui tourne et lire un appel entrant.
pub trait Functions: Send + Sync {
    /// `examples` : l’appelant montre des données d’exemple, l’appel aussi.
    fn call<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str, input: Value, caller: &'a str, examples: bool) -> BoxFuture<'a, AppResult<Value>>;
    /// Arguments et réponse de `functions.declare`.
    fn declare<'a>(&'a self, state: &'a Arc<AppState>, args: Value) -> BoxFuture<'a, AppResult<Value>>;
    fn remove<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str) -> BoxFuture<'a, AppResult<()>>;
    fn record(&self, state: &AppState, line: Line<'_>);
    /// Les tâches de fond de ces modules attendent.
    fn hold(&self, modules: &[String]) -> Held;
    /// Arrête les scripts et les noyaux lancés depuis ces dossiers, puis attend la fin des étapes en cours.
    fn stop(&self, modules: &[String], dirs: &[PathBuf], reason: &str);
    /// L’appel entrant prouve qu’il connaît le secret.
    fn proven(&self, secret: &str, headers: &Headers, query: &[(String, String)], body: &[u8]) -> bool;
    /// L’entrée que reçoit la fonction appelée de l’extérieur.
    fn incoming_input(&self, method: &str, headers: &Headers, query: &[(String, String)], body: &[u8]) -> Value;
}

/// Comparaison à temps constant : la durée ne révèle pas jusqu’où deux valeurs coïncident.
pub fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && left.iter().zip(right).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

/// HMAC-SHA256 (RFC 2104), écrit sur `sha2` pour ne pas ajouter de dépendance.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|value| value ^ byte);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(message).finalize();
    Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize().into()
}

// --- Programmes et déclarations d’un module ----------------------------------------------------------------------

/// Langage d’une fonction. `ts` (par défaut) s’exécute dans l’interface, les autres sont des scripts.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    #[default]
    Ts,
    Bash,
    Pwsh,
    Python,
}

impl Runtime {
    pub fn extension(self) -> &'static str {
        match self {
            Runtime::Ts => "ts",
            Runtime::Bash => "sh",
            Runtime::Pwsh => "ps1",
            Runtime::Python => "py",
        }
    }

    /// Le code ne contient que des commentaires et des lignes vides : il réussit sans rien faire.
    pub fn does_nothing(self, code: &str) -> bool {
        let (line, blocks): (&str, &[(&str, &str)]) = match self {
            Runtime::Ts => ("//", &[("/*", "*/")]),
            Runtime::Bash => ("#", &[]),
            Runtime::Pwsh => ("#", &[("<#", "#>")]),
            // Un texte seul en tête d’un fichier Python est sa description.
            Runtime::Python => ("#", &[("\"\"\"", "\"\"\""), ("'''", "'''")]),
        };
        let mut rest = code.trim_start_matches('\u{feff}').trim_start();
        while !rest.is_empty() {
            rest = if let Some((open, close)) = blocks.iter().find(|(open, _)| rest.starts_with(open)) {
                rest[open.len()..].split_once(close).map_or("", |(_, after)| after)
            } else if rest.starts_with(line) {
                rest.split_once('\n').map_or("", |(_, after)| after)
            } else {
                return false;
            }
            .trim_start();
        }
        true
    }

    pub fn is_script(self) -> bool {
        self != Runtime::Ts
    }

    pub fn is_ts(&self) -> bool {
        *self == Runtime::Ts
    }

    /// Nom de l’interpréteur et façon de l’installer, pour le message d’un interpréteur introuvable.
    pub fn missing_message(self) -> String {
        match self {
            Runtime::Ts => String::new(),
            Runtime::Bash => if cfg!(windows) {
                "Interpréteur bash introuvable : installer Git for Windows (Git Bash). Le bash de WSL n’est pas utilisé."
            } else {
                "Interpréteur bash introuvable dans le PATH."
            }
            .to_string(),
            Runtime::Pwsh => if cfg!(windows) {
                "Interpréteur PowerShell introuvable (ni pwsh ni powershell.exe)."
            } else {
                "Interpréteur PowerShell introuvable : installer PowerShell 7 (`brew install --cask powershell`), qui fournit `pwsh`."
            }
            .to_string(),
            Runtime::Python => if cfg!(windows) {
                "Interpréteur Python introuvable : installer Python 3 depuis python.org (l’alias du Microsoft Store ne suffit pas)."
            } else {
                "Interpréteur Python introuvable : installer Python 3 (`python3`)."
            }
            .to_string(),
        }
    }
}

/// Délai maximal d’un appel, comme pour une fonction TypeScript.
pub const TIMEOUT: Duration = Duration::from_secs(120);
#[derive(Debug, Clone, PartialEq)]
pub struct Interpreter {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// `agent` de `module.json`. Vide : rien d’imposé.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModuleAgent {
    /// `strict` (toujours demander), `workspace` (seulement son dossier) ou `ask` (demander hors de ses dossiers).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl ModuleAgent {
    pub fn is_empty(&self) -> bool {
        self.autonomy.is_none() && self.provider.is_none() && self.model.is_none() && self.effort.is_none()
    }
}

/// Harnais, modèle et effort propres à un module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleHarness {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Trouver un programme du poste, et dire ce qu’un module déclare pour les siens.
pub trait Programs: Send + Sync {
    /// Un programme nommé, dans le PATH de connexion.
    fn resolve(&self, name: &str) -> AppResult<PathBuf>;
    /// Comme `resolve`, avec le PATH de l’appelant et des dossiers en plus.
    fn find(&self, name: &str, path: &str, windows: bool, extra: &[PathBuf]) -> Option<PathBuf>;
    fn uv(&self) -> Option<PathBuf>;
    fn interpreter(&self, runtime: Runtime) -> Option<Interpreter>;
    /// Ce que `check` dit d’un interpréteur absent.
    fn missing(&self, runtime: Runtime) -> Option<String>;
    /// Ce que `check` dit de `python` dans `module.json`.
    fn python_problems(&self, requirements: &[String], version: Option<&str>, unknown: &[String]) -> Vec<String>;
    /// Préfixes de commande des outils du module trouvés sur le poste.
    fn agent_commands(&self, state: &AppState, space: &Space, module: &str) -> Vec<String>;
    fn module_harness(&self, state: &AppState, module: &str) -> Option<ModuleHarness>;
    /// Ce que `check` dit de `agent` dans `module.json`.
    fn agent_problems(&self, agent: &ModuleAgent) -> Vec<String>;
}

/// Interpréteur d’un langage, cherché dans `path` puis, sous Windows, dans les dossiers de Git.
pub fn interpreter_in(runtime: Runtime, path: &str) -> Option<Interpreter> {
    #[allow(unused_mut)]
    let mut extra = Vec::new();
    #[cfg(windows)]
    for variable in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(variable) {
            extra.push(PathBuf::from(&base).join("Git").join("bin"));
            extra.push(PathBuf::from(&base).join("Programs").join("Git").join("bin"));
        }
    }
    find_interpreter(runtime, path, cfg!(windows), &extra)
}

/// Un dossier que l’on n’utilise pas : le `bash.exe` de System32 lance WSL, et `WindowsApps` ne contient que des
/// alias qui ouvrent le Microsoft Store.
fn excluded(dir: &str, windows: bool) -> bool {
    let lower = dir.to_ascii_lowercase().replace('/', "\\");
    windows && (lower.ends_with("\\windows\\system32") || lower.contains("\\windowsapps"))
}

pub fn find_interpreter(runtime: Runtime, path: &str, windows: bool, extra: &[PathBuf]) -> Option<Interpreter> {
    let separator = if windows { ';' } else { ':' };
    let lookup = |name: &str, skip_system: bool| -> Option<PathBuf> {
        let file = if windows { format!("{name}.exe") } else { name.to_string() };
        path.split(separator)
            .filter(|dir| !dir.is_empty())
            .filter(|dir| !(skip_system && excluded(dir, windows)))
            .map(PathBuf::from)
            .chain(extra.iter().cloned())
            .map(|dir| dir.join(&file))
            .find(|candidate| candidate.is_file())
    };
    let found = |program: PathBuf, args: &[&str]| Interpreter {
        program,
        args: args.iter().map(|arg| arg.to_string()).collect(),
    };
    match runtime {
        Runtime::Ts => None,
        Runtime::Bash => lookup("bash", true).map(|program| found(program, &[])),
        Runtime::Pwsh => {
            let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"];
            lookup("pwsh", false)
                .or_else(|| if windows { lookup("powershell", false) } else { None })
                .map(|program| found(program, &args))
        }
        Runtime::Python => lookup("python3", true)
            .or_else(|| lookup("python", true))
            .map(|program| found(program, &[]))
            .or_else(|| if windows { lookup("py", false).map(|program| found(program, &["-3"])) } else { None }),
    }
}

// --- Outil en ligne de commande d’un module ----------------------------------------------------------------------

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
    /// Commande d’installation par système : `mac`, `windows`, `linux`. Alfred la montre, ne la lance jamais ; sous
    /// Windows, l’onboarding propose à la place `scoop install` (voir `scoop_package`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub install: BTreeMap<String, String>,
    /// Premiers arguments permis (`["gmail", "drive"]`). Vide : tous.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
    /// Comment l’outil reçoit un compte du module, quand l’appel en nomme un.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountDecl>,
}

impl CliDecl {
    pub fn program(&self, name: &str) -> String {
        if self.command.trim().is_empty() { name.to_string() } else { self.command.trim().to_string() }
    }
}

/// Problèmes de forme d’une déclaration (`check`, `structure`).
pub fn declaration_problems(owner: &str, name: &str, decl: &CliDecl, needs: &[ClientNeed]) -> Vec<String> {
    let mut problems = Vec::new();
    if !crate::space::types::valid_id(name) {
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
    if let Some(account) = &decl.account {
        problems.extend(crate::accounts::api::problems(owner, name, account, needs));
    }
    problems
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    AtLeast,
    Above,
    AtMost,
    Below,
    Exact,
    Caret,
    Tilde,
}

pub fn requirement(text: &str) -> Option<(Op, Vec<u64>)> {
    let text = text.trim();
    let (op, rest) = [(">=", Op::AtLeast), ("<=", Op::AtMost), (">", Op::Above), ("<", Op::Below), ("=", Op::Exact), ("^", Op::Caret), ("~", Op::Tilde)]
        .into_iter()
        .find_map(|(prefix, op)| text.strip_prefix(prefix).map(|rest| (op, rest)))
        .unwrap_or((Op::AtLeast, text));
    let rest = rest.trim().trim_start_matches('v');
    let parts: Vec<u64> = rest.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    (!parts.is_empty()).then_some((op, parts))
}

// --- États, partage et canaux ------------------------------------------------------------------------------------

/// Sous-clé d’un état : ses seuls paramètres déclarés, non nuls, en JSON aux clés triées (`""` sans paramètres).
pub fn params_key(names: &[&str], source: &Value) -> String {
    if names.is_empty() {
        return String::new();
    }
    let mut chosen = Map::new();
    for name in names {
        if let Some(value) = source.get(*name).filter(|value| !value.is_null()) {
            chosen.insert(name.to_string(), value.clone());
        }
    }
    // `Map` de serde_json garde ses clés triées : la chaîne est stable.
    Value::Object(chosen).to_string()
}

/// Ce que la page envoie par un WebSocket.
#[derive(Debug)]
pub enum Outgoing {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

/// Texte ou binaire envoyé par une écriture.
pub const MAX_WRITE: usize = 64 * 1024;

/// Réglage d’un module partagé, propre à ce poste et à cet espace de travail.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Link {
    pub url: String,
    pub last_sync: Option<String>,
    pub last_error: Option<String>,
    /// Lignes reçues et envoyées à la dernière synchronisation, et conflits résolus.
    pub received: usize,
    pub sent: usize,
    pub conflicts: usize,
}

/// Les états des modules, leur partage d’équipe et les canaux qu’une page lit en continu.
pub trait Live: Send + Sync {
    /// Arguments et réponse de `frame.states.get`.
    fn state<'a>(&'a self, state: &'a Arc<AppState>, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>>;
    /// Les états partagés de l’espace, pour un agent.
    fn overview(&self, space: &Space) -> Value;
    fn forget_module(&self, state: &AppState, space: &Space, module: &str);
    fn forget_client(&self, state: &AppState, space: &Space, client: &str, instance: Option<&str>);
    /// Une écriture est partie chez un service par `reference` (`module/fonction`) : les états affichés se relisent.
    fn client_changed(&self, state: &AppState, space: &Space, module: &str, reference: &str, client: &str, instance: &str);
    fn link(&self, state: &AppState, space: &Space, module: &str) -> AppResult<Option<Link>>;
    /// Ce que `check` dit du partage d’un module.
    fn share_problems(&self, space: &Space, module: &str) -> Vec<String>;
    /// `outgoing` : les écritures de la page (WebSocket).
    fn open_channel(&self, space: &str, module: &str, client: &str, kind: &'static str, outgoing: Option<mpsc::Sender<Outgoing>>) -> AppResult<String>;
    /// La tâche qui alimente le canal, arrêtée à sa fermeture.
    fn attach_channel(&self, id: &str, task: tokio::task::AbortHandle);
    /// `false` : le canal est fermé.
    fn push(&self, id: &str, event: Value) -> bool;
    fn finish(&self, id: &str, reason: &str, error: bool);
    /// Les commandes `frame.channels.*`.
    fn channels<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>>;
}

// --- Fichiers et index d’un module -------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub sha256: String,
    pub created_at: String,
}

pub fn mime_for(name: &str) -> &'static str {
    let extension = Path::new(name).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("txt" | "log") => "text/plain",
        Some("md") => "text/markdown",
        Some("csv") => "text/csv",
        Some("json") => "application/json",
        Some("html" | "htm") => "text/html",
        Some("xml") => "application/xml",
        Some("zip") => "application/zip",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("doc") => "application/msword",
        Some("xls") => "application/vnd.ms-excel",
        Some("odt") => "application/vnd.oasis.opendocument.text",
        Some("ods") => "application/vnd.oasis.opendocument.spreadsheet",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("mp4") => "video/mp4",
        Some("eml") => "message/rfc822",
        _ => "application/octet-stream",
    }
}

/// Requête FTS5 tirée d’un texte libre : chaque mot doit apparaître ; avec `prefix`, chacun peut n’être qu’un
/// début de mot (recherche pendant la frappe).
pub fn free_text_query(text: &str, prefix: bool) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| if prefix { format!("\"{word}\"*") } else { format!("\"{word}\"") })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Fichier en cours d’écriture : invisible du module avant `finish`, supprimé s’il est abandonné.
pub struct IncomingFile {
    /// Où écrire le contenu.
    pub path: PathBuf,
    /// Rend le fichier visible, avec la taille et l’empreinte calculées pendant l’écriture.
    pub finish: Box<dyn FnOnce(u64, String) -> AppResult<FileInfo> + Send>,
}

/// Ce qu’un index refuse.
pub struct IndexProblem {
    pub file: String,
    pub message: String,
}

/// Les fichiers d’un module et les index qu’Alfred tient sur ses données.
pub trait ModuleData: Send + Sync {
    fn file(&self, space: &Space, module: &str, id: &str) -> AppResult<FileInfo>;
    fn file_path(&self, space: &Space, module: &str, id: &str) -> AppResult<PathBuf>;
    fn read(&self, space: &Space, module: &str, id: &str) -> AppResult<(FileInfo, Vec<u8>)>;
    fn save(&self, space: &Space, module: &str, name: &str, mime: Option<&str>, bytes: &[u8]) -> AppResult<FileInfo>;
    fn receive(&self, space: &Space, module: &str, name: &str, mime: Option<&str>) -> AppResult<IncomingFile>;
    /// Recherche, recherche par le sens et historique suivent la structure des tables.
    fn sync_indexes(&self, space: &Space, module: &str) -> Vec<IndexProblem>;
    fn forget_indexes(&self, space: &Space, module: &str) -> AppResult<()>;
    /// Du texte est devenu lisible (modèle d’OCR prêt) : les fichiers en attente se relisent.
    fn read_pending_files(&self);
    /// Recherche plein texte : mots libres et débuts de mots.
    fn search(&self, space: &Space, module: &str, index: &str, text: &str, limit: usize) -> AppResult<Value>;
    fn search_by_meaning(&self, space: &Space, module: &str, index: &str, text: &str, limit: usize, model: &dyn Embedder) -> AppResult<Value>;
}

// --- Modèle de la recherche par le sens --------------------------------------------------------------------------

/// Un objet rendu par `Embeddings`, pas un port : il n’a rien à enregistrer.
///
/// Calcule des vecteurs normalisés. `query` : une question ; sinon un passage indexé.
pub(crate) trait Embedder: Send + Sync {
    fn embed(&self, texts: &[String], query: bool) -> AppResult<Vec<Vec<f32>>>;
    /// Le modèle, noté avec l’index : un autre modèle fait tout recalculer.
    fn model(&self) -> &str;
    /// Le modèle `name`, celui d’un index d’avant, s’il peut encore répondre pendant que le nouvel index se prépare.
    fn former(&self, _name: &str) -> Option<Arc<dyn Embedder>> {
        None
    }
    /// Charge le modèle d’avance, s’il se charge.
    fn warm(&self) {}
    /// Rend la mémoire du modèle s’il n’a pas servi depuis `idle`.
    fn rest(&self, _idle: Duration) {}
}

/// Le modèle des vecteurs : son état, son téléchargement et son usage.
pub trait Embeddings: Send + Sync {
    /// Le modèle choisi, local ou en ligne ; `None` : aucun.
    fn embedder(&self, state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>>;
    /// Seulement un modèle installé sur cet ordinateur.
    fn local(&self, state: &AppState) -> AppResult<Option<Arc<dyn Embedder>>>;
    fn missing_model(&self) -> AppError;
    /// Les modules que la recherche par le sens ne lit pas.
    fn excluded(&self, state: &AppState) -> AppResult<BTreeSet<String>>;
    fn serving(&self, state: &AppState) -> bool;
    fn status(&self, state: &AppState) -> Value;
    /// La commande `semantic.download`.
    fn download<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, Option<AppResult<Value>>>;
    fn remove_former(&self, state: &AppState, repo: &str) -> AppResult<()>;
    fn provider_changed(&self);
    fn warm(&self, state: &Arc<AppState>);
}
