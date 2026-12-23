//! La voix à nommer, et le nom qu’Alfred propose : ce que lit la question près de l’heure (`pill/voices.rs`).
//!
//! Une voix se désigne par un moment où elle parle, pas par un numéro : la séparation renumérote.
//!
//! Alfred propose un nom dans deux cas seulement. La voix ressemble à une voix gardée, sans être assez proche pour que la
//! réunion la reconnaisse seule. Ou quelqu’un vient d’appeler cette personne : « Paul, tu confirmes ? », puis elle répond.
//! Sinon la question n’a pas de nom : Alfred n’en invente pas.

use std::cmp::Reverse;
use std::sync::Arc;

use rusqlite::Connection;

use super::identity::{self, Kind, Moment};
use super::{alfred, changed, db, diarize, naming, replay, store, valid_id, EXPECTED_VOICE_MATCH, VOICE_MATCH};
use crate::error::{AppError, AppResult};
use crate::pill::consent::{close, plain};
use crate::state::AppState;

/// Parole d’une voix avant de demander qui c’est : assez pour la réécouter, trop pour un simple « oui ».
const ENOUGH_MS: i64 = 6_000;
/// Une voix gardée se propose jusqu’à cet écart sous le seuil où la réunion la reconnaît seule.
const NEAR: f32 = 0.1;
/// Et si elle devance la suivante d’autant.
const AHEAD: f32 = 0.05;
/// Silence, au plus, entre un appel et la réponse de la personne appelée.
const ANSWERS_WITHIN_MS: u64 = 3_000;
/// La réponse commence parfois sur la fin de l’appel.
const OVERLAP_MS: u64 = 1_000;

/// Le nom proposé.
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub name: String,
    /// Sa voix gardée.
    pub voice: Option<String>,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// Sa voix ressemble à la voix gardée.
    Sounds,
    /// Quelqu’un l’a appelée, juste avant qu’elle parle.
    Called { by: Option<String>, at: u64 },
    /// L’utilisateur l’a dit, et Alfred n’est pas sûr de l’avoir bien écrit.
    Said,
}

/// Une voix sans nom.
#[derive(Debug, Clone, PartialEq)]
pub struct Unknown {
    /// Son numéro, tel que l’écran le montre (à partir de 1).
    pub number: i64,
    pub at: Moment,
    pub guess: Option<Guess>,
    /// Les noms à rapprocher de ce que dira l’utilisateur.
    pub known: Vec<String>,
}

/// Un nom dit, rapproché des noms connus.
#[derive(Debug, Clone, PartialEq)]
pub enum Match {
    /// C’est lui, écrit comme on le connaît.
    Known(String),
    /// À une lettre près : à montrer avant de l’appliquer.
    Near(String),
    New,
}

pub fn matched(said: &str, known: &[String]) -> Match {
    let words = plain(said);
    let Some(first) = words.first() else { return Match::New };
    if let Some(same) = known.iter().find(|name| plain(name) == words) {
        return Match::Known(same.clone());
    }
    let only = |fits: &dyn Fn(&[String]) -> bool| {
        let mut found = known.iter().filter(|name| fits(&plain(name)));
        match (found.next(), found.next()) {
            (Some(name), None) => Some(name.clone()),
            _ => None,
        }
    };
    // « Paul » suffit pour Paul Meunier, s’il n’y a qu’un Paul.
    if words.len() == 1 {
        if let Some(name) = only(&|name| name.first() == Some(first)) {
            return Match::Known(name);
        }
    }
    let near = |name: &[String]| {
        let same_length = name.len() == words.len() || words.len() == 1;
        same_length && words.iter().zip(name).all(|(a, b)| close(a, b))
    };
    only(&near).map_or(Match::New, Match::Near)
}

/// Les noms connus ici : les voix gardées, puis les personnes déjà nommées dans la réunion.
fn known(db: &Connection, id: &str) -> AppResult<Vec<String>> {
    let mut names: Vec<String> = store::voices(db)?.into_iter().map(|voice| voice.name).collect();
    for (_, (name, _)) in store::speaker_names(db, id)? {
        if !names.iter().any(|known| known.to_lowercase() == name.to_lowercase()) {
            names.push(name);
        }
    }
    Ok(names)
}

