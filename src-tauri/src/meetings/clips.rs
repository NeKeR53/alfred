//! L’extrait d’une voix : le couper dans le son d’une réunion, et le garder avec la voix connue.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::adapters::{files, store};
use super::folder::{audio_path, unreadable_sound, SAMPLE_RATE};
use super::adapters::audio_file;
use super::alfred;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Durée la plus longue d’un extrait de voix, en millisecondes.
pub(super) const VOICE_SAMPLE_MS: u64 = 6_000;

/// Plus court, un passage ne suffit pas pour reconnaître une voix à l’oreille.
pub(super) const CLEAR_MS: u64 = 1_500;

/// L’extrait d’un locuteur : `(début, fin, PCM 16 bits)`, le milieu de son plus long passage, 6 s au plus. `start` : le
/// passage qui commence là, s’il est à lui et assez long.
pub(super) fn speaker_clip(state: &AppState, db: &crate::kernel::Base, id: &str, speaker: i64, start: Option<u64>) -> AppResult<(u64, u64, Vec<u8>)> {
    if speaker == alfred::ALFRED_SPEAKER {
        return Err(AppError::new("La voix d’Alfred n’est pas enregistrée dans la réunion : seule sa réponse écrite est gardée."));
    }
    let longest = store::segments(db, id)?
        .iter()
        .filter(|segment| segment["speaker"].as_i64() == Some(speaker))
        .map(|segment| (segment["startMs"].as_u64().unwrap_or(0), segment["endMs"].as_u64().unwrap_or(0)))
        .max_by_key(|(from, to)| {
            let length = to.saturating_sub(*from);
            (start == Some(*from) && length >= CLEAR_MS, length)
        });
    let (start, end) = longest.ok_or_else(|| AppError::new("Cette voix n’a pas encore de passage transcrit."))?;
    let length = end.saturating_sub(start).min(VOICE_SAMPLE_MS);
    let from = start + (end.saturating_sub(start) - length) / 2;
    let rate = SAMPLE_RATE / 1000;
    let samples = audio_file::read_range(&audio_path(state, id), from * rate, (from + length) * rate).map_err(|error| AppError::new(unreadable_sound(error)))?;
    let bytes: Vec<u8> = samples.iter().flat_map(|sample| audio_file::to_i16(*sample).to_le_bytes()).collect();
    Ok((from, from + length, bytes))
}

/// Un extrait tel que la page le joue (`playVoiceSample`).
pub(super) fn sample_value(from: u64, to: u64, bytes: &[u8]) -> Value {
    use base64::Engine as _;
    json!({
        "startMs": from,
        "endMs": to,
        "sampleRate": SAMPLE_RATE,
        "pcm": base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// L’extrait gardé d’une voix connue : `<données d’Alfred>/meeting-voices/<voix>.pcm` (PCM 16 bits, 16 kHz, mono). Il
/// survit à la suppression de la réunion d’où il vient ; oublier la voix le supprime.
pub(super) fn voice_clip_path(state: &AppState, voice: &str) -> AppResult<PathBuf> {
    if voice.is_empty() || !voice.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(AppError::new("Identifiant de voix invalide."));
    }
    Ok(state.data_dir.join("meeting-voices").join(format!("{voice}.pcm")))
}

/// Garde l’extrait du locuteur d’où vient l’empreinte d’une voix, écrit à côté puis renommé. Sans extrait possible
/// (aucun passage transcrit), l’ancien est retiré quand la voix change de source : il serait celui d’une autre prise.
pub(super) fn keep_voice_clip(state: &AppState, db: &crate::kernel::Base, voice: &str, id: &str, speaker: i64, new_source: bool) -> AppResult<()> {
    let path = voice_clip_path(state, voice)?;
    match speaker_clip(state, db, id, speaker, None) {
        Ok((_, _, bytes)) => {
            let dir = path.parent().expect("dossier des voix");
            files::create_voices_folder(dir).map_err(|e| AppError::new(format!("Dossier des voix non créé : {e}")))?;
            files::replace_voice_clip(&path, &bytes).map_err(|e| AppError::new(format!("Extrait de voix non écrit : {e}")))?;
        }
        Err(error) => {
            log::warn!("Réunion {id} : extrait de la voix {voice} non gardé ({})", error.message);
            if new_source {
                files::remove_voice_clip(&path);
            }
        }
    }
    Ok(())
}
