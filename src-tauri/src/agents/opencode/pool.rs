//! Serveurs `opencode serve` partagés entre les conversations (`agents::pool`). Une conversation s’ouvre ainsi sans
//! attendre un démarrage ni le chargement des fournisseurs. Les réglages de processus sont des drapeaux
//! d’environnement ; le jeton de la CLI `alfred` va dans l’environnement de chaque session.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::enclosure::{Runtime, Sandbox};
use crate::agents::adapters::folders;
use crate::agents::adapters::opencode_server::{user_config_content, Server};
use crate::agents::pool::{Pool, Pooled};
use crate::kernel::error::AppResult;

pub(super) type Lease = crate::agents::pool::Lease<Server>;

static POOL: LazyLock<Pool<Server>> = LazyLock::new(Pool::default);

impl Pooled for Server {
    fn exited(&self) -> bool {
        Server::exited(self)
    }
    fn stop(&self) {
        Server::stop(self);
    }
}

/// Serveur clos : un par clôture.
pub(super) struct Enclosed {
    /// Empreinte de la clôture (`Enclosure::key`), dans la clé du pool.
    pub key: String,
    /// Programme à lancer : le vrai, derrière le raccourci d’un installateur (`opencode_program.rs`).
    pub program: PathBuf,
    pub sandbox: Sandbox,
    /// Dossiers que le serveur écrit pour lui-même, créés avant son lancement.
    pub runtime: Runtime,
}

/// Emprunte le serveur de ces réglages, et le lance s’il ne tourne pas. `dir` : son dossier à lui, stable ; chaque
/// session donne le sien à sa création. `skills` : dossiers de skills chargés en plus de ceux qu’il trouve. Un serveur clos n’est partagé qu’entre les sessions de la même clôture.
pub(super) async fn borrow(program: &Path, dir: &Path, flags: Vec<&'static str>, skills: &[String], enclosed: Option<&Enclosed>) -> AppResult<Lease> {
    let program = enclosed.map_or(program, |enclosed| enclosed.program.as_path());
    let mut key: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
    if let Some(enclosed) = enclosed {
        key.push(format!("enclos={}", enclosed.key));
    }
    key.extend(skills.iter().map(|skill| format!("skill={skill}")));
    POOL.borrow((program.to_owned(), key), async || {
        folders::create(dir).await?;
        let mut env: Vec<(&'static str, String)> = flags.into_iter().map(|flag| (flag, "1".to_string())).collect();
        if !skills.is_empty() {
            env.push(("OPENCODE_CONFIG_CONTENT", with_skills(user_config_content().as_deref(), skills)));
        }
        if let Some(enclosed) = enclosed {
            for dir in enclosed.runtime.writable.iter().chain([&enclosed.runtime.temp]) {
                folders::create(dir).await?;
            }
            let temp = enclosed.runtime.temp.to_string_lossy().to_string();
            env.extend(["TMPDIR", "TEMP", "TMP"].map(|name| (name, temp.clone())));
            env.push(("TMPPREFIX", enclosed.runtime.temp.join("zsh").to_string_lossy().to_string()));
        }
        Ok(Server::start(program, &dir.to_string_lossy(), env, enclosed.map(|enclosed| &enclosed.sandbox)).await?)
    })
    .await
}

/// Configuration en ligne d’OpenCode, avec ces skills. Celle que l’utilisateur a déjà dans son environnement est gardée.
fn with_skills(user: Option<&str>, skills: &[String]) -> String {
    let mut config = user.and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok()).filter(|value| value.is_object()).unwrap_or_else(|| serde_json::json!({}));
    let mut all = config["skills"].as_array().cloned().unwrap_or_default();
    all.extend(skills.iter().map(|skill| serde_json::json!(skill)));
    config["skills"] = all.into();
    config.to_string()
}

/// Arrête tous les serveurs, empruntés ou non, à la fermeture d’Alfred.
pub(super) fn shutdown() {
    POOL.shutdown();
}

/// Adresses des serveurs en service (essais).
#[cfg(test)]
pub fn addresses() -> Vec<String> {
    POOL.running().iter().map(|server| server.base_url.clone()).collect()
}
