//! Les réunions dans la base d’Alfred (hors de l’espace : elles sont à l’utilisateur, pas à un module) : la réunion,
//! ses segments transcrits, ses locuteurs, les voix nommées, et l’index plein texte (FTS5) de la recherche.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};
use crate::voice::api::Word;
pub use crate::meetings::api::KeptVoice as Voice;

pub fn migrate(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS meetings (
           id TEXT PRIMARY KEY, title TEXT NOT NULL, created_at TEXT NOT NULL, source TEXT NOT NULL,
           status TEXT NOT NULL, error TEXT, notice TEXT, duration_ms INTEGER NOT NULL DEFAULT 0,
           language TEXT NOT NULL DEFAULT 'fr', model TEXT, diarized INTEGER NOT NULL DEFAULT 0, summary TEXT);
         CREATE TABLE IF NOT EXISTS meeting_segments (
           meeting TEXT NOT NULL, idx INTEGER NOT NULL, start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL,
           text TEXT NOT NULL, speaker INTEGER, PRIMARY KEY (meeting, idx));
         CREATE TABLE IF NOT EXISTS meeting_speakers (
           meeting TEXT NOT NULL, speaker INTEGER NOT NULL, name TEXT, voice TEXT, embedding BLOB,
           speech_ms INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (meeting, speaker));
         CREATE TABLE IF NOT EXISTS meeting_voices (
           id TEXT PRIMARY KEY, name TEXT NOT NULL, embedding BLOB NOT NULL, samples INTEGER NOT NULL,
           updated_at TEXT NOT NULL);
         CREATE VIRTUAL TABLE IF NOT EXISTS meeting_search USING fts5(
           meeting UNINDEXED, kind UNINDEXED, ref UNINDEXED, text, tokenize = 'unicode61 remove_diacritics 2');",
    )?;
    // Nombre de participants, donné par l’utilisateur (NULL : inconnu). Ajouté aux bases d’avant.
    let has_participants: bool =
        db.query_row("SELECT COUNT(*) FROM pragma_table_info('meetings') WHERE name = 'participants'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_participants {
        db.execute_batch("ALTER TABLE meetings ADD COLUMN participants INTEGER")?;
    }
    // Personnes présentes, données par l’utilisateur : identifiants de voix enregistrées, en JSON (NULL : rien dit).
    let has_people: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('meetings') WHERE name = 'people'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_people {
        db.execute_batch("ALTER TABLE meetings ADD COLUMN people TEXT")?;
    }
    // Piste d’où vient un passage (0 micro, 1 son du système ; NULL : le son entier). Ajouté aux bases d’avant.
    let has_track: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('meeting_segments') WHERE name = 'track'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_track {
        db.execute_batch("ALTER TABLE meeting_segments ADD COLUMN track INTEGER")?;
    }
    // D’où vient l’empreinte d’une voix enregistrée : la réunion et le locuteur nommés en dernier. Ajouté aux bases
    // d’avant (NULL : inconnu).
    let has_source: bool =
        db.query_row("SELECT COUNT(*) FROM pragma_table_info('meeting_voices') WHERE name = 'source_meeting'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_source {
        db.execute_batch("ALTER TABLE meeting_voices ADD COLUMN source_meeting TEXT; ALTER TABLE meeting_voices ADD COLUMN source_speaker INTEGER;")?;
    }
    // Une conversation continue (AP-146) est une réunion d’un genre à part ; son son s’efface après `audio_until`.
    let has_kind: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('meetings') WHERE name = 'kind'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_kind {
        db.execute_batch("ALTER TABLE meetings ADD COLUMN kind TEXT NOT NULL DEFAULT 'reunion'; ALTER TABLE meetings ADD COLUMN audio_until TEXT;")?;
    }
    // Ce qu’un passage a demandé à Alfred, en JSON (`{agent, state}`).
    let has_ask: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('meeting_segments') WHERE name = 'ask'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_ask {
        db.execute_batch("ALTER TABLE meeting_segments ADD COLUMN ask TEXT")?;
    }
    // La suite d’une réunion finie (AP-147, `followup.rs`), en JSON ; `titled` : le titre vient de l’utilisateur.
    let has_followup: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('meetings') WHERE name = 'followup'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_followup {
        db.execute_batch("ALTER TABLE meetings ADD COLUMN followup TEXT; ALTER TABLE meetings ADD COLUMN titled INTEGER NOT NULL DEFAULT 0;")?;
    }
    // Le temps de chaque mot d’un passage (AP-186), en JSON ; NULL : inconnu (service distant, réunion d’avant).
    let has_words: bool = db.query_row("SELECT COUNT(*) FROM pragma_table_info('meeting_segments') WHERE name = 'words'", [], |row| row.get::<_, i64>(0))? > 0;
    if !has_words {
        db.execute_batch("ALTER TABLE meeting_segments ADD COLUMN words TEXT")?;
    }
    crate::meetings::adapters::identity_store::migrate(db)
}

