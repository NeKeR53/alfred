//! Ce qui appelle les domaines : fenêtre, serveur local, outils et ligne de commande des agents, démarrage, assemblage.
//!
//! Le contrat du domaine : ce que seule l’application sait faire, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn entry::api::…>()` (`docs/domaines.md`). Un Alfred sans
//! fenêtre tient `MainWindow` et `TrayMenu` sans rien faire.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Méthode du pont du SDK qui reçoit les commandes de la CLI.
pub const BRIDGE_METHOD: &str = "agent.cli";

/// La seule icône d’Alfred près de l’heure.
pub const TRAY_ID: &str = "alfred";
/// Pourquoi la grande fenêtre vient devant : un geste, jamais de soi-même (AP-149). Écrit au journal, sans donnée privée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// L’icône du Dock, ou `open`.
    #[cfg(target_os = "macos")]
    Dock,
    /// « Ouvrir Alfred », au menu de l’icône.
    Menu,
    SecondLaunch,
    /// Double clic sur Alfred.
    DoubleClick,
    /// « Ouvrir la conversation », ou la page d’une carte.
    Conversation,
    /// « Ouvre Alfred », dit ou écrit.
    Voice,
    /// Une activité, au menu de l’icône ou sur sa carte.
    Activity,
    /// Une conversation choisie dans la fenêtre Agent détachée.
    DetachedWindow,
}

/// Exécuter une commande du cœur ou un outil par son nom.
pub trait Commands: Send + Sync {
    /// Une commande du cœur, comme la fenêtre la lance.
    fn command<'a>(&self, state: &'a Arc<AppState>, name: &'a str, args: Value) -> BoxFuture<'a, AppResult<Value>>;
    /// Un outil d’agent, pour cette conversation.
    fn tool<'a>(&self, state: &'a Arc<AppState>, conversation: &'a str, name: &'a str, args: &'a Value) -> BoxFuture<'a, AppResult<Value>>;
}

/// La CLI `alfred` : ses commandes, la lecture de leurs arguments et sa pose chez un harnais.
pub trait AlfredCli: Send + Sync {
    /// Commande reçue par le pont : `{ argv, stdin, cwd }`.
    fn receive<'a>(&self, state: &'a Arc<AppState>, conversation: &'a str, body: &'a Value) -> BoxFuture<'a, AppResult<Value>>;
    /// Commande écrite dans un script.
    fn from_script<'a>(&self, state: &'a Arc<AppState>, conversation: &'a str, argv: Vec<String>, stdin: Option<String>, cwd: PathBuf) -> BoxFuture<'a, AppResult<Value>>;
    /// Le résultat d’une commande sous la forme d’un processus : `{ code, stdout, stderr, json? }`.
    fn as_process(&self, outcome: AppResult<Value>) -> Value;
    /// Arguments d’après le schéma d’un outil.
    fn parse_args(&self, tool: &Value, argv: &[String], stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value>;
    /// Une entrée donnée en JSON : texte, `-` ou `@fichier`.
    fn json_input(&self, raw: &str, stdin: Option<&str>, cwd: Option<&Path>) -> AppResult<Value>;
    /// Pose le script `alfred` et rend son dossier : le bac à sable de Windows doit le connaître.
    #[cfg(windows)]
    fn install(&self, state: &AppState) -> AppResult<PathBuf>;
    /// Environnement d’un harnais : la CLI dans le PATH, l’adresse du pont et le jeton.
    fn harness_env(&self, state: &AppState, port: u16, token: &str) -> Vec<(&'static str, String)>;
}

/// La grande fenêtre.
pub trait MainWindow: Send + Sync {
    fn open(&self, reason: Reason);
}

/// L’icône d’Alfred près de l’heure et son menu.
pub trait TrayMenu: Send + Sync {
    fn show_icon(&self, shown: bool);
    fn show_tooltip(&self, shown: bool);
    /// Le menu au pointeur, depuis la fenêtre `window`.
    fn show_menu(&self, window: &'static str);
    /// La langue ou les activités en cours ont changé. N’attend pas.
    fn refresh_menu(&self);
    /// Centre de l’icône dans la barre des tâches, en pixels (Windows).
    #[cfg(windows)]
    fn icon_center(&self) -> Option<f64>;
}