/// La voix sans nom qui a le plus parlé, si elle a parlé assez. `asked` : les voix déjà demandées.
pub fn unknown(state: &AppState, id: &str, asked: &[Moment]) -> AppResult<Option<Unknown>> {
    valid_id(id)?;
    let db = db(state)?;
    let spans = identity::spoken(&db, id)?;
    let already: Vec<i64> = asked.iter().filter_map(|at| identity::speaker_at(&spans, *at)).collect();
    let mut open: Vec<(i64, i64)> = store::speakers(&db, id)?
        .iter()
        .filter(|speaker| speaker["named"] == false)
        .filter_map(|speaker| Some((speaker["speaker"].as_i64()?, speaker["speechMs"].as_i64()?)))
        .filter(|(speaker, speech)| *speaker >= 0 && *speech >= ENOUGH_MS && !already.contains(speaker))
        .collect();
    open.sort_by_key(|(speaker, speech)| (Reverse(*speech), *speaker));
    let Some((speaker, at)) = open.into_iter().find_map(|(speaker, _)| Some((speaker, identity::longest(&spans, speaker)?))) else { return Ok(None) };
    let known = known(&db, id)?;
    let guess = match resembles(&db, id, speaker, &spans)? {
        Some(guess) => Some(guess),
        None => called(&db, id, speaker, &known)?,
    };
    Ok(Some(Unknown { number: speaker + 1, at, guess, known }))
}

/// La voix gardée la plus proche, juste sous le seuil.
fn resembles(db: &Connection, id: &str, speaker: i64, spans: &[(store::Span, Option<i64>)]) -> AppResult<Option<Guess>> {
    let Some(print) = store::speaker_embedding(db, id, speaker)? else { return Ok(None) };
    let refused: Vec<String> = identity::marks(db, id)?
        .into_iter()
        .filter(|mark| mark.kind == Kind::Not && identity::speaker_at(spans, mark.at) == Some(speaker))
        .filter_map(|mark| mark.voice)
        .collect();
    let taken: Vec<String> = store::speaker_names(db, id)?.into_iter().map(|(_, (name, _))| name.to_lowercase()).collect();
    let people = store::people(db, id)?;
    let threshold = if people.is_empty() { VOICE_MATCH } else { EXPECTED_VOICE_MATCH };
    let mut near: Vec<(f32, store::Voice)> = store::voices(db)?
        .into_iter()
        .filter(|voice| !refused.contains(&voice.id) && !taken.contains(&voice.name.to_lowercase()) && (people.is_empty() || people.contains(&voice.id)))
        .map(|voice| (diarize::cluster::cosine(&print, &voice.embedding), voice))
        .collect();
    near.sort_by(|a, b| b.0.total_cmp(&a.0));
    let second = near.get(1).map_or(f32::MIN, |(similarity, _)| *similarity);
    Ok(near.into_iter().next().filter(|(similarity, _)| *similarity >= threshold - NEAR && similarity - second >= AHEAD).map(|(_, voice)| Guess {
        name: voice.name,
        voice: Some(voice.id),
        why: Why::Sounds,
    }))
}

/// La personne appelée juste avant que cette voix parle. Deux noms possibles : aucun.
fn called(db: &Connection, id: &str, speaker: i64, known: &[String]) -> AppResult<Option<Guess>> {
    let names = store::speaker_names(db, id)?;
    let segments = store::segments(db, id)?;
    let mut found: Vec<Guess> = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        if segment["speaker"].as_i64() != Some(speaker) {
            continue;
        }
        let start = segment["startMs"].as_u64().unwrap_or(0);
        // Le dernier passage de quelqu’un d’autre, fini à l’instant.
        let before = segments[..index].iter().rev().take(4).find(|other| {
            let end = other["endMs"].as_u64().unwrap_or(0);
            other["speaker"].as_i64().is_some_and(|other| other >= 0) && end + ANSWERS_WITHIN_MS >= start && end <= start + OVERLAP_MS
        });
        let Some(before) = before.filter(|other| other["speaker"].as_i64() != Some(speaker)) else { continue };
        let Some(name) = call_in(before["text"].as_str().unwrap_or_default(), known) else { continue };
        // Quelqu’un d’autre porte déjà ce nom ici : ce n’est pas elle qu’on appelle.
        let first = |name: &str| plain(name).into_iter().next();
        if names.iter().any(|(_, (worn, _))| first(worn) == first(&name)) {
            continue;
        }
        let by = before["speaker"].as_i64().and_then(|by| names.iter().find(|(known, _)| *known == by)).map(|(_, (name, _))| name.clone());
        found.push(Guess { name, voice: None, why: Why::Called { by, at: before["startMs"].as_u64().unwrap_or(0) } });
    }
    let last = found.pop();
    Ok(last.filter(|last| found.iter().all(|other| other.name == last.name)))
}

