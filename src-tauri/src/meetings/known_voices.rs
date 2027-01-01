//! Les voix gardées et les extraits de son : garder, écouter, renommer, oublier.

use serde_json::{json, Value};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

use super::adapters::{store, files};
use super::clips::{speaker_clip, sample_value, voice_clip_path, keep_voice_clip};
use super::folder::{dir, audio_path, SAMPLE_RATE, unreadable_sound};
use super::live::CHANGED;
use super::stored::{db, valid_id};
use super::adapters::audio_file;
use super::{diarize, live};

/// Garde la voix d’un locuteur sous ce nom, pour la reconnaître aux réunions suivantes. Rend sa voix enregistrée.
///
/// Le dernier nommage fait foi : l’empreinte de la voix devient celle de ce locuteur, sans moyenne avec les précédentes.
/// Nommer de nouveau dans une réunion récente corrige une empreinte abîmée.
pub(super) fn remember_voice(state: &AppState, db: &crate::kernel::Base, id: &str, speaker: i64, name: &str, mut embedding: Vec<f32>) -> AppResult<String> {
    diarize::cluster::normalize(&mut embedding);
    let voice = match store::voices(db)?.into_iter().find(|voice| voice.name.to_lowercase() == name.to_lowercase()) {
        Some(mut voice) => {
            diarize::journal(&dir(state, id), &replaced_line(&voice, &embedding, &format!("nommée sur le locuteur {}", speaker + 1)));
            voice.embedding = embedding;
            voice.samples += 1;
            voice.name = name.to_string();
            voice.source_meeting = Some(id.to_string());
            voice.source_speaker = Some(speaker);
            voice
        }
        None => store::Voice {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            embedding,
            samples: 1,
            source_meeting: Some(id.to_string()),
            source_speaker: Some(speaker),
        },
    };
    store::save_voice(db, &voice)?;
    keep_voice_clip(state, db, &voice.id, id, speaker, true)?;
    Ok(voice.id)
}

/// Un extrait de la voix d’un locuteur, pour la reconnaître à l’oreille : jusqu’à 6 s au milieu de son plus long
/// passage (un passage coupé aux changements de locuteur n’a qu’une voix). PCM 16 bits, 16 kHz, mono, en base64 : la
/// page le joue avec l’API Web Audio.
pub(super) fn voice_sample(state: &AppState, id: &str, speaker: i64) -> AppResult<Value> {
    valid_id(id)?;
    let (from, to, bytes) = speaker_clip(state, &*db(state)?, id, speaker, None)?;
    Ok(sample_value(from, to, &bytes))
}

/// Durée la plus longue d’une tranche de son lue par une page, en millisecondes.
pub(super) const AUDIO_SLICE_MS: u64 = 60_000;

/// Une tranche du son d’une réunion, pour la réécouter : de `start` à `end` (millisecondes), 60 s au plus. `endMs` dit
/// où la tranche s’arrête vraiment : plus tôt que demandé à la fin du son ; après la fin, la tranche est vide.
pub(super) fn audio_slice(state: &AppState, id: &str, start: u64, end: u64) -> AppResult<Value> {
    valid_id(id)?;
    let rate = SAMPLE_RATE / 1000;
    let end = end.min(start.saturating_add(AUDIO_SLICE_MS));
    let samples = audio_file::read_range(&audio_path(state, id), start.saturating_mul(rate), end.saturating_mul(rate)).map_err(|error| AppError::new(unreadable_sound(error)))?;
    let bytes: Vec<u8> = samples.iter().flat_map(|sample| audio_file::to_i16(*sample).to_le_bytes()).collect();
    Ok(sample_value(start, start + samples.len() as u64 / rate, &bytes))
}

