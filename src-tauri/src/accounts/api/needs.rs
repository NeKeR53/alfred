//! Ce que ce domaine attend des domaines au-dessus de lui : il le dit avec ses mots, ils le tiennent dans leur
//! `provide.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::space::api::ModuleManifest;

/// Ce qui suit l’écriture d’une entrée du coffre : la remettre au propriétaire demandé avec elle.
pub type KeyChange = Box<dyn FnOnce(&Arc<AppState>, &str) -> AppResult<()>>;

/// Les clés du coffre réservées à quelqu’un d’autre qu’un compte.
pub trait ReservedKeys: Send + Sync {
    /// Refus d’un compte qui nomme une clé réservée.
    fn refuse_account(&self, state: &AppState, secret: &str) -> AppResult<()>;
    /// Le propriétaire de la clé, tel que l’interface le montre ; `None` : personne.
    fn shown_owner(&self, state: &AppState, secret: &str) -> AppResult<Option<Value>>;
    /// Avant toute écriture : l’entrée `id` peut-elle prendre le propriétaire que demandent ces arguments ?
    fn check_change(&self, state: &AppState, args: &Value, id: &str, kind: &str) -> AppResult<KeyChange>;
    fn forget(&self, state: &AppState, secret: &str) -> AppResult<()>;
}

/// Ce qu’un module attend de l’IA, pour son parcours de mise en route.
pub trait ModuleEngines: Send + Sync {
    /// Les étapes « IA » de sa configuration.
    fn setup_steps(&self, state: &AppState, manifest: &ModuleManifest) -> Vec<Value>;
    /// Ce qu’il faut dire à l’utilisateur avant de l’installer.
    fn setup_warnings(&self, manifest: &ModuleManifest) -> Vec<String>;
}

/// Les skills qu’un module demande.
pub trait RequiredSkills: Send + Sync {
    /// Ceux de ces noms (`skill`, `skills`) qui manquent dans l’espace.
    fn missing(&self, root: &Path, skill: Option<&str>, skills: &[String]) -> Vec<String>;
}

/// Le mode « données d’exemple » : aucune requête ne part alors vers un service.
pub trait ExampleData: Send + Sync {
    fn on(&self, state: &AppState, module: &str) -> bool;
    /// L’erreur rendue à qui tente de joindre le service `client`.
    fn refusal(&self, client: &str) -> AppError;
}

/// Le journal d’exécution de l’espace, pour une opération Git d’un dossier.
pub trait GitJournal: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn record(&self, state: &AppState, reference: &str, ok: bool, duration_ms: Option<u64>, summary: &str, detail: Option<&Value>);
}

/// Ce que la page envoie par un WebSocket.
#[derive(Debug)]
pub enum Outgoing {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

/// Ce que les pages lisent : leurs états, à relire quand un compte sert ou disparaît, et leurs canaux en continu.
pub trait PageFeeds: Send + Sync {
    /// Une écriture est partie chez un service par `reference` (`module/fonction`).
    fn client_changed(&self, state: &AppState, space: &Space, module: &str, reference: &str, client: &str, instance: &str);
    fn forget_client(&self, state: &AppState, space: &Space, client: &str, instance: Option<&str>);
    /// Les commandes `frame.channels.*`.
    fn channel_command<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>>;
    /// `outgoing` : les écritures de la page (WebSocket).
    fn open_channel(&self, space: &str, module: &str, client: &str, kind: &'static str, outgoing: Option<mpsc::Sender<Outgoing>>) -> AppResult<String>;
    /// La tâche qui alimente le canal, arrêtée à sa fermeture.
    fn attach_channel(&self, id: &str, task: tokio::task::AbortHandle);
    /// `false` : le canal est fermé.
    fn push(&self, id: &str, event: Value) -> bool;
    fn finish(&self, id: &str, reason: &str, error: bool);
}

/// Un fichier d’un module.
pub struct ModuleFile {
    pub name: String,
    pub mime: String,
    pub size: u64,
}

/// Fichier en cours d’écriture dans ceux d’un module : invisible avant `finish`, supprimé s’il est abandonné.
pub struct Landing {
    /// Où écrire le contenu.
    pub path: PathBuf,
    /// Rend le fichier visible, avec la taille et l’empreinte calculées ; rend sa fiche.
    pub finish: Box<dyn FnOnce(u64, String) -> AppResult<Value> + Send>,
}

/// Les fichiers d’un module, qu’une requête envoie ou qu’un téléchargement remplit.
pub trait ModuleFiles: Send + Sync {
    fn file(&self, space: &Space, module: &str, id: &str) -> AppResult<ModuleFile>;
    fn file_path(&self, space: &Space, module: &str, id: &str) -> AppResult<PathBuf>;
    fn receive(&self, space: &Space, module: &str, name: &str, mime: Option<&str>) -> AppResult<Landing>;
}
