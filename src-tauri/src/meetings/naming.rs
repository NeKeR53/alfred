//! Nommer, joindre et corriger les voix d’une réunion : la carte, la pastille et les agents passent tous par ici.
//!
//! Chaque geste agit tout de suite, puis s’annule : l’état d’avant ([`Before`]) reste en mémoire jusqu’au geste suivant.
//! Garder la voix de quelqu’un demande un oui explicite ([`keep`]) : c’est une donnée biométrique.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::identity::{self, Before, Moment};
use super::activity::activity;
use super::adapters::store;
use super::api::clock;
use super::folder::{audio_path, SAMPLE_RATE};
use super::known_voices::remember_voice;
use super::library::get;
use super::live::{self, CHANGED};
use super::status::changed;
use super::stored::{blocking, db, meeting_of, valid_id, voice_print};
use super::{alfred, diarize, replay};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Parole prise pour l’empreinte d’une voix gardée après la réunion, en ms.
const PRINT_MS: u64 = 30_000;
/// Un « celui qui vient de parler » parle des autres : une voix de la visio aussi récente passe avant le micro.
const RECENT_MS: u64 = 60_000;
/// Attente de la transcription des derniers mots, avant de dire qui vient de parler.
const CATCH_UP: Duration = Duration::from_secs(5);

/// Le dernier geste, tant qu’il peut s’annuler.
type Undo = std::sync::Mutex<Option<Before>>;

fn last(undo: &Undo) -> std::sync::MutexGuard<'_, Option<Before>> {
    undo.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn undoable(state: &AppState, before: Before) {
    *last(&state.part()) = Some(before);
}

/// De qui l’on parle.
#[derive(Debug, Clone, PartialEq)]
pub enum Who {
    /// Un locuteur, par son numéro.
    Speaker(i64),
    /// Celui qui parle à cet instant (ms).
    At(u64),
    /// Celui qui vient de parler.
    Last,
}

impl Who {
    /// « Locuteur 2 », « 2 », « Claire », « 12:03 » ou « last », comme un agent l’écrit.
    pub fn parse(text: &str, speakers: &[Value]) -> AppResult<Self> {
        let text = text.trim();
        if text.is_empty() || text.eq_ignore_ascii_case("last") {
            return Ok(Who::Last);
        }
        let named = speakers.iter().find(|speaker| speaker["name"].as_str().is_some_and(|name| name.to_lowercase() == text.to_lowercase()));
        if let Some(speaker) = named.and_then(|speaker| speaker["speaker"].as_i64()) {
            return Ok(Who::Speaker(speaker));
        }
        if let Some(at) = clock_ms(text) {
            return Ok(Who::At(at));
        }
        let number = text.rsplit(' ').next().and_then(|number| number.parse::<i64>().ok()).map(|number| number - 1);
        match number.filter(|number| speakers.iter().any(|speaker| speaker["speaker"].as_i64() == Some(*number))) {
            Some(number) => Ok(Who::Speaker(number)),
            None => {
                let known: Vec<&str> = speakers.iter().filter_map(|speaker| speaker["name"].as_str()).collect();
                Err(AppError::new(format!("« {text} » n’est pas une voix de cette réunion ({}). Donne son nom, « Locuteur 2 », un instant (« 12:03 ») ou `last`.", known.join(", "))))
            }
        }
    }
}

/// « 12:03 » ou « 1:02:03 », en millisecondes.
pub fn clock_ms(text: &str) -> Option<u64> {
    let parts: Vec<u64> = text.split(':').map(|part| part.trim().parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [minutes, seconds] if *seconds < 60 => Some((minutes * 60 + seconds) * 1_000),
        [hours, minutes, seconds] if *minutes < 60 && *seconds < 60 => Some((hours * 3_600 + minutes * 60 + seconds) * 1_000),
        _ => None,
    }
}

