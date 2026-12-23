//! Qui parle : ce que l’utilisateur dit des voix d’une réunion, et ce que la séparation des voix en fait.
//!
//! La séparation recommence toutes les 15 s pendant l’écoute, puis renumérote tout à la fin. Ce que l’utilisateur a dit
//! ne doit pas s’y perdre. Il est donc gardé avec **le moment dont il parle**, pas avec un numéro : une marque
//! (`meeting_marks`). Chaque passe la relit ([`Said::read`]) et l’applique.
//!
//! - **Une voix** ([`Kind::Voice`]) : « celui qui parle à 12:03, c’est Paul ». Le nom peut arriver avant que la voix soit
//!   séparée : il s’applique quand elle l’est.
//! - **Un passage** ([`Kind::Passage`]) : « cette phrase est de Claire ». Seul ce passage change.
//! - **Une même personne** ([`Kind::Same`]) : « Locuteur 2 et Locuteur 4, c’est la même ». Sans nom, elles restent jointes.
//! - **Un refus** ([`Kind::Not`]) : « ce n’est pas Paul ». La voix enregistrée n’est plus proposée à ce moment.
//!
//! **Un nom, une personne** : deux voix du même nom ne font qu’un locuteur, qui garde le plus petit des deux numéros.
//!
//! **Les empreintes** servent pendant la réunion. À la fin du traitement elles s’effacent ([`drop_prints`]) ; il ne reste
//! que les voix que l’utilisateur a accepté de garder (`meeting_voices`). Une nouvelle séparation rend alors les noms par
//! les moments où chacun parle ([`heirs_by_time`]) : le son n’a pas changé. Celles des réunions d’avant s’effacent une fois
//! ([`erase_old_prints`]). Leurs octets quittent le fichier de la base au démarrage suivant ([`super::scrub`]).

use rusqlite::{params, Connection, OptionalExtension};

use super::providers::{Diarization, Turn};
use super::scrub;
use super::store::{self, Span};
use crate::error::{AppError, AppResult};

/// Les locuteurs créés pour un passage corrigé, quand la personne n’a pas d’autre voix dans la réunion. Loin des numéros
/// de la séparation.
pub const ADDED: i64 = 1_000;
/// Part d’un passage qu’une marque doit couvrir pour le changer.
const COVERS: f64 = 0.5;
/// Part de la parole d’un locuteur que doit couvrir une personne déjà nommée pour lui donner son nom.
const SAME_MOMENTS: f64 = 0.5;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Voice,
    Passage,
    /// Les voix de deux moments n’en font qu’une ; `name` est la clé du groupe, pas un nom.
    Same,
    Not,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::Voice => "voice",
            Kind::Passage => "passage",
            Kind::Same => "same",
            Kind::Not => "not",
        }
    }

    fn from_id(id: &str) -> Self {
        match id {
            "passage" => Kind::Passage,
            "same" => Kind::Same,
            "not" => Kind::Not,
            _ => Kind::Voice,
        }
    }
}

/// Un moment de la réunion, sur une piste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub start: u64,
    pub end: u64,
    pub track: Option<usize>,
}

impl Moment {
    /// Millisecondes en commun avec `start`–`end`, sur la même piste (piste inconnue : toutes).
    fn shared(&self, start: u64, end: u64, track: Option<usize>) -> u64 {
        let apart = matches!((self.track, track), (Some(a), Some(b)) if a != b);
        if apart { 0 } else { self.end.min(end).saturating_sub(self.start.max(start)) }
    }
}

impl From<&Span> for Moment {
    fn from(span: &Span) -> Self {
        Moment { start: span.start, end: span.end, track: span.track }
    }
}

/// Ce que l’utilisateur a dit d’un moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: i64,
    pub kind: Kind,
    pub at: Moment,
    pub name: Option<String>,
    /// Voix enregistrée : celle du nom, ou celle qui est refusée ([`Kind::Not`]).
    pub voice: Option<String>,
    /// L’utilisateur accepte de garder cette voix ; elle le sera dès qu’elle est séparée.
    pub remember: bool,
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

