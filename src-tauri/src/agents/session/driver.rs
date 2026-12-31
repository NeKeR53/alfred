//! Ce qu’une session demande à son harnais, quel qu’il soit : envoyer un tour, répondre à un accord, arrêter. Claude
//! Code, Codex et OpenCode le tiennent chacun avec leur protocole ; leur démarrage et leurs catalogues restent à part
//! (`start`, `models`, `servers`).

use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use tokio::task::JoinError;

use super::InputFile;
use crate::kernel::error::AppResult;

pub(in crate::agents) trait Driver: Send + Sync + 'static {
    /// Identifiant de la session chez le harnais, à garder pour la reprendre ; `None` s’il n’est pas encore connu.
    fn session_id(&self) -> Option<String> {
        None
    }

    fn send<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> BoxFuture<'a, AppResult<()>>;

    /// Glisse un message dans la réponse en cours.
    fn steer<'a>(self: Arc<Self>, text: &'a str, files: &'a [InputFile], client_id: Option<&'a str>) -> BoxFuture<'a, AppResult<()>>;

    fn answer<'a>(self: Arc<Self>, approval: &'a str, option: &'a str) -> BoxFuture<'a, AppResult<()>>;

    /// Interrompt la réponse en cours ; `false` : rien ne tournait.
    fn cancel(self: Arc<Self>) -> BoxFuture<'static, AppResult<bool>>;

    /// L’arrêt n’est pas confirmé : le serveur commun aux conversations ne sert plus à la suivante.
    fn set_aside(&self) {}

    fn stop_task<'a>(self: Arc<Self>, task: &'a str) -> BoxFuture<'a, AppResult<()>>;

    /// Fichier où le harnais écrit la sortie d’une commande de fond ; `None` s’il n’en annonce pas.
    fn task_output(&self, _task: &str) -> Option<PathBuf> {
        None
    }

    /// Ferme la session.
    fn close(self: Arc<Self>) -> BoxFuture<'static, Result<(), JoinError>>;

    /// Ferme la session à la fermeture d’Alfred, sur le fil appelant.
    fn stop_now(&self);
}
