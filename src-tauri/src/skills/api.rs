//! Skills des agents et Code Mode : dossiers, commandes, clés, scripts gardés.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn skills::api::…>()` (`docs/domaines.md`).

use std::any::Any;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::app_db::AgentScope;
use crate::kernel::error::AppResult;
use crate::space::api::ModuleManifest;
use crate::kernel::space::{Space, LOCAL_DIR};
use crate::kernel::state::AppState;

pub mod shell;
pub mod skill_files;

/// Les identifiants des harnais, dans l’ordre où leurs dossiers de skills se lisent.
pub const PROVIDERS: [&str; 3] = ["claude", "codex", "opencode"];

/// Pourquoi une écriture part sans carte.
pub const FREE_REASON: &str = "sans carte, l’autonomie de la conversation ne la demande pas";

/// Appelant d’une fonction lancée par ses tests.
pub const CHECK_CALLER: &str = "vérification";

/// Jamais copiés ni comptés dans l’empreinte : dépôt imbriqué et fichiers que le système d’exploitation sème.
pub const SKIPPED: [&str; 3] = [".git", ".DS_Store", "Thumbs.db"];

// ---------------------------------------------------------------------------------------------------------------
// Ce que les skills demandent aux agents, à la construction des modules et aux mises à jour
// ---------------------------------------------------------------------------------------------------------------

/// Les gardes du shell d’un agent, pour lancer une commande de skill comme lui.
pub trait SessionGates: Send + Sync {
    /// Celles de la session ouverte ; `None` sans session surveillée.
    fn of_conversation(&self, state: &AppState, conversation: &str) -> Option<Gate>;

    /// Les mêmes pour le script gardé d’un agent, lancé sans session.
    fn of_agent(&self, state: &AppState, agent: &str) -> AppResult<Gate>;
}

/// Ce que vaut la réponse choisie sur une carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allow {
    Once,
    Always,
    Deny,
}

/// Une réponse proposée sur une carte.
#[derive(Debug, Clone, Copy)]
pub struct Choice {
    pub id: &'static str,
    pub label: &'static str,
    pub allow: Allow,
}

/// L’agent qui mène une conversation : qui il est, son carnet de scripts, ses accords.
pub trait AgentDesk: Send + Sync {
    fn agent_of(&self, state: &AppState, conversation: &str) -> String;

    fn bind_delegate(&self, state: &AppState, conversation: &str, agent: &str) -> AppResult<()>;

    /// Fichier d’un script que l’agent de la conversation nomme ; l’erreur dit ce qui manque.
    fn script_file(&self, state: &AppState, space: &Space, conversation: &str, named: &str) -> AppResult<PathBuf>;

    /// « Accord à chaque action ».
    fn strict(&self, state: &AppState, conversation: &str) -> bool;

    /// Note pourquoi une action est passée.
    fn record(&self, state: &AppState, conversation: &str, subject: &str, reason: &str);

    /// Une carte dans le tour en cours : l’identifiant choisi, `None` sans réponse.
    fn ask<'a>(&'a self, state: &'a AppState, conversation: &'a str, title: &'a str, detail: &'a str, choices: &'a [Choice], wait: Duration) -> BoxFuture<'a, Option<String>>;
}

/// Une erreur de compilation.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Flaw {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}

/// La construction des modules : le droit de créer, la compilation et les tests.
pub trait Workshop: Send + Sync {
    /// Refuse si la personne n’a pas le droit de créer.
    fn require_creation<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, AppResult<()>>;

    /// TypeScript vers JavaScript, pour un fichier sans librairie à la racine d’un module.
    fn compile(&self, source: &str, file_name: &str) -> Result<String, Vec<Flaw>>;

    /// Lance un test sans accord ni cible.
    fn run_test<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str, test: &'a str) -> BoxFuture<'a, AppResult<Value>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    /// Ordre : la plus stricte d’abord (un paquet APM prend la plus stricte de ses skills).
    Blocked,
    Manual,
    Auto,
}

/// Ce qui peut se mettre à jour, et comment. `kind` : `modules` ou `skills`.
pub trait UpdatePolicies: Send + Sync {
    fn of_skill(&self, space: &Space, skill: &str, marketplace: Option<&str>) -> Policy;

    fn of_marketplace(&self, space: &Space, kind: &str, id: Option<&str>) -> Policy;

    /// Après un retour à la version d’avant : un élément en Automatique passe en Manuelle.
    fn hold_after_rollback(&self, space: &Space, kind: &str, id: &str, current: Policy) -> AppResult<()>;
}

