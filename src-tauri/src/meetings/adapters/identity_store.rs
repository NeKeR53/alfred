//! La base de « qui parle » : les marques, les locuteurs d’une réunion et leurs empreintes. Les règles sont dans
//! [`crate::meetings::identity`].

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};

use crate::meetings::identity::{Kind, Mark, Moment};
use crate::kernel::error::AppResult;

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS meeting_marks (
           id INTEGER PRIMARY KEY AUTOINCREMENT, meeting TEXT NOT NULL, kind TEXT NOT NULL,
           start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL, track INTEGER,
           name TEXT, voice TEXT, remember INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS meeting_marks_meeting ON meeting_marks (meeting);",
    )?;
    // Les empreintes de cette réunion s’effacent à la fin du traitement. 0 : une réunion d’avant
    // ([`erase_old_prints`]).
    let known: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('meetings') WHERE name = 'drops_prints'", [], |row| row.get::<_, i64>(0))? > 0;
    if !known {
        db.execute_batch("ALTER TABLE meetings ADD COLUMN drops_prints INTEGER NOT NULL DEFAULT 0")?;
    }
    Ok(())
}

pub fn add_mark(db: &Connection, meeting: &str, kind: Kind, at: Moment, name: Option<&str>, voice: Option<&str>, remember: bool) -> AppResult<i64> {
    db.execute(
        "INSERT INTO meeting_marks (meeting, kind, start_ms, end_ms, track, name, voice, remember) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![meeting, kind.id(), at.start as i64, at.end as i64, at.track.map(|t| t as i64), name, voice, remember],
    )?;
    Ok(db.last_insert_rowid())
}

