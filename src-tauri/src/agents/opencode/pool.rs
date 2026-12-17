//! Serveurs `opencode serve` partagés entre les conversations (`agents::pool`). Une conversation s’ouvre ainsi sans
//! attendre un démarrage ni le chargement des fournisseurs. Les réglages de processus sont des drapeaux
//! d’environnement ; le jeton de la CLI `alfred` va dans l’environnement de chaque session.

use std::path::Path;
use std::sync::LazyLock;

use super::server::Server;
use crate::agents::pool::{Pool, Pooled};
use crate::error::AppResult;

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

/// Emprunte le serveur de ces réglages, et le lance s’il ne tourne pas. `dir` : son dossier à lui, stable ; chaque
/// session donne le sien à sa création.
pub(super) async fn borrow(program: &Path, dir: &Path, flags: Vec<&'static str>) -> AppResult<Lease> {
    let key = (program.to_owned(), flags.iter().map(|flag| flag.to_string()).collect());
    POOL.borrow(key, async || {
        tokio::fs::create_dir_all(dir).await?;
        let env = flags.into_iter().map(|flag| (flag, "1".to_string())).collect();
        Server::start(program, &dir.to_string_lossy(), env).await
    })
    .await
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
