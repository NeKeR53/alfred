//! Capacités d’IA : chacune tourne sur le service IA fourni avec Alfred, sur cet ordinateur (un modèle téléchargé
//! par la source des modèles, `model_files.rs`) ou sur un service compatible OpenAI choisi par l’utilisateur
//! (adresse, modèle, clé API), fonctionnalité par fonctionnalité, dans Réglages › Modèles.
//!
//! **Contrat** (voir `docs/capacites-ia.md`) : un point d’appel lit [`resolve`] (ou [`resolve_blocking`] dans un fil
//! bloquant) ; pour un module, [`resolve_for_module`]. `Provider::Local` : il garde son code local.
//! `Provider::Remote` / `Provider::Managed` : il appelle le client de ce module ([`embed`], [`transcribe`],
//! [`diarize`], [`speak`], [`chat`]) avec [`Provider::remote`], et ne demande aucun téléchargement.
//!
//! **Réglage de l’utilisateur** : `ai.provider.<capacité>` dans la base d’Alfred, `{ mode: "auto" | "local" |
//! "remote", remote: { baseUrl, model, format: "openai", voice } }`. Absent : `auto`, c’est-à-dire le service IA
//! d’Alfred s’il propose la capacité, sinon le modèle local, comme avant. Au premier démarrage, la reprise
//! (`upgrade`) écrit la place réelle de chaque capacité ; ensuite, rien ne passe en ligne sans un choix de l’utilisateur.
//!
//! **Service IA d’Alfred** (`service`) : fourni au déploiement, jamais dans le dépôt (voir [`ServiceConfig`]).
//!
//! **Clés API** : dans le trousseau (`ai-provider-<capacité>`, `ai-module-<module>-<capacité>`, `ai-service-key`).
//! Elles ne partent jamais vers l’interface (seulement `hasKey`), ni dans un journal, ni dans un message d’erreur
//! (même un message renvoyé par le service en est nettoyé). Elles ne partent qu’à l’hôte de l’adresse : les
//! redirections ne sont pas suivies.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::kernel::blocking::blocking;
use crate::accounts::api::{field, Secrets};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

pub use crate::ai::api::{LocalEngine, MemoryConsent, json_in, setup_needed, wav_bytes, Audio, Capability, ChatMessage, ChatOptions, Part, Provider, RemoteProvider, Segment, Transcript};

mod calls;
mod choices;
mod modules;
mod screen;
mod service;
mod upgrade;

pub use calls::*;
pub use choices::{resolve, resolve_blocking, uses_service};
use choices::*;
pub use modules::*;
pub use screen::{handle, local_model_label};
use screen::*;
pub use service::*;
pub use upgrade::adopt_space;

// ---------------------------------------------------------------------------------------------------------------
// Capacités
// ---------------------------------------------------------------------------------------------------------------

impl Capability {
    pub const ALL: [Capability; 8] = [
        Capability::Embeddings,
        Capability::Transcription,
        Capability::Speech,
        Capability::Diarization,
        Capability::Ocr,
        Capability::Vision,
        Capability::Llm,
        Capability::Decisions,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Capability::Embeddings => "embeddings",
            Capability::Transcription => "transcription",
            Capability::Speech => "speech",
            Capability::Diarization => "diarization",
            Capability::Ocr => "ocr",
            Capability::Vision => "vision",
            Capability::Llm => "llm",
            Capability::Decisions => "decisions",
        }
    }

    pub fn parse(id: &str) -> AppResult<Self> {
        Self::ALL.into_iter().find(|capability| capability.id() == id).ok_or_else(|| {
            let known = Self::ALL.map(Capability::id).join(", ");
            AppError::new(format!("Capacité « {id} » inconnue ({known})."))
        })
    }

    /// Nom montré à l’utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Capability::Embeddings => crate::kernel::i18n::fr("Recherche par le sens"),
            Capability::Transcription => crate::kernel::i18n::fr("Transcription de la parole"),
            Capability::Speech => crate::kernel::i18n::fr("Voix d’Alfred"),
            Capability::Diarization => crate::kernel::i18n::fr("Reconnaissance des locuteurs"),
            Capability::Ocr => crate::kernel::i18n::fr("Lecture du texte des images"),
            Capability::Vision => crate::kernel::i18n::fr("Compréhension des images"),
            Capability::Llm => crate::kernel::i18n::fr("Modèle de langage"),
            Capability::Decisions => "Décisions",
        }
    }

    /// Alfred a un modèle local pour cette capacité.
    pub fn has_local(self) -> bool {
        !matches!(self, Capability::Llm)
    }

    fn setting(self) -> String {
        format!("ai.provider.{}", self.id())
    }

    fn secret(self) -> String {
        format!("ai-provider-{}", self.id())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Fournisseurs
// ---------------------------------------------------------------------------------------------------------------

impl Provider {
    /// Le service à appeler, en distant ou fourni ; `None` en local.
    pub fn remote(&self) -> Option<&RemoteProvider> {
        match self {
            Provider::Local => None,
            Provider::Remote(remote) | Provider::Managed(remote) => Some(remote),
        }
    }

    fn kind(&self) -> &'static str {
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

    fn url(&self, path: &str) -> String {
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

/// Le domaine dont un modèle de cet ordinateur sert `capability` ; `None` : les décisions, le modèle de langage.
pub(crate) fn local_engine(state: &AppState, capability: Capability) -> Option<Arc<dyn LocalEngine>> {
    state.ports.all::<dyn LocalEngine>().into_iter().find(|engine| engine.capabilities().contains(&capability))
}

#[cfg(test)]
mod tests;
