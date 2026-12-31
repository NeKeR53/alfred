//! La base ouverte à part pour le nettoyage de son fichier ([`crate::meetings::scrub`]).

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use crate::kernel::error::AppResult;

pub(in crate::meetings) fn open(path: &Path, patience: Duration) -> rusqlite::Result<Connection> {
    // Sans créer la base : un premier démarrage n’a rien à nettoyer.
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    db.busy_timeout(patience)?;
    db.set_transaction_behavior(TransactionBehavior::Immediate);
    Ok(db)
}

/// Réécrit le fichier et vide le journal ; `false` : une lecture tient encore le journal.
pub(in crate::meetings) fn rewrite(db: &Connection) -> AppResult<bool> {
    // Le journal garde les octets effacés tant qu’une lecture le tient ; un disque plein le laisse aussi trop long.
    let emptied = || db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok(row.get::<_, i64>(0)? == 0));
    let rewritten = db.execute_batch("VACUUM");
    let emptied = emptied();
    rewritten?;
    Ok(emptied?)
}

/// Reste-t-il une réunion d’avant, à effacer ?
pub(in crate::meetings) fn old_prints_left(db: &Connection) -> AppResult<bool> {
    Ok(db.query_row("SELECT EXISTS (SELECT 1 FROM meetings WHERE drops_prints = 0)", [], |row| row.get(0))?)
}