fn remove_mark(db: &Connection, id: i64) -> AppResult<()> {
    db.execute("DELETE FROM meeting_marks WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn delete(db: &Connection, meeting: &str) -> AppResult<()> {
    db.execute("DELETE FROM meeting_marks WHERE meeting = ?1", params![meeting])?;
    Ok(())
}

/// Le locuteur qui parle le plus pendant ce moment, d’après les passages écrits.
pub fn speaker_at(spans: &[(Span, Option<i64>)], at: Moment) -> Option<i64> {
    let mut shared: Vec<(i64, u64)> = Vec::new();
    for (span, speaker) in spans {
        let (Some(speaker), time) = (speaker, at.shared(span.start, span.end, span.track)) else { continue };
        if time > 0 {
            match shared.iter_mut().find(|(known, _)| known == speaker) {
                Some((_, total)) => *total += time,
                None => shared.push((*speaker, time)),
            }
        }
    }
    shared.into_iter().max_by_key(|(speaker, time)| (*time, std::cmp::Reverse(*speaker))).map(|(speaker, _)| speaker)
}

/// Les passages d’une réunion et leur locuteur, sans ceux d’Alfred.
pub fn spoken(db: &Connection, meeting: &str) -> AppResult<Vec<(Span, Option<i64>)>> {
    let speakers: std::collections::HashMap<i64, i64> = {
        let mut statement = db.prepare("SELECT idx, speaker FROM meeting_segments WHERE meeting = ?1 AND speaker >= 0")?;
        let rows = statement.query_map(params![meeting], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
        rows
    };
    Ok(store::segment_spans(db, meeting)?.into_iter().map(|span| { let speaker = speakers.get(&span.idx).copied(); (span, speaker) }).collect())
}

/// Le plus long passage d’un locuteur : le moment qui le désigne le plus sûrement.
pub fn longest(spans: &[(Span, Option<i64>)], speaker: i64) -> Option<Moment> {
    spans.iter().filter(|(_, known)| *known == Some(speaker)).max_by_key(|(span, _)| span.end.saturating_sub(span.start)).map(|(span, _)| span.into())
}

// ---------------------------------------------------------------------------------------------------------------
// Pendant une passe de la séparation
// ---------------------------------------------------------------------------------------------------------------

/// Nom d’un locuteur et sa voix enregistrée.
pub type Name = store::SpeakerName;

/// Ce que l’utilisateur a dit, placé sur les locuteurs d’une séparation.
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    /// Par locuteur : le nom donné, et la marque qui demande de garder sa voix.
    pub names: std::collections::HashMap<usize, (Name, Option<i64>)>,
    /// `(locuteur, groupe)` : les voix que l’utilisateur a jointes.
    pub groups: Vec<(usize, String)>,
    /// `(locuteur, voix enregistrée)` refusés.
    pub refused: Vec<(usize, String)>,
    /// `(numéro du passage, nom)`.
    pub passages: Vec<(i64, Name)>,
}

impl Said {
    /// Un nom sans voix séparée va aux passages de son moment, jusqu’à ce que cette voix arrive : il se voit tout de suite
    /// et ne se perd pas.
    pub fn read(marks: &[Mark], diarization: &Diarization, spans: &[Span]) -> Self {
        let mut said = Said::default();
        for mark in marks {
            let speaker = || {
                let mut shared: Vec<(usize, f64)> = Vec::new();
                for turn in diarization.turns_on(mark.at.track) {
                    let time = (turn.end.min(mark.at.end as f64 / 1000.0) - turn.start.max(mark.at.start as f64 / 1000.0)).max(0.0);
                    if time > 0.0 {
                        match shared.iter_mut().find(|(known, _)| *known == turn.speaker) {
                            Some((_, total)) => *total += time,
                            None => shared.push((turn.speaker, time)),
                        }
                    }
                }
                shared.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map(|(speaker, _)| speaker)
            };
            let named = mark.name.clone().map(|name| (name, mark.voice.clone()));
            match (mark.kind, named) {
                (Kind::Not, _) => said.refused.extend(speaker().zip(mark.voice.clone())),
                (Kind::Same, Some((group, _))) => said.groups.extend(speaker().map(|speaker| (speaker, group))),
                (Kind::Voice, Some(name)) => match speaker() {
                    // La dernière chose dite l’emporte.
                    Some(speaker) => {
                        said.names.insert(speaker, (name, mark.remember.then_some(mark.id)));
                    }
                    None => said.passages.extend(covered(spans, mark.at).map(|idx| (idx, name.clone()))),
                },
                (Kind::Passage, Some(name)) => said.passages.extend(covered(spans, mark.at).map(|idx| (idx, name.clone()))),
                (_, None) => {}
            }
        }
        said
    }
}

/// Les passages couverts au moins à moitié par ce moment.
fn covered(spans: &[Span], at: Moment) -> impl Iterator<Item = i64> + '_ {
    spans.iter().filter(move |span| covers(span, at)).map(|span| span.idx)
}