/// Le moment dont parle « celui qui vient de parler » : le dernier passage avant que l’utilisateur s’adresse à Alfred.
fn last_words(db: &crate::kernel::Base, id: &str) -> AppResult<Moment> {
    let heard = alfred::heard_until(id);
    let until = heard.map(|(now, asked)| asked.filter(|asked| now.saturating_sub(*asked) < 3 * RECENT_MS).unwrap_or(now));
    let spans: Vec<store::Span> = store::segment_spans(db, id)?.into_iter().filter(|span| until.is_none_or(|until| span.start < until)).collect();
    let newest = spans.iter().max_by_key(|span| span.end);
    let call = spans.iter().filter(|span| span.track == Some(diarize::SYSTEM)).max_by_key(|span| span.end);
    let recent = call.filter(|call| newest.is_some_and(|newest| newest.end.saturating_sub(call.end) < RECENT_MS));
    match (recent.or(newest), until) {
        (Some(span), _) => Ok(span.into()),
        // Rien d’écrit encore : le nom attend la voix de ces dernières secondes.
        (None, Some(until)) if until > 0 => Ok(Moment { start: until.saturating_sub(10_000), end: until, track: None }),
        _ => Err(AppError::new("Personne n’a encore parlé dans cette réunion.")),
    }
}

fn moment(db: &crate::kernel::Base, id: &str, at: u64) -> AppResult<Moment> {
    let spans = store::segment_spans(db, id)?;
    let nearest = spans.iter().min_by_key(|span| if (span.start..=span.end).contains(&at) { 0 } else { span.start.abs_diff(at).min(span.end.abs_diff(at)) });
    let near = nearest.filter(|span| span.start <= at + 3_000 && span.end + 3_000 >= at);
    near.map(Moment::from).ok_or_else(|| AppError::new(format!("Personne ne parle à {} dans cette réunion.", clock(at as i64))))
}

/// Donne un nom à une voix, même pas encore séparée. `remember` : l’utilisateur a dit oui pour garder sa voix.
pub fn name(state: &AppState, id: &str, who: &Who, name: &str, remember: bool) -> AppResult<Value> {
    valid_id(id)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::new("Donnez un nom à cette voix."));
    }
    let named = {
        let db = db(state)?;
        meeting_of(&db, id)?;
        let before = Before::read(&db, id)?;
        let named = match who {
            Who::Speaker(alfred::ALFRED_SPEAKER) => return Err(AppError::new("Ce passage est celui d’Alfred : il garde son nom.")),
            Who::Speaker(speaker) => {
                identity::name_of(&db, id, *speaker)?;
                identity::name_voice(&db, id, *speaker, name, None)?
            }
            Who::At(at) => identity::name_moment(&db, id, moment(&db, id, *at)?, name, None, remember)?,
            Who::Last => identity::name_moment(&db, id, last_words(&db, id)?, name, None, remember)?,
        };
        undoable(state, before);
        named
    };
    changed(state, id);
    let mut answer = speakers(state, id)?;
    answer["speaker"] = json!(named.speaker);
    answer["merged"] = json!(named.merged);
    answer["waiting"] = json!(named.speaker.is_none());
    Ok(answer)
}

