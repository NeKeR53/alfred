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

pub use crate::ai::api::{json_in, Capability, ChatMessage, ChatOptions, Provider, RemoteProvider};

mod cache;
mod calls;
mod capability;
mod choices;
mod local;
mod modules;
mod remote;
mod screen;
mod service;
mod startup;
mod upgrade;

#[cfg(test)]
pub use crate::ai::api::Part;
pub use cache::secrets_changed;
pub use calls::{block_on, chat, diarize, embed, speak, transcribe};
pub(crate) use capability::local_engine;
pub use choices::{resolve, resolve_blocking, uses_service};
pub use modules::{declares, manifest_problems, memory_model, memory_writer, module_steps, module_warnings, resolve_for_module, resolve_for_module_blocking, set_memory_model};
pub use remote::normalize_base_url;
pub use screen::handle;
pub use service::service;
pub use startup::start;
pub use upgrade::adopt_space;

#[cfg(test)]
use service::{use_service, ServiceConfig};
#[cfg(test)]
mod tests;
