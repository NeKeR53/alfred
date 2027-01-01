//! Les noms que la pastille partage avec les fenêtres, la coquille et la base : événements et réglages.

use super::request::NOT_HIS;

/// Ce que les fenêtres écoutent.
pub const STATE_EVENT: &str = "pill:state";
/// Demande à la coquille : faire dire un texte à un agent, dans sa conversation, et rendre sa réponse.
pub const AGENT_REQUEST: &str = "pill:agent";
/// Demande à la coquille : ouvrir une conversation dans la page Agent.
pub const OPEN_EVENT: &str = "pill:open";

pub(super) const CONVERSATION_SETTING: &str = "pill.conversation";
pub(super) const QUESTIONS_SETTING: &str = "pill.questions";
/// Les tours que l’utilisateur n’a pas écrits (`model.ts`).
pub(super) const NOT_ASKED: &[&str] = NOT_HIS;
/// Windows a déjà reçu la demande de montrer l’icône près de l’heure : une seule fois, son choix compte ensuite.
#[cfg(windows)]
pub(super) const PROMOTED_SETTING: &str = "pill.trayPromoted";
/// Raccourcis de la fenêtre d’Alfred que l’utilisateur a changés (`src/shell/shortcuts.ts`).
pub(super) const WINDOW_SHORTCUTS: &str = "shell.shortcuts";
