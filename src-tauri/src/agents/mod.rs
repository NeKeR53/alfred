//! Agents pilotés depuis Rust : Claude Code (`claude -p` en `stream-json`), Codex (`codex app-server`, types générés
//! depuis son JSON Schema) et OpenCode (`opencode serve` privé, client généré depuis son OpenAPI). L’interface n’a que
//! des commandes fermées (`session.rs`) et reçoit des événements normalisés (`event.rs`) ; elle ne choisit jamais le
//! programme, ses arguments ni son environnement, et ne parle aucun protocole.

pub mod api;
pub mod provide;

mod claude;
mod codex;
mod content;
pub mod delegation;
pub mod event;
mod opencode;
mod own_folders;
mod pool;
mod process;
pub mod session;
pub(crate) mod task_course;
mod task_output;
pub mod unattended;
pub mod watches;
pub mod window;
#[cfg(test)]
mod tests_banc_construction;
#[cfg(test)]
mod tests_cles_reelles;
#[cfg(test)]
mod tests_codex;
#[cfg(test)]
mod tests_codex_droits;
#[cfg(test)]
mod tests_delegues;
#[cfg(test)]
mod tests_dossiers;
#[cfg(test)]
mod tests_dossiers_reels;
#[cfg(test)]
mod tests_politique;
#[cfg(test)]
mod tests_regles;
#[cfg(test)]
mod tests_sans_garde_fou;
#[cfg(test)]
mod tests_scripts_gardes;
#[cfg(test)]
mod tests_script_montre;
#[cfg(all(test, unix))]
mod tests_page_skill;
#[cfg(test)]
mod tests_mesure;
#[cfg(test)]
mod tests_outils;
#[cfg(test)]
mod tests_souvenirs;
#[cfg(test)]
mod tests_opencode;
#[cfg(test)]
mod tests_reel;

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::{arg, AppError, AppResult};
use crate::state::AppState;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Claude,
    Codex,
    Opencode,
}

/// Les identifiants des harnais ([`Provider::id`]).
pub(crate) const PROVIDERS: [&str; 3] = ["claude", "codex", "opencode"];

impl Provider {
    /// Identifiant du harnais, celui que gardent les conversations et les tâches déléguées.
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }

    /// Nom affiché du harnais.
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Opencode => "OpenCode",
        }
    }

    /// Nom affiché d’un identifiant de harnais ; inconnu, il se dit tel quel.
    pub fn label_of(id: &str) -> &str {
        [Self::Claude, Self::Codex, Self::Opencode].into_iter().find(|provider| provider.id() == id).map_or(id, |provider| provider.label())
    }

    /// Programme du CLI : il porte le nom du harnais.
    fn program(self) -> &'static str {
        self.id()
    }
}

pub(crate) use crate::programs::{real, resolve_program, search_path};

pub(crate) fn command(program: &Path, cwd: Option<&str>) -> Command {
    let mut command = Command::new(program);
    command.env("PATH", search_path());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

pub(crate) fn missing(provider: Provider) -> AppError {
    AppError::new(format!(
        "{} n’est pas installé sur ce poste, ou introuvable dans le PATH.",
        provider.label()
    ))
}

pub(crate) fn checked_dir(path: &str) -> AppResult<&str> {
    if Path::new(path).is_dir() {
        Ok(path)
    } else {
        Err(AppError::new(format!("Le dossier de travail de l’agent est introuvable : {path}")))
    }
}

pub(crate) fn simple_value(name: &str, value: &str) -> AppResult<()> {
    let valid = !value.is_empty()
        && value.len() <= 200
        && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/' | '[' | ']'));
    if valid {
        Ok(())
    } else {
        Err(AppError::new(format!("Option d’agent invalide : {name}.")))
    }
}

/// Destination des sorties d’un agent. Dans la fenêtre, comme dans OneApp, un `Channel` Tauri propre à la session :
/// rapide et sans perte. Le bus d’événements commun, borné, jette les messages quand la fenêtre prend du retard,
/// ce qui arrive sous Windows avec un CLI bavard comme Codex ; il ne sert plus qu’au pont de développement.
#[derive(Clone)]
pub enum Output {
    Events,
    Channel(Arc<dyn Fn(Value) + Send + Sync>),
}

/// Ouvre une session dont les événements arrivent par `output` (voir `session::start`).
pub async fn spawn(state: &Arc<AppState>, args: &Value, output: Output) -> AppResult<Value> {
    session::start(state, args, output).await
}

/// Arrête tous les agents à la fermeture d’Alfred : aucun processus ne doit lui survivre.
pub fn shutdown() {
    session::shutdown();
}

/// Lit `loggedIn` dans la sortie JSON de `claude auth status` ; une sortie illisible laisse l’état inconnu.
fn claude_logged_in(stdout: &[u8]) -> Option<bool> {
    serde_json::from_slice::<Value>(stdout).ok()?.get("loggedIn")?.as_bool()
}

/// Lit la réponse de `codex login status` (écrite sur la sortie d’erreur). Seul « Not logged in » dit qu’aucun
/// compte n’est connecté ; un autre échec (configuration illisible, plantage) laisse l’état inconnu.
fn codex_login_status(success: bool, stdout: &[u8], stderr: &[u8]) -> Option<bool> {
    if success {
        return Some(true);
    }
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).to_ascii_lowercase().contains("not logged in");
    (said(stdout) || said(stderr)).then_some(false)
}