/// Garde la voix d’un locuteur nommé, pour le reconnaître aux réunions suivantes. L’empreinte effacée se recalcule depuis
/// le son.
pub fn keep(state: &AppState, id: &str, speaker: i64) -> AppResult<Value> {
    valid_id(id)?;
    let (name, print, spans) = {
        let db = db(state)?;
        let name = identity::name_of(&db, id, speaker)?.ok_or_else(|| AppError::new("Donnez d’abord un nom à cette voix."))?;
        (name, voice_print(&db, id, speaker)?, identity::spoken(&db, id)?)
    };
    let print = match print {
        Some(print) => print,
        None => {
            let mut own: Vec<&store::Span> = spans.iter().filter(|(_, known)| *known == Some(speaker)).map(|(span, _)| span).collect();
            own.sort_by_key(|span| std::cmp::Reverse(span.end.saturating_sub(span.start)));
            let track = own.first().ok_or_else(|| AppError::new("Cette voix n’a pas encore de passage transcrit."))?.track;
            let (mut left, rate) = (PRINT_MS, SAMPLE_RATE / 1_000);
            let mut ranges = Vec::new();
            for span in own.into_iter().filter(|span| span.track == track) {
                let length = span.end.saturating_sub(span.start).min(left);
                left -= length;
                if length > 0 {
                    ranges.push([span.start * rate, (span.start + length) * rate]);
                }
            }
            let print = diarize::print(state, &audio_path(state, id), track, &ranges);
            // Une écoute ou une séparation en cours se sert encore du processus.
            if activity().busy.is_empty() {
                diarize::release();
            }
            print?
        }
    };
    let db = db(state)?;
    // Le nom a pu changer pendant le calcul : l’accord portait sur celui d’avant.
    if identity::name_of(&db, id, speaker)?.as_ref() != Some(&name) {
        return Err(AppError::new("Le nom de cette voix vient de changer : elle n’a pas été gardée."));
    }
    let voice = remember_voice(state, &db, id, speaker, &name, print)?;
    identity::name_voice(&db, id, speaker, &name, Some(&voice))?;
    drop(db);
    live::emit(state, CHANGED, json!({ "voices": true }));
    changed(state, id);
    speakers(state, id)
}

/// Deux voix de la réunion sont la même personne.
fn join(state: &AppState, id: &str, a: i64, b: i64) -> AppResult<Value> {
    valid_id(id)?;
    let kept = {
        let db = db(state)?;
        let before = Before::read(&db, id)?;
        let kept = identity::join(&db, id, a, b)?;
        undoable(state, before);
        kept
    };
    changed(state, id);
    let mut answer = speakers(state, id)?;
    answer["speaker"] = json!(kept);
    Ok(answer)
}

/// Un seul passage est de cette personne.
fn correct(state: &AppState, id: &str, idx: i64, name: &str) -> AppResult<Value> {
    valid_id(id)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::new("Dites de qui est ce passage."));
    }
    let speaker = {
        let db = db(state)?;
        let before = Before::read(&db, id)?;
        let speaker = identity::name_passage(&db, id, idx, name)?;
        undoable(state, before);
        speaker
    };
    changed(state, id);
    let mut answer = speakers(state, id)?;
    answer["speaker"] = json!(speaker);
    Ok(answer)
}

/// Annule le dernier nom, la dernière jonction ou la dernière correction de cette réunion.
pub fn undo(state: &AppState, id: &str) -> AppResult<Value> {
    let before = last(&state.part()).take_if(|before| before.meeting() == id).ok_or_else(|| AppError::new("Rien à annuler dans cette réunion."))?;
    before.restore(&mut *db(state)?)?;
    changed(state, id);
    speakers(state, id)
}

/// Les voix d’une réunion et le locuteur de chaque passage, sans les textes : ce qui change à chaque passe de la
/// séparation. Une page qui a déjà les textes ne relit que cela.
pub fn speakers(state: &AppState, id: &str) -> AppResult<Value> {
    valid_id(id)?;
    let db = db(state)?;
    let meeting = meeting_of(&db, id)?;
    let passages = store::passages(&db, id)?;
    Ok(json!({
        "id": id, "status": meeting["status"], "notice": meeting["notice"], "speakers": store::speakers(&db, id)?, "passages": passages,
        "waiting": identity::marks(&db, id)?.iter().filter(|mark| mark.kind == identity::Kind::Voice && mark.remember).count(),
    }))
}