/// L’extrait gardé d’une voix connue, à jouer avec `playVoiceSample` (début et fin : 0 et sa durée).
pub(super) fn known_voice_sample(state: &AppState, voice: &str) -> AppResult<Value> {
    let path = voice_clip_path(state, voice)?;
    let bytes = files::read_voice_clip(&path).map_err(|_| AppError::new("Pas d’extrait de cette voix : nommez de nouveau cette personne dans une réunion pour en garder un."))?;
    let duration = bytes.len() as u64 / 2 * 1000 / SAMPLE_RATE;
    Ok(sample_value(0, duration, &bytes))
}

/// Renomme une voix connue, et les locuteurs qui la portent dans toutes les réunions. Un nom déjà pris par une autre
/// voix est refusé : deux voix ne fusionnent jamais sans le dire.
pub(super) fn rename_voice(state: &AppState, voice: &str, name: &str) -> AppResult<Value> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::new("Donnez un nom à cette voix."));
    }
    let db = db(state)?;
    let voices = store::voices(&db)?;
    if !voices.iter().any(|v| v.id == voice) {
        return Err(AppError::new("Cette voix n’est plus connue."));
    }
    if voices.iter().any(|v| v.id != voice && v.name.to_lowercase() == name.to_lowercase()) {
        return Err(AppError::new(format!("« {name} » est déjà le nom d’une autre voix connue : choisissez un autre nom, ou oubliez l’autre voix.")));
    }
    store::rename_voice(&db, voice, name)?;
    drop(db);
    live::emit(state, CHANGED, json!({ "voices": true }));
    voices_list(state)
}

/// Oublie une voix connue et son extrait.
pub(super) fn forget_known_voice(state: &AppState, voice: &str) -> AppResult<Value> {
    let path = voice_clip_path(state, voice)?;
    store::forget_voice(&*db(state)?, voice)?;
    files::remove_voice_clip(&path);
    live::emit(state, CHANGED, json!({ "voices": true }));
    voices_list(state)
}

/// Les voix connues : nom, nombre de nommages, date, réunion d’où vient l’empreinte (titre `null` si elle est
/// supprimée) et présence d’un extrait à écouter.
pub(super) fn voices(state: &AppState) -> AppResult<Value> {
    voices_list(state)
}

pub(super) fn voices_list(state: &AppState) -> AppResult<Value> {
    let list = store::voice_list(&*db(state)?)?;
    Ok(Value::Array(
        list.into_iter()
            .map(|mut voice| {
                let has = voice["id"].as_str().and_then(|id| voice_clip_path(state, id).ok()).is_some_and(|path| files::is_file(&path));
                voice["hasSample"] = json!(has);
                voice
            })
            .collect(),
    ))
}


/// Seuil de reconnaissance quand l’utilisateur a dit qui est présent : on ne compare qu’à ces voix-là, avec moins de
/// risque de confondre deux personnes, donc on peut accepter une empreinte un peu plus éloignée (autre micro, autre
/// pièce, écho des haut-parleurs).
pub const EXPECTED_VOICE_MATCH: f32 = 0.5;

/// Les noms des voix connues, pour que la dictée et les réunions sachent les écrire.
pub fn voice_names(state: &AppState) -> AppResult<Vec<String>> {
    Ok(store::voices(&*db(state)?)?.into_iter().map(|voice| voice.name).collect())
}

/// La ligne du journal d’un remplacement d’empreinte : la voix, l’ancienne source et la similarité entre l’ancienne
/// empreinte et la nouvelle.
pub(super) fn replaced_line(voice: &store::Voice, embedding: &[f32], why: &str) -> String {
    let source = match (&voice.source_meeting, voice.source_speaker) {
        (Some(meeting), Some(speaker)) => format!("réunion {meeting}, locuteur {}", speaker + 1),
        (Some(meeting), None) => format!("réunion {meeting}"),
        _ => "inconnue (moyenne d’avant)".to_string(),
    };
    format!(
        "Empreinte de « {} » remplacée ({why}) ; ancienne source : {source} ; similarité ancienne / nouvelle : {:.2}",
        voice.name,
        diarize::cluster::cosine(&voice.embedding, embedding)
    )
}
