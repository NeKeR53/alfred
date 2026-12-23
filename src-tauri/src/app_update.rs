//! Nouvelle version d’Alfred déposée pendant qu’il tourne (un `pnpm socle:updated` après une publication de
//! socle-ui, un redéploiement à la main) : le cœur le voit à la date de son exécutable et l’annonce une fois
//! (`app:updated`) ; la fenêtre principale propose de relancer (`alfred_restart`).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::json;

use crate::state::AppState;

/// Événement d’une nouvelle version prête, reçu par les coquilles.
pub const APP_UPDATED: &str = "app:updated";

/// Délai entre deux regards sur l’exécutable.
const EVERY: Duration = Duration::from_secs(15);

/// Date et taille d’un fichier ; `None` s’il n’existe pas (pendant qu’on le remplace).
fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// Ce qu’on sait de l’exécutable : celui du lancement, et le dernier vu (une copie en cours change encore).
pub struct Watch {
    path: PathBuf,
    started: Option<(SystemTime, u64)>,
    last: Option<(SystemTime, u64)>,
    announced: bool,
}

impl Watch {
    pub fn new(path: PathBuf) -> Self {
        let started = stamp(&path);
        Self { path, started, last: started, announced: false }
    }

    /// Vrai une seule fois : l’exécutable a changé depuis le lancement, et il n’a plus bougé depuis le regard
    /// précédent (la copie est finie).
    pub fn poll(&mut self) -> bool {
        let now = stamp(&self.path);
        let settled = now.is_some() && now == self.last;
        self.last = now;
        if self.announced || !settled || now == self.started {
            return false;
        }
        self.announced = true;
        true
    }
}

/// Surveille l’exécutable, dans une version installée seulement : en développement, `tauri dev` relance déjà.
pub fn start(state: std::sync::Arc<AppState>) {
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(path) = std::env::current_exe() else { return };
    let mut watch = Watch::new(path);
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(EVERY).await;
            if watch.poll() {
                state.emit(APP_UPDATED, json!({}));
            }
        }
    });
}

/// Relance Alfred sur l’exécutable actuel (la nouvelle version, s’il a été remplacé). La demande passe par la fin
/// normale de l’application : les agents et les noyaux Python s’arrêtent. `restart` se bloque ou les laisse tourner
/// quand il part du fil principal.
#[tauri::command]
pub fn alfred_restart(app: tauri::AppHandle) {
    app.request_restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_executable_is_announced_once_when_it_stops_changing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alfred");
        std::fs::write(&path, "v1").unwrap();
        let mut watch = Watch::new(path.clone());
        assert!(!watch.poll(), "rien n’a changé");

        std::fs::remove_file(&path).unwrap();
        assert!(!watch.poll(), "remplacement en cours : le fichier manque");
        std::fs::write(&path, "v2, plus longue").unwrap();
        assert!(!watch.poll(), "nouveau fichier : on attend qu’il ne bouge plus");
        assert!(watch.poll(), "il est stable : annoncé");
        assert!(!watch.poll(), "une seule annonce");
    }
}