pub fn marks(db: &Connection, meeting: &str) -> AppResult<Vec<Mark>> {
    let mut statement = db.prepare("SELECT id, kind, start_ms, end_ms, track, name, voice, remember FROM meeting_marks WHERE meeting = ?1 ORDER BY id")?;
    let rows = statement
        .query_map(params![meeting], |row| {
            Ok(Mark {
                id: row.get(0)?,
                kind: Kind::from_id(&row.get::<_, String>(1)?),
                at: Moment { start: row.get::<_, i64>(2)? as u64, end: row.get::<_, i64>(3)? as u64, track: row.get::<_, Option<i64>>(4)?.map(|t| t as usize) },
                name: row.get(5)?,
                voice: row.get(6)?,
                remember: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(in crate::meetings) fn remove_mark(db: &Connection, id: i64) -> AppResult<()> {
    db.execute("DELETE FROM meeting_marks WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn delete(db: &Connection, meeting: &str) -> AppResult<()> {
    db.execute("DELETE FROM meeting_marks WHERE meeting = ?1", params![meeting])?;
    Ok(())
}

/// La voix demandée par cette marque est gardée.
pub fn kept_voice(db: &Connection, mark: i64, voice: &str) -> AppResult<()> {
    db.execute("UPDATE meeting_marks SET remember = 0, voice = ?2 WHERE id = ?1", params![mark, voice])?;
    Ok(())
}

pub(in crate::meetings) fn rewrite_mark(db: &Connection, id: i64, name: &str, voice: Option<&str>) -> AppResult<()> {
    db.execute("UPDATE meeting_marks SET name = ?2, voice = ?3, remember = 0 WHERE id = ?1", params![id, name, voice])?;
    Ok(())
}

pub(in crate::meetings) fn rename_mark(db: &Connection, id: i64, name: &str) -> AppResult<()> {
    db.execute("UPDATE meeting_marks SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

pub(in crate::meetings) fn remember_mark(db: &Connection, id: i64) -> AppResult<()> {
    db.execute("UPDATE meeting_marks SET remember = 1 WHERE id = ?1", params![id])?;
    Ok(())
}

/// Le locuteur de chaque passage qui en a un, sans ceux d’Alfred.
pub(in crate::meetings) fn passage_speakers(db: &Connection, meeting: &str) -> AppResult<HashMap<i64, i64>> {
    let mut statement = db.prepare("SELECT idx, speaker FROM meeting_segments WHERE meeting = ?1 AND speaker >= 0")?;
    let rows = statement.query_map(params![meeting], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

pub(in crate::meetings) fn set_passage_speaker(db: &Connection, meeting: &str, idx: i64, speaker: Option<i64>) -> AppResult<()> {
    db.execute("UPDATE meeting_segments SET speaker = ?3 WHERE meeting = ?1 AND idx = ?2", params![meeting, idx, speaker])?;
    Ok(())
}

pub(in crate::meetings) struct Row {
    pub(in crate::meetings) speaker: i64,
    pub(in crate::meetings) name: Option<String>,
    pub(in crate::meetings) voice: Option<String>,
    pub(in crate::meetings) embedding: Option<Vec<u8>>,
    pub(in crate::meetings) speech_ms: i64,
}

pub(in crate::meetings) fn rows(db: &Connection, meeting: &str) -> AppResult<Vec<Row>> {
    let mut statement = db.prepare("SELECT speaker, name, voice, embedding, speech_ms FROM meeting_speakers WHERE meeting = ?1 AND speaker >= 0 ORDER BY speaker")?;
    let rows = statement
        .query_map(params![meeting], |row| Ok(Row { speaker: row.get(0)?, name: row.get(1)?, voice: row.get(2)?, embedding: row.get(3)?, speech_ms: row.get(4)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(in crate::meetings) fn remove_speakers(db: &Connection, meeting: &str) -> AppResult<()> {
    db.execute("DELETE FROM meeting_speakers WHERE meeting = ?1 AND speaker >= 0", params![meeting])?;
    Ok(())
}

pub(in crate::meetings) fn restore_speaker(db: &Connection, meeting: &str, row: &Row) -> AppResult<()> {
    db.execute(
        "INSERT INTO meeting_speakers (meeting, speaker, name, voice, embedding, speech_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![meeting, row.speaker, row.name, row.voice, row.embedding, row.speech_ms],
    )?;
    Ok(())
}

pub(in crate::meetings) fn add_speaker(db: &Connection, meeting: &str, speaker: i64, name: &str) -> AppResult<()> {
    db.execute("INSERT INTO meeting_speakers (meeting, speaker, name, speech_ms) VALUES (?1, ?2, ?3, 0)", params![meeting, speaker, name])?;
    Ok(())
}

pub(in crate::meetings) fn add_speech(db: &Connection, meeting: &str, speaker: i64, length: i64) -> AppResult<()> {
    db.execute("UPDATE meeting_speakers SET speech_ms = speech_ms + ?3 WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker, length])?;
    Ok(())
}

pub(in crate::meetings) fn take_speech(db: &Connection, meeting: &str, speaker: Option<i64>, length: i64) -> AppResult<()> {
    db.execute("UPDATE meeting_speakers SET speech_ms = MAX(0, speech_ms - ?3) WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker, length])?;
    Ok(())
}

/// `other` était la même personne que `kept` : ses passages et son temps de parole lui reviennent.
pub(in crate::meetings) fn absorb(db: &Connection, meeting: &str, other: i64, kept: i64) -> AppResult<()> {
    db.execute("UPDATE meeting_segments SET speaker = ?3 WHERE meeting = ?1 AND speaker = ?2", params![meeting, other, kept])?;
    // L’empreinte de celui qui a le plus parlé est la plus sûre.
    db.execute(
        "UPDATE meeting_speakers SET
           embedding = (SELECT embedding FROM meeting_speakers WHERE meeting = ?1 AND speaker IN (?2, ?3) ORDER BY embedding IS NULL, speech_ms DESC LIMIT 1),
           voice = COALESCE(voice, (SELECT voice FROM meeting_speakers WHERE meeting = ?1 AND speaker = ?2)),
           speech_ms = (SELECT SUM(speech_ms) FROM meeting_speakers WHERE meeting = ?1 AND speaker IN (?2, ?3))
         WHERE meeting = ?1 AND speaker = ?3",
        params![meeting, other, kept],
    )?;
    db.execute("DELETE FROM meeting_speakers WHERE meeting = ?1 AND speaker = ?2", params![meeting, other])?;
    Ok(())
}

/// `None` : ce locuteur n’existe pas.
pub(in crate::meetings) fn speaker_name(db: &Connection, meeting: &str, speaker: i64) -> AppResult<Option<Option<String>>> {
    Ok(db.query_row("SELECT name FROM meeting_speakers WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker], |row| row.get(0)).optional()?)
}

// ---------------------------------------------------------------------------------------------------------------
// Empreintes
// ---------------------------------------------------------------------------------------------------------------

/// Une nouvelle réunion : ses empreintes s’effaceront à la fin du traitement.
pub fn will_drop_prints(db: &Connection, meeting: &str) -> AppResult<()> {
    db.execute("UPDATE meetings SET drops_prints = 1 WHERE id = ?1", params![meeting])?;
    Ok(())
}

/// Met des zéros sur ce qui s’efface.
pub(in crate::meetings) fn secure_delete(db: &Connection, on: bool) -> rusqlite::Result<()> {
    db.query_row(&format!("PRAGMA secure_delete = {}", if on { "ON" } else { "OFF" }), [], |_| Ok(()))
}

pub(in crate::meetings) fn drop_meeting_prints(db: &Connection, meeting: &str) -> AppResult<()> {
    db.execute(
        "UPDATE meeting_speakers SET embedding = NULL WHERE meeting = ?1 AND embedding IS NOT NULL AND (SELECT drops_prints FROM meetings WHERE id = ?1) = 1",
        params![meeting],
    )?;
    Ok(())
}

/// Les empreintes des réunions d’avant. Rend leur nombre.
pub(in crate::meetings) fn drop_old_prints(db: &Connection) -> AppResult<usize> {
    Ok(db.execute(
        "UPDATE meeting_speakers SET embedding = NULL WHERE embedding IS NOT NULL AND meeting IN (SELECT id FROM meetings WHERE drops_prints = 0)",
        [],
    )?)
}

pub(in crate::meetings) fn all_drop_prints(db: &Connection) -> AppResult<()> {
    db.execute("UPDATE meetings SET drops_prints = 1 WHERE drops_prints = 0", [])?;
    Ok(())
}

/// `(réunion, locuteur, voix, nom)` de chaque empreinte gardée.
pub(in crate::meetings) fn speakers_with_print(db: &Connection) -> AppResult<Vec<(String, i64, Option<String>, Option<String>)>> {
    let mut statement = db.prepare("SELECT meeting, speaker, voice, name FROM meeting_speakers WHERE embedding IS NOT NULL")?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, Option<String>>(2)?, row.get::<_, Option<String>>(3)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(in crate::meetings) fn drop_print(db: &Connection, meeting: &str, speaker: i64) -> AppResult<()> {
    db.execute("UPDATE meeting_speakers SET embedding = NULL WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker])?;
    Ok(())
}