fn people_of(text: Option<String>) -> Vec<String> {
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Les personnes présentes à une réunion (identifiants de voix enregistrées), vide si rien n’a été dit.
pub fn people(db: &Connection, id: &str) -> AppResult<Vec<String>> {
    let text: Option<Option<String>> = db.query_row("SELECT people FROM meetings WHERE id = ?1", params![id], |row| row.get(0)).optional()?;
    text.ok_or_else(not_found).map(people_of)
}

pub fn set_people(db: &Connection, id: &str, people: &[String]) -> AppResult<()> {
    let text = (!people.is_empty()).then(|| json!(people).to_string());
    let changed = db.execute("UPDATE meetings SET people = ?2 WHERE id = ?1", params![id, text])?;
    if changed == 0 {
        return Err(not_found());
    }
    Ok(())
}

/// Le nombre de participants d’une réunion, s’il est connu.
pub fn participants(db: &Connection, id: &str) -> AppResult<Option<usize>> {
    let count: Option<Option<i64>> = db.query_row("SELECT participants FROM meetings WHERE id = ?1", params![id], |row| row.get(0)).optional()?;
    count.ok_or_else(not_found).map(|count| count.map(|c| c.max(1) as usize))
}

pub fn set_participants(db: &Connection, id: &str, count: Option<u32>) -> AppResult<()> {
    let changed = db.execute("UPDATE meetings SET participants = ?2 WHERE id = ?1", params![id, count])?;
    if changed == 0 {
        return Err(not_found());
    }
    Ok(())
}

pub fn embedding_to_blob(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn blob_to_embedding(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

pub struct NewMeeting<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub source: &'a str,
    pub status: &'a str,
    pub language: &'a str,
    pub model: &'a str,
}

/// Le genre d’une réunion : `reunion` ou `conversation`.
pub fn set_kind(db: &Connection, id: &str, kind: &str) -> AppResult<()> {
    db.execute("UPDATE meetings SET kind = ?2 WHERE id = ?1", params![id, kind])?;
    Ok(())
}

pub fn set_audio_until(db: &Connection, id: &str, until: &str) -> AppResult<()> {
    db.execute("UPDATE meetings SET audio_until = ?2 WHERE id = ?1", params![id, until])?;
    Ok(())
}

/// Les conversations finies : (identifiant, début, durée en ms, date d’effacement du son).
pub fn conversations_with_sound(db: &Connection) -> AppResult<Vec<(String, String, i64, Option<String>)>> {
    let mut statement = db.prepare("SELECT id, created_at, duration_ms, audio_until FROM meetings WHERE kind = 'conversation' AND status != 'recording'")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Note ce qu’un passage a demandé à Alfred : le passage qui commence là.
pub fn set_ask(db: &Connection, meeting: &str, start_ms: u64, agent: &str, state: &str) -> AppResult<()> {
    let ask = json!({ "agent": agent, "state": state }).to_string();
    db.execute("UPDATE meeting_segments SET ask = ?3 WHERE meeting = ?1 AND start_ms = ?2 AND (speaker IS NULL OR speaker >= 0)", params![meeting, start_ms as i64, ask])?;
    Ok(())
}

pub fn create(db: &Connection, meeting: &NewMeeting<'_>) -> AppResult<()> {
    db.execute(
        "INSERT INTO meetings (id, title, created_at, source, status, language, model) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![meeting.id, meeting.title, crate::kernel::app_db::now(), meeting.source, meeting.status, meeting.language, meeting.model],
    )?;
    crate::meetings::adapters::identity_store::will_drop_prints(db, meeting.id)?;
    db.execute(
        "INSERT INTO meeting_search (meeting, kind, ref, text) VALUES (?1, 'title', NULL, ?2)",
        params![meeting.id, meeting.title],
    )?;
    Ok(())
}

pub fn set_status(db: &Connection, id: &str, status: &str, error: Option<&str>) -> AppResult<()> {
    db.execute("UPDATE meetings SET status = ?2, error = ?3 WHERE id = ?1", params![id, status, error])?;
    Ok(())
}

pub fn set_notice(db: &Connection, id: &str, notice: Option<&str>) -> AppResult<()> {
    db.execute("UPDATE meetings SET notice = ?2 WHERE id = ?1", params![id, notice])?;
    Ok(())
}

pub fn set_duration(db: &Connection, id: &str, duration_ms: u64) -> AppResult<()> {
    db.execute("UPDATE meetings SET duration_ms = ?2 WHERE id = ?1", params![id, duration_ms as i64])?;
    Ok(())
}

pub fn rename(db: &Connection, id: &str, title: &str) -> AppResult<()> {
    let changed = db.execute("UPDATE meetings SET title = ?2 WHERE id = ?1", params![id, title])?;
    if changed == 0 {
        return Err(not_found());
    }
    db.execute("UPDATE meeting_search SET text = ?2 WHERE meeting = ?1 AND kind = 'title'", params![id, title])?;
    Ok(())
}

pub fn not_found() -> AppError {
    AppError::new("Cette réunion n’existe plus.")
}

/// Ajoute un segment transcrit ; rend son numéro.
pub fn add_segment(db: &Connection, meeting: &str, start_ms: u64, end_ms: u64, text: &str) -> AppResult<i64> {
    let idx: i64 = db.query_row(
        "SELECT COALESCE(MAX(idx) + 1, 0) FROM meeting_segments WHERE meeting = ?1",
        params![meeting],
        |row| row.get(0),
    )?;
    db.execute(
        "INSERT INTO meeting_segments (meeting, idx, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![meeting, idx, start_ms as i64, end_ms as i64, text],
    )?;
    db.execute(
        "INSERT INTO meeting_search (meeting, kind, ref, text) VALUES (?1, 'segment', ?2, ?3)",
        params![meeting, idx, text],
    )?;
    Ok(idx)
}

/// Ajoute la réponse dite par Alfred en réunion (AP-13), au nom de son locuteur réservé ; le crée au besoin, son temps
/// de parole grandit à chaque réponse. Rend le numéro du passage.
pub fn add_alfred_segment(db: &Connection, meeting: &str, start_ms: u64, end_ms: u64, text: &str) -> AppResult<i64> {
    let idx = add_segment(db, meeting, start_ms, end_ms, text)?;
    let alfred = crate::meetings::alfred::ALFRED_SPEAKER;
    db.execute("UPDATE meeting_segments SET speaker = ?3 WHERE meeting = ?1 AND idx = ?2", params![meeting, idx, alfred])?;
    db.execute(
        "INSERT INTO meeting_speakers (meeting, speaker, name, voice, embedding, speech_ms) VALUES (?1, ?2, ?3, NULL, NULL, ?4)
         ON CONFLICT (meeting, speaker) DO UPDATE SET speech_ms = speech_ms + excluded.speech_ms",
        params![meeting, alfred, crate::meetings::alfred::ALFRED_NAME, end_ms.saturating_sub(start_ms) as i64],
    )?;
    Ok(idx)
}

pub fn segments(db: &Connection, meeting: &str) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT idx, start_ms, end_ms, text, speaker, ask FROM meeting_segments WHERE meeting = ?1 ORDER BY idx",
    )?;
    let rows = statement
        .query_map(params![meeting], |row| {
            let mut segment = json!({
                "idx": row.get::<_, i64>(0)?, "startMs": row.get::<_, i64>(1)?, "endMs": row.get::<_, i64>(2)?,
                "text": row.get::<_, String>(3)?, "speaker": row.get::<_, Option<i64>>(4)?,
            });
            if let Some(ask) = row.get::<_, Option<String>>(5)?.and_then(|text| serde_json::from_str::<Value>(&text).ok()) {
                segment["ask"] = ask;
            }
            Ok(segment)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Note la piste d’où vient un passage.
pub fn set_segment_track(db: &Connection, meeting: &str, idx: i64, track: Option<usize>) -> AppResult<()> {
    db.execute("UPDATE meeting_segments SET track = ?3 WHERE meeting = ?1 AND idx = ?2", params![meeting, idx, track.map(|t| t as i64)])?;
    Ok(())
}

/// Note le temps de chaque mot d’un passage ; rien sans mots.
pub fn set_segment_words(db: &Connection, meeting: &str, idx: i64, words: &[Word]) -> AppResult<()> {
    let words = (!words.is_empty()).then(|| serde_json::to_string(words).expect("mots sérialisables"));
    db.execute("UPDATE meeting_segments SET words = ?3 WHERE meeting = ?1 AND idx = ?2", params![meeting, idx, words])?;
    Ok(())
}

/// Les mots des passages qui les ont, et dont ils redisent encore le texte ([`crate::meetings::words::matches`]).
pub fn segment_words(db: &Connection, meeting: &str) -> AppResult<HashMap<i64, Vec<Word>>> {
    let mut statement = db.prepare("SELECT idx, text, words FROM meeting_segments WHERE meeting = ?1 AND words IS NOT NULL")?;
    let rows = statement
        .query_map(params![meeting], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().filter_map(|(idx, text, words)| Some((idx, read_words(&text, &words)?))).collect())
}

/// Les mots d’un seul passage : une coupe ne relit pas toute la réunion. Vide s’ils manquent ou ne redisent pas le texte.
pub fn words_of(db: &Connection, meeting: &str, idx: i64) -> AppResult<Vec<Word>> {
    let row: Option<(String, String)> = db
        .query_row("SELECT text, words FROM meeting_segments WHERE meeting = ?1 AND idx = ?2 AND words IS NOT NULL", params![meeting, idx], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    Ok(row.and_then(|(text, words)| read_words(&text, &words)).unwrap_or_default())
}

fn read_words(text: &str, words: &str) -> Option<Vec<Word>> {
    let words: Vec<Word> = serde_json::from_str(words).ok()?;
    crate::meetings::words::matches(text, &words).then_some(words)
}

/// Retire les passages du micro, entre `from` et `to` (ms), qui répètent la visio au même moment (l’écho des
/// haut-parleurs, écrit avant d’être reconnu). Rend leur nombre.
pub fn drop_repeats(db: &mut Connection, meeting: &str, from: u64, to: u64) -> AppResult<usize> {
    let passages = |db: &Connection, track: usize, from: i64, to: i64| -> AppResult<Vec<(i64, i64, i64, String)>> {
        let mut statement = db.prepare("SELECT idx, start_ms, end_ms, text FROM meeting_segments WHERE meeting = ?1 AND track = ?2 AND end_ms > ?3 AND start_ms < ?4 ORDER BY idx")?;
        let rows = statement.query_map(params![meeting, track as i64, from, to], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    };
    let mut repeats = Vec::new();
    for (idx, start, end, text) in passages(db, crate::meetings::diarize::MIC, from as i64, to as i64)? {
        let call: Vec<String> = passages(db, crate::meetings::diarize::SYSTEM, start, end)?.into_iter().map(|(.., text)| text).collect();
        if crate::meetings::echo::repeats(&text, &call.join(" ")) {
            repeats.push(idx);
        }
    }
    let tx = db.transaction()?;
    for idx in &repeats {
        tx.execute("DELETE FROM meeting_segments WHERE meeting = ?1 AND idx = ?2", params![meeting, idx])?;
        tx.execute("DELETE FROM meeting_search WHERE meeting = ?1 AND kind = 'segment' AND ref = ?2", params![meeting, idx])?;
    }
    tx.commit()?;
    Ok(repeats.len())
}

/// Un passage à attribuer : son numéro, ses bornes en ms et sa piste.
pub struct Span {
    pub idx: i64,
    pub start: u64,
    pub end: u64,
    pub track: Option<usize>,
}

/// Bornes des segments, pour leur attribuer un locuteur. Les passages d’Alfred (AP-13) n’en font pas partie : ils
/// gardent son nom.
pub fn segment_spans(db: &Connection, meeting: &str) -> AppResult<Vec<Span>> {
    let mut statement = db.prepare(
        "SELECT idx, start_ms, end_ms, track FROM meeting_segments WHERE meeting = ?1 AND (speaker IS NULL OR speaker >= 0) ORDER BY idx",
    )?;
    let rows = statement
        .query_map(params![meeting], |row| {
            Ok(Span { idx: row.get(0)?, start: row.get::<_, i64>(1)? as u64, end: row.get::<_, i64>(2)? as u64, track: row.get::<_, Option<i64>>(3)?.map(|t| t as usize) })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Remplace le segment `idx` par plusieurs `(début, fin, texte)`, à sa place : les segments suivants sont
/// renumérotés, pour que les numéros restent uniques et dans l’ordre du temps (la page les prend pour clés).
pub fn split_segment(db: &mut Connection, meeting: &str, idx: i64, parts: &[(u64, u64, String)]) -> AppResult<()> {
    if parts.is_empty() {
        return Ok(());
    }
    let shift = parts.len() as i64 - 1;
    let mut words = words_of(db, meeting, idx)?;
    // Les morceaux se partagent les mots du passage, s’ils en redisent exactement le texte.
    if !words.iter().map(|word| word.2.as_str()).eq(parts.iter().flat_map(|part| part.2.split_whitespace())) {
        words.clear();
    }
    let tx = db.transaction()?;
    let kept: Option<(Option<i64>, Option<i64>, Option<String>)> = tx
        .query_row("SELECT speaker, track, ask FROM meeting_segments WHERE meeting = ?1 AND idx = ?2", params![meeting, idx], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()?;
    let Some((speaker, track, ask)) = kept else { return Err(AppError::new("Ce passage n’existe plus.")) };
    // En deux temps, par des numéros négatifs : la clé (réunion, numéro) reste unique à chaque ligne modifiée.
    tx.execute("UPDATE meeting_segments SET idx = -(idx + ?3) - 1 WHERE meeting = ?1 AND idx > ?2", params![meeting, idx, shift])?;
    tx.execute("UPDATE meeting_segments SET idx = -idx - 1 WHERE meeting = ?1 AND idx < 0", params![meeting])?;
    tx.execute("DELETE FROM meeting_segments WHERE meeting = ?1 AND idx = ?2", params![meeting, idx])?;
    tx.execute("DELETE FROM meeting_search WHERE meeting = ?1 AND kind = 'segment' AND ref = ?2", params![meeting, idx])?;
    tx.execute(
        "UPDATE meeting_search SET ref = ref + ?3 WHERE meeting = ?1 AND kind = 'segment' AND ref > ?2",
        params![meeting, idx, shift],
    )?;
    for (i, (start, end, text)) in parts.iter().enumerate() {
        let at = idx + i as i64;
        tx.execute(
            "INSERT INTO meeting_segments (meeting, idx, start_ms, end_ms, text, speaker, track, ask) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![meeting, at, *start as i64, *end as i64, text, speaker, track, ask.as_ref().filter(|_| i == 0)],
        )?;
        tx.execute("INSERT INTO meeting_search (meeting, kind, ref, text) VALUES (?1, 'segment', ?2, ?3)", params![meeting, at, text])?;
        let taken = text.split_whitespace().count().min(words.len());
        set_segment_words(&tx, meeting, at, &words.drain(..taken).collect::<Vec<_>>())?;
    }
    tx.commit()?;
    Ok(())
}

pub struct Speaker {
    pub speaker: i64,
    pub name: Option<String>,
    pub voice: Option<String>,
    pub embedding: Vec<f32>,
    pub speech_ms: u64,
}

/// Remplace les locuteurs d’une réunion et le locuteur de chaque segment (une diarisation, ou sa reprise).
/// `finished` : la séparation est complète ; pendant l’enregistrement, les passes en direct laissent `diarized` à 0.
pub fn replace_speakers(db: &mut Connection, meeting: &str, speakers: &[Speaker], assignments: &[(i64, Option<i64>)], finished: bool) -> AppResult<()> {
    let tx = db.transaction()?;
    // Le locuteur réservé d’Alfred (AP-13) reste : la séparation ne le connaît pas.
    tx.execute("DELETE FROM meeting_speakers WHERE meeting = ?1 AND speaker >= 0", params![meeting])?;
    for speaker in speakers {
        tx.execute(
            "INSERT INTO meeting_speakers (meeting, speaker, name, voice, embedding, speech_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![meeting, speaker.speaker, speaker.name, speaker.voice, embedding_to_blob(&speaker.embedding), speaker.speech_ms as i64],
        )?;
    }
    for (idx, speaker) in assignments {
        tx.execute(
            "UPDATE meeting_segments SET speaker = ?3 WHERE meeting = ?1 AND idx = ?2 AND (speaker IS NULL OR speaker >= 0)",
            params![meeting, idx, speaker],
        )?;
    }
    if finished {
        tx.execute("UPDATE meetings SET diarized = 1 WHERE id = ?1", params![meeting])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn speakers(db: &Connection, meeting: &str) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT speaker, name, voice, speech_ms FROM meeting_speakers WHERE meeting = ?1 ORDER BY speaker",
    )?;
    let rows = statement
        .query_map(params![meeting], |row| {
            let speaker: i64 = row.get(0)?;
            let name: Option<String> = row.get(1)?;
            Ok(json!({
                "speaker": speaker,
                "name": name.clone().unwrap_or_else(|| format!("Locuteur {}", speaker + 1)),
                "named": name.is_some(),
                "voice": row.get::<_, Option<String>>(2)?,
                "speechMs": row.get::<_, i64>(3)?,
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Nom d’un locuteur et sa voix enregistrée.
pub type SpeakerName = (String, Option<String>);

/// Les locuteurs nommés d’une réunion : `(numéro, (nom, voix enregistrée))`.
pub fn speaker_names(db: &Connection, meeting: &str) -> AppResult<Vec<(i64, SpeakerName)>> {
    let mut statement = db.prepare("SELECT speaker, name, voice FROM meeting_speakers WHERE meeting = ?1 AND name IS NOT NULL AND speaker >= 0")?;
    let rows = statement
        .query_map(params![meeting], |row| Ok((row.get::<_, i64>(0)?, (row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?))))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Un locuteur nommé : `(nom, voix enregistrée, empreinte)`.
pub type NamedSpeaker = (String, Option<String>, Vec<f32>);

/// Les locuteurs nommés d’une réunion, avec leur empreinte. Une nouvelle séparation, qui renumérote, s’en sert pour
/// rendre chaque nom à sa voix.
pub fn named_speakers(db: &Connection, meeting: &str) -> AppResult<Vec<NamedSpeaker>> {
    let mut statement = db.prepare("SELECT name, voice, embedding FROM meeting_speakers WHERE meeting = ?1 AND name IS NOT NULL AND speaker >= 0 ORDER BY speaker")?;
    let rows = statement
        .query_map(params![meeting], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<Vec<u8>>>(2)?.map(|b| blob_to_embedding(&b)).unwrap_or_default()))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn speaker_embedding(db: &Connection, meeting: &str, speaker: i64) -> AppResult<Option<Vec<f32>>> {
    let blob: Option<Option<Vec<u8>>> = db
        .query_row(
            "SELECT embedding FROM meeting_speakers WHERE meeting = ?1 AND speaker = ?2",
            params![meeting, speaker],
            |row| row.get(0),
        )
        .optional()?;
    match blob {
        None => Err(AppError::new("Ce locuteur n’existe pas dans la réunion.")),
        Some(blob) => Ok(blob.map(|bytes| blob_to_embedding(&bytes)).filter(|e| !e.is_empty())),
    }
}

pub fn set_speaker(db: &Connection, meeting: &str, speaker: i64, name: Option<&str>, voice: Option<&str>) -> AppResult<()> {
    db.execute(
        "UPDATE meeting_speakers SET name = ?3, voice = ?4 WHERE meeting = ?1 AND speaker = ?2",
        params![meeting, speaker, name, voice],
    )?;
    Ok(())
}

pub fn set_summary(db: &Connection, meeting: &str, summary: &Value) -> AppResult<()> {
    let changed = db.execute("UPDATE meetings SET summary = ?2 WHERE id = ?1", params![meeting, summary.to_string()])?;
    if changed == 0 {
        return Err(not_found());
    }
    db.execute("DELETE FROM meeting_search WHERE meeting = ?1 AND kind = 'summary'", params![meeting])?;
    db.execute(
        "INSERT INTO meeting_search (meeting, kind, ref, text) VALUES (?1, 'summary', NULL, ?2)",
        params![meeting, summary_text(summary)],
    )?;
    Ok(())
}

/// Le texte d’un compte rendu, pour la recherche.
pub fn summary_text(summary: &Value) -> String {
    let mut parts = vec![summary["summary"].as_str().unwrap_or_default().to_string()];
    for decision in summary["decisions"].as_array().into_iter().flatten() {
        parts.push(decision.as_str().unwrap_or_default().to_string());
    }
    for action in summary["actions"].as_array().into_iter().flatten() {
        parts.push(format!(
            "{} {} {}",
            action["owner"].as_str().unwrap_or_default(),
            action["task"].as_str().unwrap_or_default(),
            action["due"].as_str().unwrap_or_default()
        ));
    }
    parts.join("\n")
}

/// La suite rangée avec la réunion, telle quelle ; `None` : la réunion n’existe pas.
pub(in crate::meetings) fn followup_text(db: &Connection, id: &str) -> AppResult<Option<Option<String>>> {
    Ok(db.query_row("SELECT followup FROM meetings WHERE id = ?1", params![id], |row| row.get(0)).optional()?)
}

pub(in crate::meetings) fn set_followup(db: &Connection, id: &str, followup: &str) -> AppResult<()> {
    db.execute("UPDATE meetings SET followup = ?2 WHERE id = ?1", params![id, followup])?;
    Ok(())
}

/// Le titre vient de l’utilisateur : l’analyse ne le remplace pas.
pub fn set_titled(db: &Connection, id: &str) -> AppResult<()> {
    db.execute("UPDATE meetings SET titled = 1 WHERE id = ?1", params![id])?;
    Ok(())
}

pub(in crate::meetings) fn titled(db: &Connection, id: &str) -> AppResult<bool> {
    Ok(db.query_row("SELECT titled FROM meetings WHERE id = ?1", params![id], |row| row.get(0))?)
}

pub(in crate::meetings) fn ids_with_followup(db: &Connection, like: &str) -> AppResult<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM meetings WHERE followup LIKE ?1 ORDER BY created_at")?;
    let ids = statement.query_map(params![like], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// `[numéro, début, locuteur]` de chaque passage, sans les textes.
pub(in crate::meetings) fn passages(db: &Connection, id: &str) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare("SELECT idx, start_ms, speaker FROM meeting_segments WHERE meeting = ?1 ORDER BY idx")?;
    let passages = statement
        .query_map([id], |row| Ok(json!([row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, Option<i64>>(2)?])))?
        .collect::<Result<Vec<Value>, _>>()?;
    Ok(passages)
}

fn meeting_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let summary: Option<String> = row.get(10)?;
    Ok(json!({
        "id": row.get::<_, String>(0)?, "title": row.get::<_, String>(1)?, "createdAt": row.get::<_, String>(2)?,
        "source": row.get::<_, String>(3)?, "status": row.get::<_, String>(4)?, "error": row.get::<_, Option<String>>(5)?,
        "notice": row.get::<_, Option<String>>(6)?.map(|notice| crate::kernel::i18n::translate(&notice)), "durationMs": row.get::<_, i64>(7)?,
        "language": row.get::<_, String>(8)?, "diarized": row.get::<_, bool>(9)?,
        "summary": summary.and_then(|text| serde_json::from_str::<Value>(&text).ok()),
        "segments": row.get::<_, i64>(11)?, "speakers": row.get::<_, i64>(12)?,
        "participants": row.get::<_, Option<i64>>(13)?,
        "people": people_of(row.get::<_, Option<String>>(14)?),
        "kind": row.get::<_, String>(15)?, "audioUntil": row.get::<_, Option<String>>(16)?,
    }))
}

const SELECT: &str = "SELECT id, title, created_at, source, status, error, notice, duration_ms, language, diarized, summary,
    (SELECT COUNT(*) FROM meeting_segments s WHERE s.meeting = m.id),
    (SELECT COUNT(*) FROM meeting_speakers p WHERE p.meeting = m.id), participants, people, kind, audio_until FROM meetings m";

pub fn list(db: &Connection) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(&format!("{SELECT} ORDER BY created_at DESC, rowid DESC"))?;
    let rows = statement.query_map([], meeting_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get(db: &Connection, id: &str) -> AppResult<Value> {
    db.query_row(&format!("{SELECT} WHERE id = ?1"), params![id], meeting_row).optional()?.ok_or_else(not_found)
}

pub fn delete(db: &Connection, id: &str) -> AppResult<()> {
    crate::meetings::identity::erase(db, |tx| {
        for table in ["meeting_segments", "meeting_speakers", "meeting_search"] {
            tx.execute(&format!("DELETE FROM {table} WHERE meeting = ?1"), params![id])?;
        }
        crate::meetings::adapters::identity_store::delete(tx, id)?;
        tx.execute("DELETE FROM meetings WHERE id = ?1", params![id])?;
        Ok(())
    })
}

/// Recherche plein texte dans les titres, transcriptions et comptes rendus. Rend les passages trouvés, réunion par
/// réunion, avec l’instant du segment.
pub fn search(db: &Connection, text: &str, limit: usize) -> AppResult<Vec<Value>> {
    let query = crate::functions::api::free_text_query(text, true);
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = db.prepare(
        "SELECT f.meeting, m.title, f.kind, f.ref, snippet(meeting_search, 3, '[', ']', '…', 12), m.created_at,
                (SELECT start_ms FROM meeting_segments s WHERE s.meeting = f.meeting AND s.idx = f.ref)
         FROM meeting_search f JOIN meetings m ON m.id = f.meeting
         WHERE meeting_search MATCH ?1 ORDER BY bm25(meeting_search) LIMIT ?2",
    )?;
    let rows = statement
        .query_map(params![query, limit as i64], |row| {
            Ok(json!({
                "meeting": row.get::<_, String>(0)?, "title": row.get::<_, String>(1)?, "kind": row.get::<_, String>(2)?,
                "segment": row.get::<_, Option<i64>>(3)?, "snippet": row.get::<_, String>(4)?,
                "createdAt": row.get::<_, String>(5)?, "startMs": row.get::<_, Option<i64>>(6)?,
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---------------------------------------------------------------------------------------------------------------
// Voix nommées
// ---------------------------------------------------------------------------------------------------------------

pub fn voices(db: &Connection) -> AppResult<Vec<Voice>> {
    let mut statement = db.prepare("SELECT id, name, embedding, samples, source_meeting, source_speaker FROM meeting_voices ORDER BY name")?;
    let rows = statement
        .query_map([], |row| {
            Ok(Voice {
                id: row.get(0)?,
                name: row.get(1)?,
                embedding: blob_to_embedding(&row.get::<_, Vec<u8>>(2)?),
                samples: row.get(3)?,
                source_meeting: row.get(4)?,
                source_speaker: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn save_voice(db: &Connection, voice: &Voice) -> AppResult<()> {
    db.execute(
        "INSERT INTO meeting_voices (id, name, embedding, samples, updated_at, source_meeting, source_speaker)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, embedding = excluded.embedding,
           samples = excluded.samples, updated_at = excluded.updated_at, source_meeting = excluded.source_meeting,
           source_speaker = excluded.source_speaker",
        params![
            voice.id,
            voice.name,
            embedding_to_blob(&voice.embedding),
            voice.samples,
            crate::kernel::app_db::now(),
            voice.source_meeting,
            voice.source_speaker
        ],
    )?;
    Ok(())
}

/// Les voix connues pour la page : `id`, `name`, `samples`, `updatedAt`, `sourceMeeting`, `sourceTitle` (titre de la
/// réunion d’où vient l’empreinte, `null` si elle est supprimée ou inconnue).
pub fn voice_list(db: &Connection) -> AppResult<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT v.id, v.name, v.samples, v.updated_at, v.source_meeting, m.title FROM meeting_voices v
         LEFT JOIN meetings m ON m.id = v.source_meeting ORDER BY v.name COLLATE NOCASE",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "samples": row.get::<_, i64>(2)?,
                "updatedAt": row.get::<_, String>(3)?,
                "sourceMeeting": row.get::<_, Option<String>>(4)?,
                "sourceTitle": row.get::<_, Option<String>>(5)?,
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Renomme une voix et les locuteurs qui la portent, dans toutes les réunions.
pub fn rename_voice(db: &Connection, voice: &str, name: &str) -> AppResult<()> {
    db.execute("UPDATE meeting_voices SET name = ?2 WHERE id = ?1", params![voice, name])?;
    db.execute("UPDATE meeting_speakers SET name = ?2 WHERE voice = ?1", params![voice, name])?;
    db.execute("UPDATE meeting_marks SET name = ?2 WHERE voice = ?1 AND name IS NOT NULL", params![voice, name])?;
    Ok(())
}

/// Oublie une voix : elle n’est plus reconnue, et les locuteurs qui la portaient gardent leur nom sans lien. Ses empreintes
/// partent aussi des réunions passées.
pub fn forget_voice(db: &Connection, id: &str) -> AppResult<()> {
    let name: Option<String> = db.query_row("SELECT name FROM meeting_voices WHERE id = ?1", params![id], |row| row.get(0)).optional()?;
    crate::meetings::identity::erase(db, |tx| {
        crate::meetings::identity::forget_prints(tx, id, name.as_deref().unwrap_or_default())?;
        tx.execute("DELETE FROM meeting_voices WHERE id = ?1", params![id])?;
        tx.execute("UPDATE meeting_speakers SET voice = NULL WHERE voice = ?1", params![id])?;
        tx.execute("UPDATE meeting_marks SET voice = NULL, remember = 0 WHERE voice = ?1", params![id])?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        crate::entry::assembly::migrate(&db).unwrap();
        db
    }

    /// Une base d’avant : les voix gagnent leur source, inconnue, et gardent leur empreinte.
    #[test]
    fn older_voices_get_an_unknown_source() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE meeting_voices (id TEXT PRIMARY KEY, name TEXT NOT NULL, embedding BLOB NOT NULL, samples INTEGER NOT NULL, updated_at TEXT NOT NULL);",
        )
        .unwrap();
        db.execute("INSERT INTO meeting_voices VALUES ('v1', 'Marie', ?1, 3, '2026-12-01')", params![embedding_to_blob(&[1.0, 0.0])]).unwrap();
        migrate(&db).unwrap();
        migrate(&db).unwrap();
        let voices = voices(&db).unwrap();
        assert_eq!((voices[0].embedding.as_slice(), voices[0].samples), (&[1.0f32, 0.0][..], 3));
        assert_eq!((voices[0].source_meeting.as_deref(), voices[0].source_speaker), (None, None));
    }

    #[test]
    fn a_meeting_keeps_its_segments_speakers_and_summary_and_is_searchable() {
        let mut db = db();
        create(&db, &NewMeeting { id: "r1", title: "Point budget", source: "record", status: "recording", language: "fr", model: "large-v3-turbo" }).unwrap();
        add_segment(&db, "r1", 0, 4_000, "Bonjour à tous, on commence par le budget.").unwrap();
        add_segment(&db, "r1", 4_000, 9_000, "Le prévisionnel est validé pour l’année prochaine.").unwrap();
        replace_speakers(
            &mut db,
            "r1",
            &[Speaker { speaker: 0, name: None, voice: None, embedding: vec![1.0, 0.0], speech_ms: 4_000 }],
            &[(0, Some(0)), (1, Some(0))],
            true,
        )
        .unwrap();
        set_summary(&db, "r1", &json!({ "summary": "Réunion sur le budget.", "decisions": ["Valider le prévisionnel"], "actions": [{ "owner": "Marie", "task": "Envoyer le tableau", "due": "vendredi" }] })).unwrap();
        let meeting = get(&db, "r1").unwrap();
        assert_eq!((meeting["segments"].as_i64(), meeting["speakers"].as_i64()), (Some(2), Some(1)));
        assert!(meeting["diarized"].as_bool().unwrap());
        assert_eq!(speakers(&db, "r1").unwrap()[0]["name"], "Locuteur 1");
        let found = search(&db, "previsionnel", 10).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().any(|hit| hit["kind"] == "segment" && hit["startMs"] == 4_000));
        assert!(found.iter().any(|hit| hit["kind"] == "summary"));
        assert_eq!(search(&db, "Marie", 10).unwrap().len(), 1);
        rename(&db, "r1", "Comité budget").unwrap();
        assert_eq!(search(&db, "comité", 10).unwrap()[0]["kind"], "title");
        delete(&db, "r1").unwrap();
        assert!(search(&db, "budget", 10).unwrap().is_empty());
        assert!(get(&db, "r1").is_err());
    }

    #[test]
    fn a_split_segment_keeps_numbers_unique_ordered_and_searchable() {
        let mut db = db();
        create(&db, &NewMeeting { id: "r1", title: "Point", source: "record", status: "ready", language: "fr", model: "large-v3-turbo" }).unwrap();
        add_segment(&db, "r1", 0, 4_000, "Bonjour.").unwrap();
        add_segment(&db, "r1", 4_000, 20_000, "Un long passage à deux voix.").unwrap();
        add_segment(&db, "r1", 20_000, 26_000, "La conclusion budgétaire.").unwrap();
        let parts = vec![(4_000, 9_000, "Première voix.".to_string()), (9_000, 14_000, "Réponse courte.".to_string()), (14_000, 20_000, "Suite.".to_string())];
        split_segment(&mut db, "r1", 1, &parts).unwrap();
        let rows = segments(&db, "r1").unwrap();
        let summary: Vec<(i64, i64, &str)> = rows.iter().map(|r| (r["idx"].as_i64().unwrap(), r["startMs"].as_i64().unwrap(), r["text"].as_str().unwrap())).collect();
        assert_eq!(
            summary,
            vec![(0, 0, "Bonjour."), (1, 4_000, "Première voix."), (2, 9_000, "Réponse courte."), (3, 14_000, "Suite."), (4, 20_000, "La conclusion budgétaire.")]
        );
        // La recherche suit les nouveaux numéros, et l’ancien texte n’est plus trouvé.
        assert_eq!(search(&db, "budgetaire", 10).unwrap()[0]["startMs"], 20_000);
        assert_eq!(search(&db, "courte", 10).unwrap()[0]["segment"], 2);
        assert!(search(&db, "long passage", 10).unwrap().is_empty());
        assert!(split_segment(&mut db, "r1", 9, &parts).is_err());
    }
}