/// Le nom de la personne à qui cette phrase s’adresse : « Paul, tu confirmes ? », « Tu confirmes, Paul ? ». Un nom inconnu
/// ne vaut qu’à la fin d’une question : au début, « Bon, » ou « Alors, » lui ressemblent.
fn call_in(text: &str, known: &[String]) -> Option<String> {
    let mut sentences: Vec<(&str, bool)> = Vec::new();
    let mut from = 0;
    for (at, mark) in text.char_indices().filter(|(_, c)| matches!(c, '.' | '!' | '?' | '…')) {
        sentences.push((&text[from..at], mark == '?'));
        from = at + mark.len_utf8();
    }
    sentences.push((&text[from..], false));
    sentences.retain(|(sentence, _)| !sentence.trim().is_empty());
    // L’appel est à la fin de ce qui vient d’être dit.
    for (sentence, asks) in sentences.iter().rev().take(2) {
        let parts: Vec<&str> = sentence.split(',').map(str::trim).filter(|part| !part.is_empty()).collect();
        if parts.len() < 2 {
            continue;
        }
        for (rank, part) in parts.iter().enumerate() {
            let words: Vec<&str> = part.split_whitespace().collect();
            let named = matches!(words.len(), 1 | 2) && words.iter().all(|word| is_name_word(word));
            if !named {
                continue;
            }
            match matched(part, known) {
                Match::Known(name) => return Some(name),
                _ if *asks && parts.len() == 2 && rank == 1 => return Some(part.to_string()),
                _ => {}
            }
        }
    }
    None
}

/// Un mot écrit comme un nom : une majuscule, puis des lettres (« Jean-Luc », « O’Neill »).
pub fn is_name_word(word: &str) -> bool {
    let mut letters = word.chars();
    letters.next().is_some_and(char::is_uppercase) && word.chars().count() > 1 && letters.all(|c| c.is_alphabetic() || matches!(c, '-' | '’' | '\''))
}

/// Le nom que porte la voix de ce moment ; `None` : elle n’en a pas, ou n’est pas encore séparée.
pub fn name_at(state: &AppState, id: &str, at: Moment) -> AppResult<Option<String>> {
    let db = db(state)?;
    store::get(&db, id)?;
    match identity::speaker_at(&identity::spoken(&db, id)?, at) {
        Some(speaker) => identity::name_of(&db, id, speaker),
        None => Ok(identity::marks(&db, id)?.into_iter().rev().find(|mark| mark.kind == Kind::Voice && mark.at == at).and_then(|mark| mark.name)),
    }
}

/// Un moment où parle la personne de ce nom.
pub fn moment_of(state: &AppState, id: &str, name: &str) -> AppResult<Option<Moment>> {
    let db = db(state)?;
    let same = |known: &str| known.trim().to_lowercase() == name.trim().to_lowercase();
    if let Some((speaker, _)) = store::speaker_names(&db, id)?.into_iter().find(|(_, (known, _))| same(known)) {
        if let Some(at) = identity::longest(&identity::spoken(&db, id)?, speaker) {
            return Ok(Some(at));
        }
    }
    Ok(identity::marks(&db, id)?.into_iter().rev().find(|mark| mark.kind == Kind::Voice && mark.name.as_deref().is_some_and(same)).map(|mark| mark.at))
}

/// Alfred garde-t-il déjà la voix de cette personne ?
pub fn is_kept(state: &AppState, name: &str) -> AppResult<bool> {
    Ok(voice_of(&*db(state)?, name)?.is_some())
}

fn voice_of(db: &Connection, name: &str) -> AppResult<Option<String>> {
    Ok(store::voices(db)?.into_iter().find(|voice| voice.name.trim().to_lowercase() == name.trim().to_lowercase()).map(|voice| voice.id))
}

