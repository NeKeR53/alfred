//! Nommer les locuteurs d’une réunion : ce que la séparation rend, les noms repris et les voix reconnues.

use super::*;

/// Ce que deviennent les noms déjà donnés aux locuteurs d’une réunion quand une séparation est appliquée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    /// Aucun : seules les voix enregistrées sont reconnues (essais).
    #[cfg(test)]
    Fresh,
    /// Les numéros viennent de la séparation en direct, stables : un locuteur nommé garde son nom par son numéro.
    KeepNumbers,
    /// Une séparation complète renumérote : chaque nom va au locuteur dont l’empreinte est la plus proche (voir
    /// [`inherit_names`]).
    Inherit,
}

/// Attribue un locuteur à chaque passage et reconnaît les voix enregistrées (voir [`Names`] pour les noms déjà
/// donnés). Un locuteur sans temps de parole et sans nom n’a pas de ligne : pas de voix fantôme à nommer.
/// `finished` : la séparation est complète (la réunion est marquée « voix séparées »).
pub fn apply_diarization(state: &AppState, id: &str, diarization: &Diarization, names: Names, finished: bool) -> AppResult<()> {
    // Le verrou de la base est tenu de la lecture des noms à l’écriture : un nom donné pendant ce temps n’est pas perdu.
    let mut db = db(state)?;
    // Un passage du micro ne va qu’à une voix du micro, un passage de la visio qu’à une voix de la visio.
    let turns = TRACKS.map(|track| diarization.turns_on(track));
    // En direct, la séparation est en retard sur le texte. Une phrase dite après son dernier tour attend la passe
    // suivante : donnée à la voix la plus proche, elle prêterait ses mots, puis son nom, à quelqu’un d’autre.
    let heard = if finished { f64::INFINITY } else { diarization.turns.iter().map(|turn| turn.end).fold(0.0, f64::max) };
    // La coupe aux mots ne coûte rien : elle suit chaque passe, sous le même verrou que l’attribution.
    let cut = cut_at_words(&mut db, id, &turns, heard, finished)?;
    if cut > 0 {
        log::info!("Réunion {id} : {cut} passages coupés aux mots");
    }
    let spans = store::segment_spans(&db, id)?;
    let timed = store::segment_words(&db, id)?;
    let assignments: Vec<(i64, Option<i64>)> = spans
        .iter()
        .map(|span| {
            let turns = &turns[span.track.map_or(0, |t| t + 1)];
            let (start, end) = (span.start as f64 / 1000.0, span.end as f64 / 1000.0);
            // Sans temps de mots, un passage commencé avant le dernier tour est nommé, comme avant.
            let speaker = match timed.get(&span.idx) {
                Some(words) if heard_all(words, heard) => words::speaker(turns, words).or_else(|| diarization.speaker_of(turns, span.track, start, end)),
                None if start < heard => diarization.speaker_of(turns, span.track, start, end),
                _ => None,
            };
            (span.idx, speaker.map(|s| s as i64))
        })
        .collect();
    let count = diarization.turns.iter().map(|t| t.speaker + 1).max().unwrap_or(0).max(diarization.embeddings.len());
    let mut speech = vec![0u64; count];
    for turn in &diarization.turns {
        speech[turn.speaker] += ((turn.end - turn.start) * 1000.0) as u64;
    }
    let embedding = |s: usize| diarization.embeddings.get(s).cloned().unwrap_or_default();
    let same = |a: usize, b: usize| {
        let (a, b) = (embedding(a), embedding(b));
        !a.is_empty() && !b.is_empty() && diarize::cluster::cosine(&a, &b) >= diarize::cluster::SAME_SPEAKER_AGAIN
    };
    // Les noms repris : par numéro (direct) ou par voix (séparation complète).
    let mut kept: Vec<Option<store::SpeakerName>> = match names {
        #[cfg(test)]
        Names::Fresh => vec![None; count],
        Names::KeepNumbers => {
            let named: std::collections::HashMap<i64, store::SpeakerName> = store::speaker_names(&db, id)?.into_iter().collect();
            (0..count).map(|s| named.get(&(s as i64)).cloned()).collect()
        }
        Names::Inherit => {
            let printed: Vec<store::NamedSpeaker> = store::named_speakers(&db, id)?.into_iter().filter(|(.., print)| !print.is_empty()).collect();
            let inherited = inherit_names(&printed, &diarization.embeddings, count);
            if finished {
                let lines: Vec<String> = inherited.iter().enumerate().filter_map(|(s, heir)| heir.as_ref().map(|h| h.describe(s))).collect();
                diarize::journal(&dir(state, id), &format!("Noms repris : {}", if lines.is_empty() { "aucun".to_string() } else { lines.join(" ; ") }));
            }
            // Une réunion déjà traitée n’a plus d’empreintes : ses noms suivent les moments où chacun parle.
            let by_time = identity::heirs_by_time(&identity::spoken(&db, id)?, &identity::without_print(&db, id)?, &turns, count, &same);
            inherited.into_iter().zip(by_time).map(|(heir, by_time)| heir.and_then(|h| h.name).or(by_time)).collect()
        }
    };
    // Ce que l’utilisateur a dit l’emporte sur ce que la séparation reprend.
    let said = identity::Said::read(&identity::marks(&db, id)?, diarization, &spans);
    identity::settle(&mut kept, &said, &same);
    // Les voix déjà portées par un locuteur nommé ne sont pas reconnues une seconde fois, ni une voix du même nom ; les
    // autres locuteurs sont comparés aux voix enregistrées.
    let taken = |voice: &store::Voice| {
        kept.iter().flatten().any(|(name, known)| known.as_ref() == Some(&voice.id) || name.to_lowercase() == voice.name.to_lowercase())
    };
    // Personnes présentes données : seules leurs voix sont candidates, avec un seuil plus bas. Une voix absente n’est
    // jamais proposée.
    let people = store::people(&db, id)?;
    let threshold = if people.is_empty() { VOICE_MATCH } else { EXPECTED_VOICE_MATCH };
    let voices: Vec<store::Voice> =
        store::voices(&db)?.into_iter().filter(|voice| !taken(voice) && (people.is_empty() || people.contains(&voice.id))).collect();
    let open: Vec<Vec<f32>> = (0..count).map(|s| if kept[s].is_some() { Vec::new() } else { embedding(s) }).collect();
    let recognized = recognize(&voices, &open, threshold, &said.refused);
    let how: Vec<&str> = (0..count)
        .map(|s| match (&kept[s], &recognized[s]) {
            _ if said.names.contains_key(&s) => "nom donné",
            (Some(_), _) => "nom repris",
            (None, Some(_)) => "voix reconnue",
            (None, None) => "sans nom",
        })
        .collect();
    let named: Vec<Option<store::SpeakerName>> = kept.into_iter().zip(recognized).map(|(kept, found)| kept.or(found.map(|(voice, name)| (name, Some(voice))))).collect();
    // Un nom, une personne : les voix du même nom se rejoignent.
    let person = identity::fold(&named, &said.groups);
    let together = |s: usize| (0..count).filter(|&other| person[other] == s).collect::<Vec<_>>();
    let mut report = Vec::new();
    let mut speakers: Vec<store::Speaker> = Vec::new();
    for s in (0..count).filter(|&s| person[s] == s) {
        let voices = together(s);
        let speech_ms: u64 = voices.iter().map(|&s| speech[s]).sum();
        // Le nom dit par l’utilisateur l’emporte, tel qu’il l’a écrit.
        let told = voices.iter().find_map(|s| said.names.get(s).map(|((name, _), _)| name.clone()));
        let name = told.or_else(|| voices.iter().find_map(|&s| named[s].as_ref().map(|(name, _)| name.clone())));
        if speech_ms == 0 && name.is_none() {
            continue;
        }
        let voice = voices.iter().find_map(|&s| named[s].as_ref().and_then(|(_, voice)| voice.clone()));
        // L’empreinte de la voix qui a le plus parlé est la plus sûre.
        let print = voices.iter().copied().filter(|&s| !embedding(s).is_empty()).max_by_key(|&s| (speech[s], std::cmp::Reverse(s))).map(embedding).unwrap_or_default();
        let also: Vec<String> = voices.iter().filter(|&&other| other != s).map(|other| (other + 1).to_string()).collect();
        report.push(format!(
            "locuteur {}{} : {:.1} s, {}{}",
            s + 1,
            if also.is_empty() { String::new() } else { format!(" (et {})", also.join(", ")) },
            speech_ms as f64 / 1000.0,
            how[s],
            name.as_ref().map(|n| format!(" « {n} »")).unwrap_or_default()
        ));
        speakers.push(store::Speaker { speaker: s as i64, name, voice, embedding: print, speech_ms });
    }
    let mut assignments: Vec<(i64, Option<i64>)> = assignments.into_iter().map(|(idx, speaker)| (idx, speaker.map(|s| person[s as usize] as i64))).collect();
    // Les passages corrigés un par un, chez leur personne, créée si elle n’a pas d’autre voix ici.
    for (idx, (name, voice)) in &said.passages {
        let to = match speakers.iter().find(|speaker| speaker.name.as_ref().is_some_and(|known| known.to_lowercase() == name.to_lowercase())) {
            Some(speaker) => speaker.speaker,
            None => {
                let speaker = speakers.iter().map(|speaker| speaker.speaker + 1).max().unwrap_or(0).max(identity::ADDED);
                speakers.push(store::Speaker { speaker, name: Some(name.clone()), voice: voice.clone(), embedding: Vec::new(), speech_ms: 0 });
                speaker
            }
        };
        let length = spans.iter().find(|span| span.idx == *idx).map_or(0, |span| span.end.saturating_sub(span.start));
        let Some((_, from)) = assignments.iter_mut().find(|(known, _)| known == idx) else { continue };
        let from = std::mem::replace(from, Some(to));
        for speaker in &mut speakers {
            if speaker.speaker == to {
                speaker.speech_ms += length;
            }
            if Some(speaker.speaker) == from {
                speaker.speech_ms = speaker.speech_ms.saturating_sub(length);
            }
        }
    }
    store::replace_speakers(&mut db, id, &speakers, &assignments, finished)?;
    // Une voix que l’utilisateur a accepté de garder avant qu’elle soit séparée.
    for (s, ((name, _), mark)) in &said.names {
        let Some(mark) = mark else { continue };
        let speaker = person[*s] as i64;
        let Some(print) = speakers.iter().find(|known| known.speaker == speaker).map(|known| known.embedding.clone()).filter(|print| !print.is_empty()) else { continue };
        let voice = remember_voice(state, &db, id, speaker, name, print)?;
        store::set_speaker(&db, id, speaker, Some(name), Some(&voice))?;
        identity::kept_voice(&db, *mark, &voice)?;
    }
    if finished {
        diarize::journal(&dir(state, id), &format!("Locuteurs enregistrés ({} sur {count}) : {}", speakers.len(), report.join(" ; ")));
        refresh_named_voices(state, &db, id, &speakers)?;
    }
    Ok(())
}

