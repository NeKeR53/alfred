//! Une empreinte de voix effacée quitte aussi le fichier de la base, pas seulement sa colonne.
//!
//! Chaque effacement (fin d’une réunion, voix oubliée, réunion supprimée, réunions d’avant) pose une marque dans la même
//! écriture ([`mark`]). En arrière-plan, la base se réécrit alors sans ses restes (`app_db_rewrite`), puis la marque s’en
//! va. Alfred fermé au milieu, disque plein, base toujours occupée : la marque reste, et le démarrage suivant recommence.
//! Rien n’est dit fait avant la fin.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde_json::json;

use crate::app_db::{get_setting, now, set_setting};
use crate::app_db_rewrite;
use crate::error::{AppError, AppResult};
use crate::held;
use crate::state::AppState;

const TO_CLEAN: &str = "meetings.printsToClean";
/// Posé quand les empreintes des réunions d’avant ont quitté la base et son fichier.
pub const OLD_DONE: &str = "meetings.oldPrintsErased";
/// Attentes entre les essais d’un même lancement, si la base est occupée.
const WAITS: [Duration; 5] = [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600)];

/// Le fichier est à nettoyer. S’écrit avec l’effacement, dans la même transaction.
pub fn mark(db: &Connection) -> AppResult<()> {
    set_setting(db, TO_CLEAN, &json!(marked(db)?.unwrap_or(0) + 1))
}

/// Compte les effacements depuis le dernier nettoyage ; `None` : le fichier est propre.
fn marked(db: &Connection) -> AppResult<Option<i64>> {
    Ok(get_setting(db, TO_CLEAN)?.and_then(|value| value.as_i64()))
}

/// Nettoie le fichier en arrière-plan, s’il le faut. Une seule tâche à la fois : elle voit aussi les effacements qui
/// arrivent pendant qu’elle travaille.
pub fn later(state: &AppState) {
    let running = state.prints_cleaning.clone();
    if running.swap(true, Ordering::SeqCst) {
        return;
    }
    let (db, path) = (state.app_db.clone(), Arc::<Path>::from(state.data_dir.join("alfred.sqlite")));
    crate::blocking::spawn(async move {
        loop {
            let cleaned = clean(&db, &path).await;
            running.store(false, Ordering::SeqCst);
            // Un effacement arrivé entre la dernière lecture et ici a trouvé la tâche encore en route : elle repart.
            if !cleaned || !waiting(&path).await || running.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    });
}

/// La marque, lue sans prendre la base d’Alfred.
fn asked(path: &Path) -> AppResult<Option<i64>> {
    marked(&Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?)
}

async fn waiting(path: &Arc<Path>) -> bool {
    let path = path.clone();
    matches!(tokio::task::spawn_blocking(move || asked(&path)).await, Ok(Ok(Some(_))))
}

/// `false` : le fichier reste à nettoyer au prochain démarrage.
async fn clean(db: &Arc<held::Mutex<Connection>>, path: &Arc<Path>) -> bool {
    for wait in WAITS {
        tokio::time::sleep(wait).await;
        let (db, path) = (db.clone(), path.clone());
        match tokio::task::spawn_blocking(move || once(&db, &path)).await {
            Ok(Ok(true)) => return true,
            Ok(Ok(false)) => {}
            Ok(Err(error)) => {
                log::warn!("Voix effacées : le fichier de la base n’est pas encore nettoyé, Alfred réessaiera au prochain démarrage ({})", error.message);
                return false;
            }
            Err(_) => return false,
        }
    }
    log::warn!("Voix effacées : la base est restée occupée, Alfred nettoiera son fichier au prochain démarrage");
    false
}

/// Un essai. `false` : la base est occupée, rien n’a changé. Bloquant.
pub fn once(db: &held::Mutex<Connection>, path: &Path) -> AppResult<bool> {
    if asked(path)?.is_none() {
        return Ok(true);
    }
    let start = Instant::now();
    let clean = app_db_rewrite::rewrite(db, path, |copy| {
        // Dans la copie : « fait » arrive avec le fichier propre, ou pas du tout.
        let tx = copy.unchecked_transaction()?;
        set_setting(&tx, TO_CLEAN, &serde_json::Value::Null)?;
        let old_left: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM meetings WHERE drops_prints = 0)", [], |row| row.get(0))?;
        if !old_left && get_setting(&tx, OLD_DONE)?.is_none() {
            set_setting(&tx, OLD_DONE, &json!(now()))?;
        }
        Ok::<_, AppError>(tx.commit()?)
    })?;
    if clean {
        log::info!("Voix effacées : le fichier de la base est nettoyé, en {} ms avec l’attente d’un moment calme", start.elapsed().as_millis());
    }
    Ok(clean)
}