// ---------------------------------------------------------------------------------------------------------------
// Code Mode et scripts gardés
// ---------------------------------------------------------------------------------------------------------------

/// Attente maximale d’une réponse à une carte d’accord.
pub const APPROVAL_WAIT: Duration = Duration::from_secs(90);

/// Début d’un appel d’une commande `alfred` parmi les appels d’une exécution.
pub const ALFRED_CALL: &str = "alfred:";

/// Réponses données à la place de l’utilisateur dans les tests, par conversation : identifiant d’option ; absente,
/// pas de réponse. Lues par `agents::session::ask_in_conversation`.
#[cfg(test)]
pub static TEST_ANSWERS: std::sync::Mutex<Vec<(&'static str, &'static str)>> = std::sync::Mutex::new(Vec::new());

/// Exécuter un script de Code Mode, et suivre son exécution.
pub trait CodeMode: Send + Sync {
    /// Pour la conversation : `{ result, logs, calls, ms }`, et les appels faits.
    fn execute<'a>(&'a self, state: &'a Arc<AppState>, conversation: &'a str, code: &'a str, input: Value, examples: bool) -> BoxFuture<'a, (AppResult<Value>, Vec<String>)>;

    /// Le script gardé d’un agent dans un passage d’automatisation : sa sortie, et les appels faits.
    fn execute_for_agent<'a>(&'a self, state: &'a Arc<AppState>, agent: &'a str, scope: AgentScope, thread: &'a str, code: &'a str, input: Value) -> BoxFuture<'a, (AppResult<Value>, Vec<String>)>;

    /// La règle d’accord d’une écriture lancée hors de Code Mode. `reference` : « module/fonction ».
    fn approve_write<'a>(&'a self, state: &'a AppState, conversation: &'a str, reference: &'a str, description: &'a str, input: &'a Value) -> BoxFuture<'a, AppResult<()>>;

    /// Repousse l’échéance du script en cours tant que la valeur rendue vit (attente d’une carte).
    fn pause(&self, wait: Duration) -> Box<dyn Any + Send>;

    /// Clé qui ouvre le code d’une exécution à son cadre.
    fn frame_key(&self, state: &AppState) -> String;

    /// Code transpilé d’une exécution en cours.
    fn script(&self, run: &str) -> Option<String>;

    /// Un script gardé ne tourne qu’accepté.
    fn ensure_runnable(&self, state: &AppState, reference: &str, caller: &str) -> AppResult<()>;
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes de skill
// ---------------------------------------------------------------------------------------------------------------

/// Ce qu’un agent lance sans demande, hors de son bac à sable.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Grants {
    /// Scripts (chemins absolus) des skills cochés, et de l’espace là où l’agent n’écrit pas.
    pub scripts: Vec<String>,
    /// Commandes propres aux skills cochés, par leur nom (`olk`).
    pub programs: Vec<String>,
    /// Dossiers de ces skills : `uv run --project <dossier> olk`.
    pub homes: Vec<String>,
}

/// Ce qu’il faut pour lancer la commande d’un script : les skills cochés, le dossier et le mode de permission.
pub struct Gate {
    pub granted: Grants,
    pub cwd: PathBuf,
    /// La ligne est lue par PowerShell, sinon par un shell POSIX.
    pub powershell: bool,
    /// Dossiers des skills cochés, relus à chaque appel.
    pub homes: Vec<PathBuf>,
    /// « Ne jamais demander » : le harnais n’a pas de bac à sable, le script lance ce qu’il veut.
    pub free: bool,
}

impl Gate {
    /// La garde d’une session. `homes` : les skills cochés ; vide, ceux que la session connaît.
    pub fn new(granted: Grants, cwd: PathBuf, powershell: bool, homes: Vec<PathBuf>, free: bool) -> Self {
        let homes = if homes.is_empty() { granted.homes.iter().map(PathBuf::from).collect() } else { homes };
        Self { granted, cwd, powershell, homes, free }
    }
}

/// Commande prête : le programme trouvé, ses arguments, son dossier de départ et la ligne que l’agent aurait écrite.
#[derive(Debug, Clone)]
pub struct Checked {
    pub program: String,
    pub path: PathBuf,
    /// Arguments du programme avant ceux de l’agent : le script d’un skill, et les options de son interpréteur.
    pub before: Vec<String>,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub line: String,
}

/// `~` et un chemin relatif au dossier de l’agent.
pub fn absolute(path: &str, dir: &Path) -> PathBuf {
    match path.strip_prefix('~').filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\'])).zip(crate::kernel::layout::home_dir()) {
        Some((rest, home)) => home.join(rest.trim_start_matches(['/', '\\'])),
        None => dir.join(path),
    }
}

