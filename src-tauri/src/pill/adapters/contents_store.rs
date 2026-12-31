//! La table des contenus annoncés (`contents.rs`) et de leurs cartes (`kept.rs`).

use rusqlite::{params, Connection, OptionalExtension};

use crate::pill::contents::Announced;
use crate::pill::questions::Question;
use crate::kernel::error::AppResult;

/// Contenus gardés dans la base.
pub(in crate::pill) const KEPT: usize = 200;

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS pill_contents (
           id TEXT PRIMARY KEY, at INTEGER NOT NULL, bell INTEGER NOT NULL, read INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL);",
    )?;
    // Ajoutée par AP-145 : une ancienne annonce n’a pas de carte à rendre.
    if db.prepare("SELECT card FROM pill_contents LIMIT 0").is_err() {
        db.execute_batch("ALTER TABLE pill_contents ADD COLUMN card INTEGER NOT NULL DEFAULT 0;")?;
    }
    Ok(())
}

pub(in crate::pill) fn write(db: &Connection, known: &Announced) -> AppResult<()> {
    let Announced { question, bell, card, read, .. } = known;
    db.execute(
        "INSERT INTO pill_contents (id, at, bell, read, data, card) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (id) DO UPDATE SET read = excluded.read, data = excluded.data, card = excluded.card",
        params![question.id, question.asked_at, bell, read, serde_json::to_string(question)?, card],
    )?;
    db.execute(
        "DELETE FROM pill_contents WHERE card = 0 AND id NOT IN (SELECT id FROM pill_contents ORDER BY at DESC, rowid DESC LIMIT ?1)",
        params![KEPT as i64],
    )?;
    Ok(())
}

pub(in crate::pill) fn data_of(db: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(db.query_row("SELECT data FROM pill_contents WHERE id = ?1", params![id], |row| row.get(0)).optional()?)
}

/// Le contenu `id` de la base, et s’il est lu.
pub(in crate::pill) fn stored_in(db: &Connection, id: &str) -> AppResult<Option<(Question, bool)>> {
    let found: Option<(String, bool)> = db.query_row("SELECT data, read FROM pill_contents WHERE id = ?1", params![id], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
    Ok(found.and_then(|(data, read)| serde_json::from_str(&data).ok().map(|question| (question, read))))
}

pub(in crate::pill) fn mark_read(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE pill_contents SET read = 1 WHERE id = ?1", params![id])?;
    Ok(())
}

/// Annoncés après `since` et jamais ouverts, `limit` au plus, du plus récent au plus ancien. `cards` : ceux qu’une carte
/// tient seulement.
pub(in crate::pill) fn waiting(db: &Connection, since: i64, limit: usize, cards: bool) -> AppResult<Vec<Question>> {
    let mut rows = db.prepare("SELECT data FROM pill_contents WHERE bell = 1 AND read = 0 AND at > ?1 AND card >= ?3 ORDER BY at DESC, rowid DESC LIMIT ?2")?;
    let data: Vec<String> = rows.query_map(params![since, limit as i64, cards], |row| row.get(0))?.collect::<Result<_, _>>()?;
    Ok(data.iter().filter_map(|data| serde_json::from_str(data).ok()).collect())
}

/// Plus aucune carte ne tient de contenu.
pub(in crate::pill) fn release_cards(db: &Connection) -> AppResult<()> {
    db.execute("UPDATE pill_contents SET card = 0 WHERE card = 1", [])?;
    Ok(())
}

/// Une carte tient le contenu `id`.
pub(in crate::pill) fn hold_card(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE pill_contents SET card = 1 WHERE id = ?1", params![id])?;
    Ok(())
}