/// Nomme un locuteur. `remember` : sa voix est enregistrée pour être reconnue aux réunions suivantes. Un nom déjà porté
/// par une autre voix de la réunion : c’est la même personne, les deux se rejoignent.
pub(super) fn name_speaker(state: &AppState, id: &str, speaker: i64, name: &str, remember: bool) -> AppResult<Value> {
    valid_id(id)?;
    if speaker == alfred::ALFRED_SPEAKER {
        return Err(AppError::new("Ce passage est celui d’Alfred : il garde son nom."));
    }
    let db = db(state)?;
    let name = name.trim();
    identity::name_of(&db, id, speaker)?;
    let before = identity::Before::read(&db, id)?;
    let speaker = if name.is_empty() {
        identity::unname_voice(&db, id, speaker)?;
        speaker
    } else {
        identity::name_voice(&db, id, speaker, name, None)?.speaker.unwrap_or(speaker)
    };
    drop(db);
    undoable(state, before);
    changed(state, id);
    if remember && !name.is_empty() {
        // Le nom est donné quoi qu’il arrive ; sans empreinte ni modèle sur ce poste, la voix ne se garde pas.
        keep(state, id, speaker).map_err(|error| AppError::new(format!("Le nom est donné, mais la voix n’est pas gardée : {}", error.message)))?;
    }
    get(state, id)
}

/// Le locuteur dont on parle : son numéro (`speaker`), ou comme on le dit (`who` : « Paul », « Locuteur 2 », « 12:03 », `last`).
fn speaker_said(state: &AppState, id: &str, speaker: Option<i64>, who: Option<&str>) -> AppResult<i64> {
    if let Some(speaker) = speaker {
        return Ok(speaker);
    }
    let db = db(state)?;
    let at = match Who::parse(who.unwrap_or("last"), &store::speakers(&db, id)?)? {
        Who::Speaker(speaker) => return Ok(speaker),
        Who::At(at) => moment(&db, id, at)?,
        Who::Last => last_words(&db, id)?,
    };
    identity::speaker_at(&identity::spoken(&db, id)?, at).ok_or_else(|| AppError::new("Cette voix n’est pas encore séparée des autres : réessaie dans quelques secondes."))
}

/// Le passage qui se dit à cet instant (« 12:03 »).
fn passage_said(state: &AppState, id: &str, at: &str) -> AppResult<i64> {
    let ms = clock_ms(at).ok_or_else(|| AppError::new(format!("« {at} » n’est pas un instant : écris « 12:03 ».")))?;
    let db = db(state)?;
    let wanted = moment(&db, id, ms)?;
    let found = store::segment_spans(&db, id)?.into_iter().find(|span| Moment::from(span) == wanted);
    found.map(|span| span.idx).ok_or_else(|| AppError::new("Ce passage n’existe plus."))
}

/// L’extrait à réécouter : une voix de la réunion, ou une voix gardée (`known`, par son nom).
fn sample_of(state: &AppState, id: Option<&str>, speaker: Option<i64>, start: Option<u64>, who: Option<&str>) -> AppResult<replay::Source> {
    let in_meeting = match id {
        Some(id) => speaker_said(state, id, speaker, who).map(|speaker| replay::Source::Speaker { meeting: id.to_string(), speaker, start }),
        None => Err(AppError::new("Aucune réunion enregistrée ni importée.")),
    };
    in_meeting.or_else(|error| {
        let Some(name) = who else { return Err(error) };
        let voices = store::voice_list(&*db(state)?)?;
        let known = voices.iter().find(|voice| voice["name"].as_str().is_some_and(|known| known.to_lowercase() == name.trim().to_lowercase()));
        known.and_then(|voice| voice["id"].as_str()).map(|voice| replay::Source::Known(voice.to_string())).ok_or(error)
    })
}

