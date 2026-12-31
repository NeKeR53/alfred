//! Les voix gardées et les extraits de son : garder, écouter, renommer, oublier.

use super::*;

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

/// Durée la plus longue d’un extrait de voix, en millisecondes.
pub(super) const VOICE_SAMPLE_MS: u64 = 6_000;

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