/// À la fin de la séparation d’une réunion : une voix nommée en dernier dans cette réunion prend l’empreinte finale de
/// son locuteur (sur tout le son, plus sûre que celle du direct, prise après quelques secondes). Une voix nommée depuis
/// dans une autre réunion n’est pas touchée : relancer une vieille réunion n’écrase pas un nommage plus récent.
pub(super) fn refresh_named_voices(state: &AppState, db: &rusqlite::Connection, id: &str, speakers: &[store::Speaker]) -> AppResult<()> {
    for mut voice in store::voices(db)?.into_iter().filter(|voice| voice.source_meeting.as_deref() == Some(id)) {
        // Le locuteur qui porte la voix et a le plus parlé (une même voix peut être scindée en deux locuteurs).
        let Some(speaker) = speakers
            .iter()
            .filter(|s| s.voice.as_deref() == Some(voice.id.as_str()) && !s.embedding.is_empty())
            .max_by_key(|s| s.speech_ms)
        else {
            diarize::journal(&dir(state, id), &format!("Empreinte de « {} » gardée : aucun locuteur ne porte plus ce nom.", voice.name));
            continue;
        };
        let mut embedding = speaker.embedding.clone();
        diarize::cluster::normalize(&mut embedding);
        diarize::journal(&dir(state, id), &replaced_line(&voice, &embedding, &format!("empreinte finale du locuteur {}", speaker.speaker + 1)));
        voice.embedding = embedding;
        voice.source_speaker = Some(speaker.speaker);
        store::save_voice(db, &voice)?;
        keep_voice_clip(state, db, &voice.id, id, speaker.speaker, false)?;
    }
    Ok(())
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

/// Le nom proposé à un locuteur d’une nouvelle séparation, et la décision, pour le journal.
#[derive(Clone, Debug, PartialEq)]
pub struct Heir {
    /// `(nom, voix enregistrée)` repris, ou rien.
    pub name: Option<(String, Option<String>)>,
    /// Le locuteur nommé le plus proche et la similarité.
    pub nearest: String,
    pub similarity: f32,
    pub how: &'static str,
}

impl Heir {
    pub(super) fn describe(&self, speaker: usize) -> String {
        format!("locuteur {} : {} « {} » ({:.2})", speaker + 1, self.how, self.nearest, self.similarity)
    }
}

/// Les noms repris par les locuteurs d’une nouvelle séparation, un pour un : les paires locuteur / locuteur nommé
/// les plus proches d’abord, au moins [`diarize::cluster::SAME_SPEAKER`]. Un second locuteur ne reprend un nom déjà
/// donné qu’à partir de [`diarize::cluster::SAME_SPEAKER_AGAIN`] (la même voix scindée) : une autre personne, même
/// proche, ne prend pas le nom de la première. Rend, par locuteur, la décision (le plus proche, même refusé).
pub fn inherit_names(named: &[store::NamedSpeaker], embeddings: &[Vec<f32>], count: usize) -> Vec<Option<Heir>> {
    use diarize::cluster::{cosine, SAME_SPEAKER, SAME_SPEAKER_AGAIN};
    let similarity = |s: usize, n: usize| embeddings.get(s).filter(|e| !e.is_empty()).map(|e| cosine(e, &named[n].2));
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for s in 0..count {
        for n in 0..named.len() {
            if let Some(value) = similarity(s, n).filter(|v| *v >= SAME_SPEAKER) {
                pairs.push((value, s, n));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let heir = |n: usize, value: f32, given: bool, how: &'static str| Heir {
        name: given.then(|| (named[n].0.clone(), named[n].1.clone())),
        nearest: named[n].0.clone(),
        similarity: value,
        how,
    };
    let mut out: Vec<Option<Heir>> = vec![None; count];
    let mut given = vec![false; named.len()];
    for (value, s, n) in pairs {
        if out[s].is_none() && !given[n] {
            given[n] = true;
            out[s] = Some(heir(n, value, true, "nom repris"));
        }
    }
    for (s, slot) in out.iter_mut().enumerate() {
        if slot.is_some() {
            continue;
        }
        let nearest = (0..named.len()).filter_map(|n| similarity(s, n).map(|v| (n, v))).max_by(|a, b| a.1.total_cmp(&b.1));
        *slot = nearest.map(|(n, value)| {
            if value >= SAME_SPEAKER_AGAIN {
                heir(n, value, true, "nom repris une seconde fois (même voix)")
            } else if value >= SAME_SPEAKER {
                heir(n, value, false, "nom déjà donné, non repris ; plus proche")
            } else {
                heir(n, value, false, "aucun nom ; plus proche")
            }
        });
    }
    out
}

/// Les voix enregistrées reconnues parmi les locuteurs : chaque voix va au plus à un locuteur, le plus proche
/// d’abord, au-dessus de `threshold` ([`VOICE_MATCH`], ou [`EXPECTED_VOICE_MATCH`] parmi les personnes présentes).
/// `refused` : les voix que l’utilisateur a refusées à un locuteur. Rend `(voix, nom)` par locuteur.
pub fn recognize(voices: &[store::Voice], embeddings: &[Vec<f32>], threshold: f32, refused: &[(usize, String)]) -> Vec<Option<(String, String)>> {
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (s, embedding) in embeddings.iter().enumerate() {
        for (v, voice) in voices.iter().enumerate() {
            let similarity = diarize::cluster::cosine(embedding, &voice.embedding);
            if similarity >= threshold && !refused.iter().any(|(speaker, refused)| *speaker == s && *refused == voice.id) {
                pairs.push((similarity, s, v));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![None; embeddings.len()];
    let mut used = vec![false; voices.len()];
    for (_, s, v) in pairs {
        if out[s].is_none() && !used[v] {
            used[v] = true;
            out[s] = Some((voices[v].id.clone(), voices[v].name.clone()));
        }
    }
    out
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
    naming::undoable(state, before);
    changed(state, id);
    if remember && !name.is_empty() {
        // Le nom est donné quoi qu’il arrive ; sans empreinte ni modèle sur ce poste, la voix ne se garde pas.
        naming::keep(state, id, speaker).map_err(|error| AppError::new(format!("Le nom est donné, mais la voix n’est pas gardée : {}", error.message)))?;
    }
    get(state, id)
}