/// Règles « commande » et « commande * » d’une liste de préfixes (outils en ligne de commande d’un module).
pub fn prefix_commands(prefixes: &[String]) -> Vec<String> {
    prefixes.iter().flat_map(|prefix| [format!("{prefix} *"), prefix.clone()]).collect()
}

/// Lancer la commande d’un skill, et dire aux harnais ce qui passe sans demande.
pub trait SkillCommands: Send + Sync {
    /// La commande telle que l’agent l’écrit dans son shell, prête à partir si les gardes la passent.
    fn check_run(&self, gate: &Gate, program: &str, args: &[String], cwd: Option<&str>) -> AppResult<Checked>;

    /// `{ code, stdout, stderr, json? }`, sans shell.
    fn execute<'a>(&'a self, checked: &'a Checked, stdin: Option<&'a str>, timeout: Duration) -> BoxFuture<'a, AppResult<Value>>;

    /// Commandes permises pour ces scripts.
    fn script_commands(&self, scripts: &[String], cwd: &Path) -> Vec<String>;

    /// Commandes permises pour les programmes des skills.
    fn program_commands(&self, programs: &[String], homes: &[String]) -> Vec<String>;

    /// La commande lance un script ou un programme accordé, sans rien d’autre.
    fn is_granted_command(&self, command: &str, granted: &Grants, cwd: &Path) -> bool;

    /// La commande est l’une de ces règles, sans rien d’autre.
    fn is_allowed_command(&self, command: &str, rules: &[String]) -> bool;
}

// ---------------------------------------------------------------------------------------------------------------
// Les skills
// ---------------------------------------------------------------------------------------------------------------

/// Dossier des skills de l’espace.
pub const SKILLS_DIR: &str = "skills";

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

/// Dossier où APM pose les skills de l’espace.
pub fn apm_skills_root(root: &Path) -> PathBuf {
    root.join(LOCAL_DIR).join("apm").join(".agents").join("skills")
}

/// Les skills connus, et ce qu’ils ouvrent à un agent.
pub trait SkillCatalog: Send + Sync {
    /// Ceux de ces noms : de l’espace d’abord, puis du poste.
    fn named(&self, space: &Space, home: &Option<PathBuf>, names: &[String]) -> Vec<Skill>;

    /// Les mêmes pour les montrer : un dossier illisible est une erreur.
    fn read_named(&self, space: &Space, home: &Option<PathBuf>, names: &[String]) -> AppResult<Vec<Skill>>;

    fn scripts_of(&self, dir: &Path) -> Vec<PathBuf>;

    /// Commandes propres d’un skill.
    fn programs_of(&self, name: &str, dir: &Path) -> Vec<String>;

    /// Ce qu’ouvrent les skills actifs sans module à une conversation sans fiche. `entrusted` : (skill, agent).
    fn classic_grants(&self, space_dir: &Path, entrusted: &[(String, String)]) -> Grants;

    /// La liste des skills actifs, pour les consignes d’un agent.
    fn instructions(&self, space_dir: &Path, entrusted: &[(String, String)], brief: bool) -> Option<String>;

    /// Scripts de l’espace, hors des dossiers `closed` que l’agent écrit.
    fn space_scripts(&self, space_dir: &Path, closed: &[PathBuf]) -> Vec<String>;

    /// Après un changement de politique : réécrit la plage suivie par chaque paquet APM.
    fn retarget(&self, state: &AppState, space: &Space) -> AppResult<()>;
}

// ---------------------------------------------------------------------------------------------------------------
// Les skills d’un module
// ---------------------------------------------------------------------------------------------------------------

/// Fichier facultatif d’un skill qui décrit ce qu’il expose à un module.
pub const SKILL_MANIFEST: &str = "alfred.skill.json";

/// Ancien dossier, dans un module publié, d’une copie de son skill : `.skill/`. Il n’est plus jamais écrit.
pub const BUNDLE_DIR: &str = ".skill";

pub use crate::space::api::SkillLink;

/// Skill d’un module pour sa fiche. `skill` et `link` : ceux de son manifeste.
pub fn overview(skill: Option<&str>, link: Option<&SkillLink>) -> Value {
    let Some(name) = skill else { return Value::Null };
    let problems = link.map(|link| link.problems.clone()).unwrap_or_default();
    let functions = link.map(SkillLink::functions).unwrap_or_default();
    // Le skill a-t-il un `alfred.skill.json` lisible ? Sans lui, ses scripts ne deviennent pas des fonctions.
    let described = link.is_some_and(|link| link.described);
    serde_json::json!({ "name": name, "problems": problems, "functions": functions, "described": described })
}