/// Comme [`name`], pour un agent : « celui qui vient de parler » attend d’abord que ses mots soient écrits. `remember`
/// absent : l’utilisateur n’a rien dit de sa voix, Alfred lui demande s’il la garde.
pub async fn name_said(state: &Arc<AppState>, id: &str, who: &str, called: &str, remember: Option<bool>) -> AppResult<Value> {
    let (key, text) = (id.to_string(), who.to_string());
    let who = blocking(state, move |state| Who::parse(&text, &store::speakers(&*db(state)?, &key)?)).await?;
    if who == Who::Last && alfred::heard_until(id).is_some() {
        let _ = alfred::recent(state, Duration::from_secs(1), CATCH_UP).await;
    }
    let asks = remember.is_none();
    let remember = remember.unwrap_or(false);
    let (key, wanted) = (id.to_string(), called.to_string());
    let named = blocking(state, move |state| name(state, &key, &who, &wanted, remember)).await?;
    if asks {
        crate::kernel::blocking::run(|| state.port::<dyn crate::meetings::api::MeetingScreen>().offer_voice(state, id, called.trim()));
    }
    match named["speaker"].as_i64().filter(|_| remember) {
        Some(speaker) => {
            let key = id.to_string();
            blocking(state, move |state| keep(state, &key, speaker)).await?;
            Ok(named)
        }
        None => Ok(named),
    }
}

pub(super) async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let result = match command {
        "meetings.speakers" => match arg::<String>(args, "id") {
            Ok(id) => blocking(state, move |state| speakers(state, &id)).await,
            Err(error) => Err(error),
        },
        "meetings.voice.name" => match (arg::<String>(args, "id"), arg::<String>(args, "who"), arg::<String>(args, "name"), opt_arg::<bool>(args, "remember")) {
            (Ok(id), Ok(who), Ok(name), Ok(remember)) => name_said(state, &id, &who, &name, remember).await,
            (Err(error), ..) | (_, Err(error), ..) | (_, _, Err(error), _) | (.., Err(error)) => Err(error),
        },
        "meetings.voice.keep" => match (arg::<String>(args, "id"), arg::<i64>(args, "speaker")) {
            (Ok(id), Ok(speaker)) => blocking(state, move |state| keep(state, &id, speaker)).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        // `speaker` et `with` : des numéros ; ou `who` et `withWho` : comme on le dit.
        "meetings.voice.join" => {
            let args = args.clone();
            blocking(state, move |state| {
                let id: String = arg(&args, "id")?;
                let (who, other) = (opt_arg::<String>(&args, "who")?, opt_arg::<String>(&args, "withWho")?);
                let a = speaker_said(state, &id, opt_arg(&args, "speaker")?, who.as_deref())?;
                let b = speaker_said(state, &id, opt_arg(&args, "with")?, other.as_deref())?;
                join(state, &id, a, b)
            })
            .await
        }
        // `idx` : le numéro du passage ; ou `at` : son instant (« 12:03 »).
        "meetings.passage.name" => {
            let args = args.clone();
            blocking(state, move |state| {
                let id: String = arg(&args, "id")?;
                let idx = match opt_arg::<i64>(&args, "idx")? {
                    Some(idx) => idx,
                    None => passage_said(state, &id, &arg::<String>(&args, "at")?)?,
                };
                correct(state, &id, idx, &arg::<String>(&args, "name")?)
            })
            .await
        }
        "meetings.voice.play" => {
            let (args, own) = (args.clone(), state.clone());
            blocking(state, move |state| {
                if opt_arg::<bool>(&args, "play")? == Some(false) {
                    return Ok(json!({ "playing": false, "stopped": replay::stop() }));
                }
                let (id, who) = (opt_arg::<String>(&args, "id")?, opt_arg::<String>(&args, "who")?);
                replay::play(&own, sample_of(state, id.as_deref(), opt_arg(&args, "speaker")?, opt_arg(&args, "startMs")?, who.as_deref())?)
            })
            .await
        }
        "meetings.voice.undo" => match arg::<String>(args, "id") {
            Ok(id) => blocking(state, move |state| undo(state, &id)).await,
            Err(error) => Err(error),
        },
        _ => return None,
    };
    Some(result)
}
