//! Au démarrage : la clé du service au trousseau, puis la reprise des places de l’IA.

use std::sync::Arc;

use super::service::install_service_key;
use super::upgrade;
use crate::kernel::state::AppState;

/// Démarrage : copie la clé du service au trousseau, puis reprend les places de l’IA, en arrière-plan.
pub fn start(state: Arc<AppState>) {
    tokio::task::spawn_blocking(move || {
        if let Err(error) = install_service_key(&state) {
            log::warn!("service IA : {}", error.message);
        }
        // Un échec (trousseau fermé) ne change rien : les réglages d’avant servent, la reprise repart au prochain démarrage.
        if let Err(error) = upgrade::run(&state) {
            log::warn!("reprise des places de l’IA remise au prochain démarrage : {}", error.message);
        }
    });
}