/// Ce que les skills apportent aux modules et à leurs pages.
pub trait ModuleSkills: Send + Sync {
    /// Consignes d’une conversation de page ; `None` sans skill présent.
    fn page_guide(&self, space: &Space, module: &str, functions: &[String]) -> Option<String>;

    /// Les skills présents du module : nom et dossier.
    fn of_module(&self, space: &Space, module: &str) -> Vec<(String, PathBuf)>;

    /// Scripts de ces skills que l’agent d’une page lance sans demande.
    fn page_scripts(&self, space: &Space, module: &str) -> Vec<String>;

    /// Ceux de ces noms (`skill`, `skills`) qui manquent dans l’espace.
    fn missing(&self, root: &Path, skill: Option<&str>, skills: &[String]) -> Vec<String>;

    /// Champ `skill` d’un `module.json`, lu seul.
    fn module_skill(&self, space: &Space, module: &str) -> Option<String>;

    /// Ajoute au manifeste, en mémoire, ce que son skill apporte.
    fn merge(&self, root: &Path, manifest: &mut ModuleManifest);
}

// ---------------------------------------------------------------------------------------------------------------
// Clés des skills
// ---------------------------------------------------------------------------------------------------------------

/// Propriétaire d’une clé. `dir`, `born` et `package` sont l’identité du skill : son nom ne suffit pas, un autre skill du
/// même nom n’hérite pas de la clé.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Owner {
    pub kind: String,
    /// Nom montré à l’utilisateur.
    pub name: String,
    /// Dossier réel du skill, liens résolus.
    pub dir: PathBuf,
    /// Naissance de ce dossier (ms) : supprimé puis recréé au même endroit, ce n’est plus le même skill. `None` : le
    /// système ne la donne pas.
    pub born: Option<i64>,
    /// Paquet APM qui l’a posé : une mise à jour remplace le dossier sans changer de skill.
    pub package: Option<String>,
}

/// Un changement de propriétaire demandé avec une clé (`owner` de `vault.save`).
pub enum Change {
    /// Rien n’est dit du propriétaire : il reste.
    Keep,
    /// La clé redevient libre.
    Free,
    Give { owner: Owner, take: bool },
}

/// `secrets` d’un appel : variable → clé (`telegram`, ou `compte.username`). Vide : aucun.
pub type Wanted = BTreeMap<String, String>;

/// Valeurs d’un lancement. Pas de `Debug` : elles sont secrètes.
#[derive(Default)]
pub struct Keys {
    pub(crate) env: Vec<(String, String)>,
    /// Écritures à masquer, les plus longues d’abord.
    pub(crate) forms: Vec<String>,
}

/// Les clés du coffre reliées à un skill.
pub trait SkillKeys: Send + Sync {
    /// `secrets` d’un appel, vérifié.
    fn wanted(&self, value: Option<&Value>) -> AppResult<Wanted>;

    /// Dossier du skill à qui appartiennent toutes ces clés.
    fn home_of(&self, state: &AppState, wanted: &Wanted, homes: &[PathBuf], free: bool, command: &str) -> AppResult<PathBuf>;

    /// Lit les valeurs au coffre, après `home_of`.
    fn open<'a>(&'a self, state: &'a Arc<AppState>, wanted: &'a Wanted) -> BoxFuture<'a, AppResult<Keys>>;

    fn owner(&self, state: &AppState, secret: &str) -> AppResult<Option<Owner>>;

    fn forget(&self, state: &AppState, secret: &str) -> AppResult<()>;

    /// Refus d’un compte qui nomme la clé d’un skill.
    fn refuse_account(&self, state: &AppState, secret: &str) -> AppResult<()>;

    /// Parmi `skills`, ceux à qui des clés sont reliées.
    fn with_keys(&self, state: &AppState, skills: &[String]) -> AppResult<Vec<String>>;

    /// Le changement de propriétaire demandé avec une clé.
    fn read_change(&self, state: &AppState, args: &Value) -> AppResult<Change>;

    /// Avant toute écriture : la clé peut-elle changer de main ?
    fn check_change(&self, state: &AppState, change: &Change, id: &str, kind: &str) -> AppResult<()>;

    fn apply_change(&self, state: &Arc<AppState>, change: Change, id: &str) -> AppResult<()>;
}
