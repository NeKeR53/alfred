//! Un service à appeler : son adresse telle qu’elle se lit, son hôte et son identifiant. Jamais sa clé dans un texte.

use crate::ai::api::{Provider, RemoteProvider};

impl Provider {
    /// Le service à appeler, en distant ou fourni ; `None` en local.
    pub fn remote(&self) -> Option<&RemoteProvider> {
        match self {
            Provider::Local => None,
            Provider::Remote(remote) | Provider::Managed(remote) => Some(remote),
        }
    }

    pub(super) fn kind(&self) -> &'static str {
        match self {
            Provider::Local => "local",
            Provider::Remote(_) => "remote",
            Provider::Managed(_) => "managed",
        }
    }
}

impl std::fmt::Debug for RemoteProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RemoteProvider")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "•••"))
            .field("voice", &self.voice)
            .finish()
    }
}

impl RemoteProvider {
    /// Hôte (et port) de l’adresse, pour les messages.
    pub fn host(&self) -> String {
        crate::ai::model_files::host(&self.base_url)
    }

    /// Identifiant stable du modèle distant : `remote:<hôte>/<modèle>`. La recherche par le sens le note avec son
    /// index ; un autre service ou un autre modèle fait recalculer l’index.
    pub fn id(&self) -> String {
        format!("remote:{}/{}", self.host(), self.model)
    }

    pub(super) fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base_url, path.trim_start_matches('/'))
    }
}

/// Chemins qu’un utilisateur colle souvent avec l’adresse : retirés, l’adresse de base suffit.
const PASTED_PATHS: [&str; 6] =
    ["/chat/completions", "/embeddings", "/audio/transcriptions", "/audio/speech", "/models", "/completions"];

/// Adresse d’un service : http ou https, sans identifiant ni `?`. Avec ou sans `/v1` : une adresse sans chemin
/// reçoit `/v1` (`https://api.openai.com` → `https://api.openai.com/v1`) ; un chemin donné est gardé tel quel
/// (`https://openrouter.ai/api/v1`, un proxy d’entreprise), moins un point d’appel collé par erreur.
pub fn normalize_base_url(text: &str) -> Result<String, String> {
    let mut base = crate::ai::model_files::normalize_endpoint(text)
        .map_err(|message| {
            if message.ends_with("mettez le jeton dans son champ.") {
                crate::kernel::i18n::fr("L’adresse ne doit pas contenir d’identifiant ni de mot de passe : mettez la clé dans son champ.").to_string()
            } else {
                message
            }
        })?;
    for suffix in PASTED_PATHS {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.trim_end_matches('/').to_string();
        }
    }
    let parsed = url::Url::parse(&base).map_err(|_| format!("« {text} » n’est pas une adresse web (https://…)."))?;
    if parsed.path().trim_matches('/').is_empty() {
        base = format!("{}/v1", base.trim_end_matches('/'));
    }
    Ok(base)
}
