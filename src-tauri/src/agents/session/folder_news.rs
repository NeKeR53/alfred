//! Les dossiers de la fiche à dire à une session reprise.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::StartOptions;

/// Dossiers d’une fiche à dire à une session reprise : ses consignes, données à sa création, citent les anciens.
pub(super) struct FolderNews {
    conversation: String,
    pub(super) line: String,
}

/// Ce que chaque conversation sait de ses dossiers.
pub(super) fn told_folders() -> &'static Mutex<HashMap<String, String>> {
    static TOLD: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    TOLD.get_or_init(Default::default)
}

impl FolderNews {
    /// Une session neuve a la liste dans ses consignes ; une session reprise l’apprend si elle a changé.
    pub(super) fn of(options: &StartOptions) -> Option<Self> {
        let conversation = options.conversation.clone().filter(|_| options.fenced_agent.is_some())?;
        let line = crate::agents::agent_folders::granted_line(&options.agent_folders)
            .unwrap_or_else(|| "Aucun dossier de l’ordinateur n’est accordé sur ta fiche.".to_string());
        let mut told = told_folders().lock().ok()?;
        if options.resume_session_id.is_none() {
            told.insert(conversation, line);
            return None;
        }
        let news = match told.get(&conversation) {
            Some(known) => *known != line,
            None => !options.agent_folders.is_empty(),
        };
        news.then_some(Self { conversation, line })
    }

    /// Le texte du message, avec la liste ; une commande du harnais (`/compact`) reste seule.
    pub(super) fn with(pending: &Mutex<Option<Self>>, text: String) -> String {
        if text.is_empty() || text.starts_with('/') {
            return text;
        }
        let Some(news) = pending.lock().ok().and_then(|mut pending| pending.take()) else { return text };
        let context = format!("{text}\n\n<contexte titre=\"Tes dossiers ; cette liste remplace la précédente\">\n{}\n</contexte>", news.line);
        if let Ok(mut told) = told_folders().lock() {
            told.insert(news.conversation, news.line);
        }
        context
    }
}
