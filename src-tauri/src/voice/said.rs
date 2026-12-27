//! Journal local des phrases qu’Alfred a fait entendre (AP-153, `docs/agents-et-pastille.md`), dans la base du poste.
//!
//! La conversation s’y lit après son affichage : une phrase dite sans marque `<say>` y garde son haut-parleur, après la
//! phrase suivante et après un redémarrage. Une réécoute n’y ajoute rien.

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Phrases gardées au plus : les plus anciennes partent.
const KEPT: i64 = 500;
/// Phrases rendues au plus par une lecture.
const READ: i64 = 50;

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS voice_said (
           id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, conversation TEXT NOT NULL, agent TEXT NOT NULL,
           phrase TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS voice_said_conversation ON voice_said (conversation, id DESC);",
    )?;
    Ok(())
}

fn db(state: &AppState) -> AppResult<crate::held::Guard<'_, Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

/// Garde une phrase qui se fait entendre. `conversation` : celle qui répond, vide si aucune.
pub fn record(state: &AppState, conversation: &str, agent: &str, phrase: &str) -> AppResult<()> {
    let db = db(state)?;
    db.execute(
        "INSERT INTO voice_said (at, conversation, agent, phrase) VALUES (?1, ?2, ?3, ?4)",
        params![chrono::Utc::now().timestamp_millis(), conversation, agent, phrase],
    )?;
    db.execute("DELETE FROM voice_said WHERE id <= ?1", [db.last_insert_rowid() - KEPT])?;
    Ok(())
}

/// Les dernières phrases dites d’une conversation, de la plus ancienne à la plus récente.
pub fn list(state: &AppState, conversation: &str) -> AppResult<Vec<Value>> {
    let db = db(state)?;
    let mut statement = db.prepare(
        "SELECT at, agent, phrase FROM (
           SELECT id, at, agent, phrase FROM voice_said WHERE conversation = ?1 ORDER BY id DESC LIMIT ?2) ORDER BY id",
    )?;
    let rows = statement.query_map(params![conversation, READ], |row| {
        Ok(json!({
            "at": row.get::<_, i64>(0)?, "conversation": conversation,
            "agent": row.get::<_, String>(1)?, "phrase": row.get::<_, String>(2)?,
        }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_keeps_the_last_phrases_of_each_conversation() {
        let (state, _dir) = crate::clients::testing::test_state();
        for n in 0..KEPT + 20 {
            record(&state, if n % 2 == 0 { "pair" } else { "" }, "alfred", &format!("Phrase {n}.")).unwrap();
        }
        let count: i64 = db(&state).unwrap().query_row("SELECT count(*) FROM voice_said", [], |row| row.get(0)).unwrap();
        assert_eq!(count, KEPT, "les plus anciennes partent");
        let read = list(&state, "pair").unwrap();
        assert_eq!(read.len(), READ as usize);
        assert_eq!(read.last().unwrap()["phrase"], json!(format!("Phrase {}.", KEPT + 18)));
        assert!(read.windows(2).all(|pair| pair[0]["at"].as_i64() <= pair[1]["at"].as_i64()));
        assert!(list(&state, "ailleurs").unwrap().is_empty());
    }
}
