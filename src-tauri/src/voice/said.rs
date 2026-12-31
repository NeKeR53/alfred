//! Journal local des phrases qu’Alfred a fait entendre (AP-153, `docs/agents-et-pastille.md`), dans la base du poste.
//!
//! La conversation s’y lit après son affichage : une phrase dite sans marque `<say>` y garde son haut-parleur, après la
//! phrase suivante et après un redémarrage. Une réécoute n’y ajoute rien.

use rusqlite::Connection;
use serde_json::Value;

use super::adapters::said_store;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Phrases gardées au plus : les plus anciennes partent.
const KEPT: i64 = 500;
/// Phrases rendues au plus par une lecture.
const READ: i64 = 50;

pub fn migrate(db: &Connection) -> AppResult<()> {
    said_store::migrate(db)
}

/// Garde une phrase qui se fait entendre. `conversation` : celle qui répond, vide si aucune.
pub fn record(state: &AppState, conversation: &str, agent: &str, phrase: &str) -> AppResult<()> {
    let db = state.app_db()?;
    let id = said_store::insert(&db, chrono::Utc::now().timestamp_millis(), conversation, agent, phrase)?;
    said_store::delete_up_to(&db, id - KEPT)
}

/// Les dernières phrases dites d’une conversation, de la plus ancienne à la plus récente.
pub fn list(state: &AppState, conversation: &str) -> AppResult<Vec<Value>> {
    let db = state.app_db()?;
    said_store::last_of(&db, conversation, READ)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_journal_keeps_the_last_phrases_of_each_conversation() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        for n in 0..KEPT + 20 {
            record(&state, if n % 2 == 0 { "pair" } else { "" }, "alfred", &format!("Phrase {n}.")).unwrap();
        }
        let count: i64 = state.app_db().unwrap().query_row("SELECT count(*) FROM voice_said", [], |row| row.get(0)).unwrap();
        assert_eq!(count, KEPT, "les plus anciennes partent");
        let read = list(&state, "pair").unwrap();
        assert_eq!(read.len(), READ as usize);
        assert_eq!(read.last().unwrap()["phrase"], json!(format!("Phrase {}.", KEPT + 18)));
        assert!(read.windows(2).all(|pair| pair[0]["at"].as_i64() <= pair[1]["at"].as_i64()));
        assert!(list(&state, "ailleurs").unwrap().is_empty());
    }
}