/// Donne ce nom à la voix de ce moment. S’annule comme les autres noms ([`naming::undo`]).
pub fn give(state: &AppState, id: &str, at: Moment, name: &str) -> AppResult<()> {
    valid_id(id)?;
    {
        let db = db(state)?;
        store::get(&db, id)?;
        let before = identity::Before::read(&db, id)?;
        let voice = voice_of(&db, name)?;
        identity::name_moment(&db, id, at, name, voice.as_deref(), false)?;
        naming::undoable(state, before);
    }
    changed(state, id);
    Ok(())
}

/// Garde la voix de ce moment, si elle porte encore ce nom. Pas encore séparée : elle sera gardée dès qu’elle le sera.
pub fn keep(state: &AppState, id: &str, at: Moment, name: &str) -> AppResult<()> {
    let speaker = {
        let db = db(state)?;
        let speaker = identity::speaker_at(&identity::spoken(&db, id)?, at);
        let named = match speaker {
            Some(speaker) => identity::name_of(&db, id, speaker)?,
            None => Some(name.to_string()),
        };
        if named.as_deref() != Some(name) {
            return Err(AppError::new("Le nom de cette voix vient de changer : elle n’a pas été gardée."));
        }
        // Pendant l’écoute, la prochaine passe la séparera ; après, son empreinte se calcule depuis le son.
        let waits = speaker.is_none_or(|speaker| speaker >= identity::ADDED) && alfred::heard_until(id).is_some();
        if waits {
            return identity::remember_moment(&db, id, at, name);
        }
        speaker.ok_or_else(|| AppError::new("Cette voix n’a pas encore de passage transcrit."))?
    };
    naming::keep(state, id, speaker).map(|_| ())
}

/// « Ce n’est pas Paul » : sa voix gardée ne se propose plus pour cette voix.
pub fn refuse(state: &AppState, id: &str, at: Moment, voice: &str) -> AppResult<()> {
    identity::add_mark(&*db(state)?, id, Kind::Not, at, None, Some(voice), false)?;
    Ok(())
}

/// Fait réécouter la voix de ce moment.
pub fn play(state: &Arc<AppState>, id: &str, at: Moment) -> AppResult<()> {
    let speaker = {
        let db = db(state)?;
        identity::speaker_at(&identity::spoken(&db, id)?, at)
    };
    let speaker = speaker.ok_or_else(|| AppError::new("Cette voix n’est pas encore séparée des autres : réessaie dans quelques secondes."))?;
    replay::play(state, replay::Source::Speaker { meeting: id.to_string(), speaker, start: Some(at.start) })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(known: &[&str]) -> Vec<String> {
        known.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_said_name_is_first_looked_up_among_the_known_ones() {
        let known = names(&["Paul Meunier", "Julie Roux", "Claire"]);
        for (said, name) in [("paul meunier", "Paul Meunier"), ("Paul", "Paul Meunier"), ("CLAIRE", "Claire"), ("Julie", "Julie Roux")] {
            assert_eq!(matched(said, &known), Match::Known(name.into()), "{said}");
        }
        // À une lettre près : Alfred montre avant d’appliquer.
        assert_eq!(matched("Juliet Roux", &known), Match::Near("Julie Roux".into()));
        assert_eq!(matched("Clairo", &known), Match::Near("Claire".into()));
        // Un autre nom de famille : une autre personne. Deux Paul : aucun des deux.
        assert_eq!(matched("Julie Martin", &known), Match::New);
        assert_eq!(matched("Paul", &names(&["Paul Meunier", "Paul Roux"])), Match::New);
        assert_eq!(matched("Sophie", &known), Match::New);
    }

    #[test]
    fn a_call_names_the_person_who_answers() {
        let known = names(&["Paul Meunier"]);
        for said in ["Paul, tu confirmes au fournisseur ?", "On garde le budget. Paul, c’est bon pour toi ?", "Bon, Paul, tu confirmes ?", "Tu confirmes, Paul ?"] {
            assert_eq!(call_in(said, &known).as_deref(), Some("Paul Meunier"), "{said}");
        }
        assert_eq!(call_in("Tu confirmes, Sophie ?", &known).as_deref(), Some("Sophie"));
        // Un nom cité n’est pas un appel ; un mot de début de phrase n’est pas un nom.
        for said in ["J’ai vu Paul hier.", "Alors, tu confirmes ?", "Oui, d’accord.", "On passe par Lyon, Paris, Marseille ?", "Sophie, tu confirmes ?", ""] {
            assert_eq!(call_in(said, &known), None, "{said}");
        }
    }
}