/// Vérifie l’installation d’un harnais : version et, quand le CLI sait le dire, état de la connexion.
async fn probe(args: &Value) -> AppResult<Value> {
    let provider: Provider = arg(args, "provider")?;
    let Some(program) = resolve_program(provider.program()) else {
        return Ok(json!({ "installed": false }));
    };
    let codex_program = program.clone();
    let run = move |arguments: &'static [&'static str]| {
        let program = program.clone();
        tokio::task::spawn_blocking(move || command(&program, None).args(arguments).stdin(Stdio::null()).output())
    };
    let version = run(&["--version"]).await.map_err(|_| process::unavailable())?;
    let version = version
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).lines().next().unwrap_or_default().trim().to_string());
    let logged_in = match provider {
        // `account/read` d’abord ; si le serveur ne répond pas, `codex login status`, dont seul « Not logged in »
        // vaut absence de connexion : un échec d’une autre nature laisse l’état inconnu.
        Provider::Codex => match codex::logged_in(&codex_program).await {
            Ok(state) => state,
            Err(_) => run(&["login", "status"])
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|output| codex_login_status(output.status.success(), &output.stdout, &output.stderr)),
        },
        // `claude auth status` répond en JSON, avec un code de sortie non nul quand personne n’est connecté.
        Provider::Claude => run(&["auth", "status"]).await.ok().and_then(Result::ok).and_then(|output| claude_logged_in(&output.stdout)),
        // OpenCode n’a pas d’état de connexion unique : ses modèles gratuits répondent sans compte.
        Provider::Opencode => None,
    };
    Ok(json!({ "installed": version.is_some(), "version": version, "loggedIn": logged_in }))
}


pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if command == "agents.probe" {
        return Some(probe(args).await);
    }
    if command == "agents.skills" {
        return Some(codex::skills_command(args).await);
    }
    if command.starts_with("agents.tasks.") || command == "agents.coordinator.set" {
        return delegation::handle(state, command, args).await;
    }
    if command.starts_with("agents.watches.")
        || matches!(command, "frame.agents.watch" | "frame.agents.cancelWatch" | "frame.agents.owns")
    {
        return watches::handle(state, command, args).await;
    }
    session::handle(state, command, args).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn claude_auth_status_gives_login_state() {
        assert_eq!(claude_logged_in(br#"{"loggedIn": false, "authMethod": "none"}"#), Some(false));
        assert_eq!(claude_logged_in(br#"{"loggedIn": true, "authMethod": "claude.ai"}"#), Some(true));
        assert_eq!(claude_logged_in(b"Not logged in"), None);
    }

    /// Codex connecté par un autre moyen que le fichier d’identifiants : `login status` échoue sans dire
    /// « Not logged in », et l’état reste inconnu au lieu de « non connecté ».
    #[test]
    fn codex_login_status_is_not_logged_out_on_another_failure() {
        assert_eq!(codex_login_status(true, b"", b"Logged in using ChatGPT\n"), Some(true));
        assert_eq!(codex_login_status(false, b"", b"Not logged in\n"), Some(false));
        assert_eq!(codex_login_status(false, b"", b"Error checking login status: keyring unavailable\n"), None);
        assert_eq!(codex_login_status(false, b"", b""), None);
    }

    #[test]
    fn codex_account_gives_login_state() {
        use super::codex::account_logged_in;
        let chatgpt = json!({ "account": { "type": "chatgpt", "email": null, "planType": "plus" }, "requiresOpenaiAuth": true });
        assert_eq!(account_logged_in(&chatgpt), Some(true));
        let api_key = json!({ "account": { "type": "apiKey" }, "requiresOpenaiAuth": true });
        assert_eq!(account_logged_in(&api_key), Some(true));
        let bedrock = json!({ "account": { "type": "amazonBedrock" }, "requiresOpenaiAuth": false });
        assert_eq!(account_logged_in(&bedrock), Some(true));
        assert_eq!(account_logged_in(&json!({ "account": null, "requiresOpenaiAuth": true })), Some(false));
        assert_eq!(account_logged_in(&json!({ "account": null, "requiresOpenaiAuth": false })), None);
        assert_eq!(account_logged_in(&json!({})), None);
    }
}