fn covers(span: &Span, at: Moment) -> bool {
    let shared = at.shared(span.start, span.end, span.track) as f64;
    shared > 0.0 && shared >= COVERS * span.end.saturating_sub(span.start) as f64
}

/// Les noms rendus par les moments où chacun parle : pour une séparation refaite sans les empreintes d’avant.
///
/// `before` : les passages et leur ancien locuteur. `names` : les anciens locuteurs nommés. Un pour un, les plus présents
/// d’abord. Un second locuteur ne prend un nom déjà donné que si `same` dit que c’est la même voix.
pub fn heirs_by_time(before: &[(Span, Option<i64>)], names: &[(i64, Name)], turns: &[Vec<Turn>; 3], count: usize, same: &dyn Fn(usize, usize) -> bool) -> Vec<Option<Name>> {
    let mut shared = vec![vec![0.0f64; names.len()]; count];
    let mut total = vec![0.0f64; count];
    for (span, speaker) in before {
        let named = speaker.and_then(|speaker| names.iter().position(|(known, _)| *known == speaker));
        for turn in &turns[span.track.map_or(0, |track| track + 1)] {
            let time = turn.end.min(span.end as f64 / 1000.0) - turn.start.max(span.start as f64 / 1000.0);
            if time > 0.0 && turn.speaker < count {
                total[turn.speaker] += time;
                if let Some(named) = named {
                    shared[turn.speaker][named] += time;
                }
            }
        }
    }
    let mut pairs: Vec<(f64, usize, usize)> = (0..count)
        .flat_map(|s| (0..names.len()).map(move |n| (s, n)))
        .map(|(s, n)| (shared[s][n], s, n))
        .filter(|(time, s, _)| *time > 0.0 && *time >= SAME_MOMENTS * total[*s])
        .collect();
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Option<Name>> = vec![None; count];
    let mut owner: Vec<Option<usize>> = vec![None; names.len()];
    for (_, s, n) in pairs {
        if out[s].is_none() && owner[n].is_none_or(|first| same(first, s)) {
            owner[n].get_or_insert(s);
            out[s] = Some(names[n].1.clone());
        }
    }
    out
}

/// Les locuteurs nommés dont l’empreinte est effacée ou n’a jamais existé.
pub fn without_print(db: &Connection, meeting: &str) -> AppResult<Vec<(i64, Name)>> {
    Ok(rows(db, meeting)?.into_iter().filter(|row| row.embedding.as_ref().is_none_or(Vec::is_empty)).filter_map(|row| Some((row.speaker, (row.name?, row.voice)))).collect())
}

/// Les noms d’une passe : ceux qu’elle reprend (`kept`), corrigés par ce que l’utilisateur a dit. Un nom repris ailleurs que
/// sur la voix désignée ne reste que si `same` dit que c’est la même voix.
pub fn settle(kept: &mut [Option<Name>], said: &Said, same: &dyn Fn(usize, usize) -> bool) {
    for s in 0..kept.len() {
        if let Some((name, _)) = said.names.get(&s) {
            kept[s] = Some(name.clone());
            continue;
        }
        let Some((name, _)) = &kept[s] else { continue };
        let mut told = said.names.iter().filter(|(_, ((other, _), _))| other.to_lowercase() == name.to_lowercase()).peekable();
        if told.peek().is_some() && !told.any(|(other, _)| same(*other, s)) {
            kept[s] = None;
        }
    }
}

/// Un nom, une personne : par locuteur, celui qui parle en son nom. Les voix que l’utilisateur a jointes aussi. Le plus
/// petit numéro l’emporte, pour qu’il ne change pas d’une passe à l’autre.
pub fn fold(names: &[Option<Name>], groups: &[(usize, String)]) -> Vec<usize> {
    let key = |s: usize| names[s].as_ref().map(|(name, _)| name.trim().to_lowercase());
    let joined = |a: usize, b: usize| {
        let named = key(a).is_some() && key(a) == key(b);
        named || groups.iter().any(|(s, group)| *s == a && groups.iter().any(|(other, same)| *other == b && same == group))
    };
    let mut person: Vec<usize> = (0..names.len()).collect();
    for b in 0..names.len() {
        for a in (0..b).filter(|&a| joined(a, b)) {
            let (low, high) = (person[a].min(person[b]), person[a].max(person[b]));
            person.iter_mut().filter(|s| **s == high).for_each(|s| *s = low);
        }
    }
    person
}

