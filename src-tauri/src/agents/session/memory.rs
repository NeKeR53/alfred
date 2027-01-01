//! Les souvenirs donnés à une session.

use std::sync::Mutex;

use crate::kernel::error::AppResult;

/// Les souvenirs donnés à une session : ils partent avec un message, une fois, puis seulement quand ils changent.
pub(super) struct Memory {
    pub(super) conversation: String,
    /// Source réglable de l’agent (`agent`, `agent:<id>`).
    pub(super) source: String,
    pub(super) given: Mutex<Option<String>>,
}

/// Temps laissé à la lecture des souvenirs : au-delà (dossier sur un partage), le message part sans eux et le suivant
/// réessaie.
pub(super) const MEMORY_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

impl Memory {
    /// Le texte du message, avec les souvenirs s’ils ont changé depuis le dernier envoi. Une commande du harnais
    /// (`/compact`) reste seule.
    pub(super) async fn with<F>(&self, text: String, read: F) -> String
    where
        F: FnOnce(&str) -> AppResult<String> + Send + 'static,
    {
        if text.starts_with('/') {
            return text;
        }
        let source = self.source.clone();
        let news = match tokio::time::timeout(MEMORY_WAIT, tokio::task::spawn_blocking(move || read(&source))).await {
            Ok(Ok(Ok(news))) => news,
            Ok(Ok(Err(error))) => {
                log::warn!("souvenirs non donnés à l’agent : {}", error.message);
                return text;
            }
            Ok(Err(_)) | Err(_) => {
                log::warn!("souvenirs non donnés à l’agent : lecture trop longue ou arrêtée");
                return text;
            }
        };
        let Ok(mut given) = self.given.lock() else { return text };
        if given.as_ref() == Some(&news) {
            return text;
        }
        let context = format!("{text}\n\n<contexte titre=\"Ta mémoire de l’utilisateur ; elle remplace la précédente\">\n{news}\n</contexte>");
        *given = Some(news);
        context
    }
}