// ---------------------------------------------------------------------------------------------------------------
// Ce que l’utilisateur dit
// ---------------------------------------------------------------------------------------------------------------

/// Les noms, les locuteurs et les marques d’une réunion avant un changement : « Annuler » les rend.
pub struct Before {
    meeting: String,
    marks: Vec<Mark>,
    speakers: Vec<Row>,
    /// Les passages dont le locuteur va changer.
    passages: Vec<(i64, Option<i64>)>,
}

struct Row {
    speaker: i64,
    name: Option<String>,
    voice: Option<String>,
    embedding: Option<Vec<u8>>,
    speech_ms: i64,
}

fn rows(db: &Connection, meeting: &str) -> AppResult<Vec<Row>> {
    let mut statement = db.prepare("SELECT speaker, name, voice, embedding, speech_ms FROM meeting_speakers WHERE meeting = ?1 AND speaker >= 0 ORDER BY speaker")?;
    let rows = statement
        .query_map(params![meeting], |row| Ok(Row { speaker: row.get(0)?, name: row.get(1)?, voice: row.get(2)?, embedding: row.get(3)?, speech_ms: row.get(4)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

impl Before {
    pub fn read(db: &Connection, meeting: &str) -> AppResult<Self> {
        let passages = spoken(db, meeting)?.into_iter().map(|(span, speaker)| (span.idx, speaker)).collect();
        Ok(Self { meeting: meeting.to_string(), marks: marks(db, meeting)?, speakers: rows(db, meeting)?, passages })
    }

    pub fn meeting(&self) -> &str {
        &self.meeting
    }

    /// Rend l’état d’avant. Les passages arrivés depuis gardent leur locuteur jusqu’à la passe suivante.
    pub fn restore(self, db: &mut Connection) -> AppResult<()> {
        let meeting = self.meeting.as_str();
        let tx = db.transaction()?;
        delete(&tx, meeting)?;
        for mark in &self.marks {
            add_mark(&tx, meeting, mark.kind, mark.at, mark.name.as_deref(), mark.voice.as_deref(), mark.remember)?;
        }
        tx.execute("DELETE FROM meeting_speakers WHERE meeting = ?1 AND speaker >= 0", params![meeting])?;
        for row in &self.speakers {
            tx.execute(
                "INSERT INTO meeting_speakers (meeting, speaker, name, voice, embedding, speech_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![meeting, row.speaker, row.name, row.voice, row.embedding, row.speech_ms],
            )?;
        }
        for (idx, speaker) in &self.passages {
            tx.execute("UPDATE meeting_segments SET speaker = ?3 WHERE meeting = ?1 AND idx = ?2", params![meeting, idx, speaker])?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// Ce qu’un nom a changé.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    /// Le locuteur qui porte le nom ; `None` : la voix n’est pas encore séparée, le nom attend.
    pub speaker: Option<i64>,
    /// Une autre voix portait ce nom : elles ne font plus qu’une.
    pub merged: bool,
}

/// Donne `name` à la voix `speaker`. `voice` : sa voix enregistrée, si l’utilisateur l’a gardée.
pub fn name_voice(db: &Connection, meeting: &str, speaker: i64, name: &str, voice: Option<&str>) -> AppResult<Named> {
    let spans = spoken(db, meeting)?;
    let mut anchored = false;
    for mark in marks(db, meeting)? {
        // Ce qui a été dit de cette voix ne vaut plus.
        if matches!(mark.kind, Kind::Voice | Kind::Not) && speaker_at(&spans, mark.at) == Some(speaker) {
            if mark.kind == Kind::Voice {
                db.execute("UPDATE meeting_marks SET name = ?2, voice = ?3, remember = 0 WHERE id = ?1", params![mark.id, name, voice])?;
                anchored = true;
            } else if voice.is_some() && mark.voice.as_deref() == voice {
                remove_mark(db, mark.id)?;
            }
        }
    }
    if let (false, Some(at)) = (anchored, longest(&spans, speaker)) {
        add_mark(db, meeting, Kind::Voice, at, Some(name), voice, false)?;
    }
    store::set_speaker(db, meeting, speaker, Some(name), voice)?;
    let same: Vec<i64> = rows(db, meeting)?
        .iter()
        .filter(|row| row.speaker != speaker && row.name.as_ref().is_some_and(|known| known.trim().to_lowercase() == name.trim().to_lowercase()))
        .map(|row| row.speaker)
        .collect();
    // Le nom s’écrit comme il vient d’être dit, aux passes suivantes aussi.
    for mark in marks(db, meeting)?.into_iter().filter(|mark| mark.kind == Kind::Voice && mark.name.as_ref().is_some_and(|known| known.trim().to_lowercase() == name.trim().to_lowercase())) {
        db.execute("UPDATE meeting_marks SET name = ?2 WHERE id = ?1", params![mark.id, name])?;
    }
    let kept = same.iter().copied().chain([speaker]).min().unwrap_or(speaker);
    for other in same.iter().copied().chain([speaker]).filter(|other| *other != kept) {
        absorb(db, meeting, other, kept)?;
    }
    // Le nom et la voix sont ceux qui viennent d’être dits.
    let known: Option<String> = rows(db, meeting)?.into_iter().find(|row| row.speaker == kept).and_then(|row| row.voice);
    store::set_speaker(db, meeting, kept, Some(name), voice.or(known.as_deref()))?;
    Ok(Named { speaker: Some(kept), merged: !same.is_empty() })
}

/// Les voix `a` et `b` sont la même personne. Rend le locuteur qui reste. Un nom porté par l’une vaut pour les deux ; deux
/// noms : celui de `b`.
pub fn join(db: &Connection, meeting: &str, a: i64, b: i64) -> AppResult<i64> {
    let named = |speaker: i64| -> AppResult<Option<Name>> {
        let row = rows(db, meeting)?.into_iter().find(|row| row.speaker == speaker).ok_or_else(|| AppError::new("Ce locuteur n’existe pas dans la réunion."))?;
        Ok(row.name.map(|name| (name, row.voice)))
    };
    let (first, second) = (named(a)?, named(b)?);
    if a == b {
        return Ok(a);
    }
    let kept = a.min(b);
    let spans = spoken(db, meeting)?;
    let group = format!("{}-{a}-{b}", marks(db, meeting)?.last().map_or(0, |mark| mark.id));
    for at in [longest(&spans, a), longest(&spans, b)].into_iter().flatten() {
        add_mark(db, meeting, Kind::Same, at, Some(&group), None, false)?;
    }
    absorb(db, meeting, a.max(b), kept)?;
    if let Some((name, voice)) = second.or(first) {
        name_voice(db, meeting, kept, &name, voice.as_deref())?;
    }
    Ok(kept)
}

/// `other` était la même personne que `kept` : ses passages et son temps de parole lui reviennent.
fn absorb(db: &Connection, meeting: &str, other: i64, kept: i64) -> AppResult<()> {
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

/// Retire le nom de la voix `speaker`. Une voix enregistrée qu’Alfred avait reconnue est refusée : elle ne revient pas.
pub fn unname_voice(db: &Connection, meeting: &str, speaker: i64) -> AppResult<()> {
    let spans = spoken(db, meeting)?;
    for mark in marks(db, meeting)? {
        if mark.kind == Kind::Voice && speaker_at(&spans, mark.at) == Some(speaker) {
            remove_mark(db, mark.id)?;
        }
    }
    let voice = rows(db, meeting)?.into_iter().find(|row| row.speaker == speaker).and_then(|row| row.voice);
    if let (Some(voice), Some(at)) = (voice, longest(&spans, speaker)) {
        add_mark(db, meeting, Kind::Not, at, None, Some(&voice), false)?;
    }
    store::set_speaker(db, meeting, speaker, None, None)
}

/// Donne `name` à la voix qui parle à ce moment. Pas encore séparée : le nom attend, et s’appliquera à elle.
pub fn name_moment(db: &Connection, meeting: &str, at: Moment, name: &str, voice: Option<&str>, remember: bool) -> AppResult<Named> {
    if let Some(speaker) = speaker_at(&spoken(db, meeting)?, at) {
        return name_voice(db, meeting, speaker, name, voice);
    }
    for mark in marks(db, meeting)?.into_iter().filter(|mark| mark.kind == Kind::Voice && mark.at == at) {
        remove_mark(db, mark.id)?;
    }
    add_mark(db, meeting, Kind::Voice, at, Some(name), voice, remember)?;
    // Le nom se voit tout de suite sur ses phrases ; la séparation dira ensuite toutes celles de cette voix.
    let spans = spoken(db, meeting)?;
    for (span, before) in spans.iter().filter(|(span, _)| covers(span, at)) {
        give(db, meeting, span, *before, speaker_named(db, meeting, name)?)?;
    }
    Ok(Named { speaker: None, merged: false })
}

/// La voix de ce moment sera gardée dès qu’elle est séparée des autres.
pub fn remember_moment(db: &Connection, meeting: &str, at: Moment, name: &str) -> AppResult<()> {
    let known = marks(db, meeting)?.into_iter().rev().find(|mark| mark.kind == Kind::Voice && mark.name.as_deref() == Some(name));
    match known {
        Some(mark) => db.execute("UPDATE meeting_marks SET remember = 1 WHERE id = ?1", params![mark.id]).map(|_| ())?,
        None => add_mark(db, meeting, Kind::Voice, at, Some(name), None, true).map(|_| ())?,
    }
    Ok(())
}

/// Ce seul passage est de `name`. Rend son locuteur.
pub fn name_passage(db: &Connection, meeting: &str, idx: i64, name: &str) -> AppResult<i64> {
    let spans = spoken(db, meeting)?;
    let (span, before) = spans.iter().find(|(span, _)| span.idx == idx).ok_or_else(|| AppError::new("Ce passage n’existe plus."))?;
    let at = Moment::from(span);
    for mark in marks(db, meeting)?.into_iter().filter(|mark| mark.kind == Kind::Passage && mark.at == at) {
        remove_mark(db, mark.id)?;
    }
    add_mark(db, meeting, Kind::Passage, at, Some(name), None, false)?;
    let speaker = speaker_named(db, meeting, name)?;
    give(db, meeting, span, *before, speaker)?;
    Ok(speaker)
}

/// Ce passage est de `speaker` : son temps de parole le suit.
fn give(db: &Connection, meeting: &str, span: &Span, before: Option<i64>, speaker: i64) -> AppResult<()> {
    let length = span.end.saturating_sub(span.start) as i64;
    db.execute("UPDATE meeting_segments SET speaker = ?3 WHERE meeting = ?1 AND idx = ?2", params![meeting, span.idx, speaker])?;
    db.execute("UPDATE meeting_speakers SET speech_ms = speech_ms + ?3 WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker, length])?;
    db.execute("UPDATE meeting_speakers SET speech_ms = MAX(0, speech_ms - ?3) WHERE meeting = ?1 AND speaker = ?2", params![meeting, before, length])?;
    Ok(())
}

/// Le locuteur qui porte ce nom, créé au besoin.
fn speaker_named(db: &Connection, meeting: &str, name: &str) -> AppResult<i64> {
    let rows = rows(db, meeting)?;
    if let Some(row) = rows.iter().find(|row| row.name.as_ref().is_some_and(|known| known.to_lowercase() == name.to_lowercase())) {
        return Ok(row.speaker);
    }
    let speaker = rows.iter().map(|row| row.speaker + 1).max().unwrap_or(0).max(ADDED);
    db.execute("INSERT INTO meeting_speakers (meeting, speaker, name, speech_ms) VALUES (?1, ?2, ?3, 0)", params![meeting, speaker, name])?;
    Ok(speaker)
}

// ---------------------------------------------------------------------------------------------------------------
// Empreintes
// ---------------------------------------------------------------------------------------------------------------

/// Une nouvelle réunion : ses empreintes s’effaceront à la fin du traitement.
pub fn will_drop_prints(db: &Connection, meeting: &str) -> AppResult<()> {
    db.execute("UPDATE meetings SET drops_prints = 1 WHERE id = ?1", params![meeting])?;
    Ok(())
}

/// Efface d’un bloc, et marque le fichier de la base à nettoyer ([`scrub`]) : tout est écrit, ou rien. `secure_delete` met
/// déjà des zéros sur la valeur effacée ; ses copies plus anciennes partent au démarrage suivant ([`scrub::at_start`]).
pub fn erase<T>(db: &Connection, work: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
    let secure = |on: bool| db.query_row(&format!("PRAGMA secure_delete = {}", if on { "ON" } else { "OFF" }), [], |_| Ok(()));
    let all = || {
        let tx = db.unchecked_transaction()?;
        let done = work(&tx)?;
        scrub::mark(&tx)?;
        tx.commit()?;
        Ok(done)
    };
    secure(true)?;
    let done = all();
    secure(false)?;
    done
}

/// Le traitement est fini : efface les empreintes de la réunion. Celles d’une réunion d’avant ne changent pas ici
/// ([`erase_old_prints`]).
pub fn drop_prints(db: &Connection, meeting: &str) -> AppResult<()> {
    // Aucune voix séparée : rien à effacer, et rien à nettoyer au démarrage.
    if rows(db, meeting)?.is_empty() {
        return Ok(());
    }
    erase(db, |tx| {
        tx.execute(
            "UPDATE meeting_speakers SET embedding = NULL WHERE meeting = ?1 AND embedding IS NOT NULL AND (SELECT drops_prints FROM meetings WHERE id = ?1) = 1",
            params![meeting],
        )?;
        Ok(())
    })
}

/// Les réunions d’avant gardaient l’empreinte de chacun sans le dire. Alexandre a demandé de les effacer (2026-12-23). Une
/// seule fois, d’un bloc : coupé au milieu, rien n’est fait et le démarrage suivant recommence. Les voix gardées exprès
/// (`meeting_voices`), les textes, les noms et le son ne changent pas. Une copie de la base remise en place les rapporte :
/// l’effacement repart alors avec elle. Rend le nombre d’empreintes effacées ; `None` : déjà fait, fichier compris. C’est
/// le nettoyage du fichier qui le dit fait ([`scrub::OLD_DONE`]).
pub fn erase_old_prints(db: &Connection) -> AppResult<Option<usize>> {
    if crate::app_db::get_setting(db, scrub::OLD_DONE)?.is_some() {
        return Ok(None);
    }
    let erased = erase(db, |tx| {
        let erased = tx.execute(
            "UPDATE meeting_speakers SET embedding = NULL WHERE embedding IS NOT NULL AND meeting IN (SELECT id FROM meetings WHERE drops_prints = 0)",
            [],
        )?;
        tx.execute("UPDATE meetings SET drops_prints = 1 WHERE drops_prints = 0", [])?;
        Ok(erased)
    })?;
    Ok(Some(erased))
}

/// « Oublier Paul » : ses empreintes partent aussi de toutes les réunions, reconnues par sa voix ou par son nom. Son nom
/// reste écrit. À appeler dans [`erase`].
pub fn forget_prints(db: &Connection, voice: &str, name: &str) -> AppResult<()> {
    let theirs: Vec<(String, i64)> = {
        let mut statement = db.prepare("SELECT meeting, speaker, voice, name FROM meeting_speakers WHERE embedding IS NOT NULL")?;
        let rows = statement
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, Option<String>>(2)?, row.get::<_, Option<String>>(3)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .filter(|(_, _, known, called)| known.as_deref() == Some(voice) || called.as_ref().is_some_and(|called| called.trim().to_lowercase() == name.trim().to_lowercase()))
            .map(|(meeting, speaker, ..)| (meeting, speaker))
            .collect()
    };
    for (meeting, speaker) in &theirs {
        db.execute("UPDATE meeting_speakers SET embedding = NULL WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker])?;
    }
    Ok(())
}

/// La voix demandée par cette marque est gardée.
pub fn kept_voice(db: &Connection, mark: i64, voice: &str) -> AppResult<()> {
    db.execute("UPDATE meeting_marks SET remember = 0, voice = ?2 WHERE id = ?1", params![mark, voice])?;
    Ok(())
}

/// Le nom d’un locuteur, s’il en a un.
pub fn name_of(db: &Connection, meeting: &str, speaker: i64) -> AppResult<Option<String>> {
    let name: Option<Option<String>> = db.query_row("SELECT name FROM meeting_speakers WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker], |row| row.get(0)).optional()?;
    name.ok_or_else(|| AppError::new("Ce locuteur n’existe pas dans la réunion."))
}
