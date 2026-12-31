//! Séparer les voix : pendant l’enregistrement, à sa fin, et à la demande, avec ce que l’utilisateur dit des présents.

use super::*;

/// Après l’enregistrement ou l’import : séparation des voix, puis réunion prête. `live` : la séparation faite pendant
/// l’enregistrement, que la dernière passe complète.
pub(super) async fn finish(state: Arc<AppState>, id: String, live: Option<LiveVoices>) {
    live::forget_level(&id);
    let language = settings(&state).map(|s| s.language).unwrap_or_else(|_| "fr".into());
    let live = match live {
        Some(task) => task.await.ok().flatten(),
        None => None,
    };
    set_status(&state, &id, "diarizing", None);
    if let Err(error) = run_diarization(&state, &id, &language, live).await {
        add_notice(&state, &id, &crate::kernel::i18n::fr(format!("Voix non séparées : {}", error.message)));
    }
    if let Err(error) = db(&state).and_then(|db| identity::drop_prints(&db, &id)) {
        log::warn!("Réunion {id} : empreintes non effacées ({})", error.message);
    }
    activity().busy.remove(&id);
    set_status(&state, &id, "ready", None);
}

pub(super) async fn run_diarization(state: &Arc<AppState>, id: &str, language: &str, live: Option<diarize::Live>) -> AppResult<()> {
    let wav = audio_path(state, id);
    if audio_file::samples(&wav) < SAMPLE_RATE * 2 {
        diarize::release();
        return Ok(());
    }
    let notifier = state.clone();
    let key = id.to_string();
    let progress = move |done: f32| {
        activity().busy.insert(key.clone(), done);
        live::emit(&notifier, CHANGED, json!({ "id": key, "progress": done }));
    };
    let started = Instant::now();
    let participants = {
        let state = state.clone();
        let key = id.to_string();
        blocking(&state, move |state| known_participants(&*db(state)?, &key)).await.unwrap_or(None)
    };
    // Séparée pendant l’enregistrement : il ne reste que les dernières fenêtres à calculer, puis tout est regroupé à
    // neuf. Les noms donnés suivent leur voix (`Names::Inherit`).
    let result = match live {
        Some(mut live) => {
            progress(0.5);
            live.set_participants(participants);
            tokio::task::spawn_blocking(move || live.finish()).await.map_err(|_| AppError::new("Séparation des voix interrompue.")).and_then(|result| result)
        }
        None => providers::diarizer(state, language).await?.diarize(&wav, participants, &progress).await,
    };
    diarize::release();
    let diarization = result?;
    log::info!("Réunion {id} : voix séparées en {:.1} s ({} locuteurs)", started.elapsed().as_secs_f64(), diarization.embeddings.len().max(diarization.turns.iter().map(|t| t.speaker + 1).max().unwrap_or(0)));
    let transcriber = async {
        let settings = settings(state)?;
        providers::transcriber(state, language, || local_transcriber(state, &settings)).await.map(|(transcriber, _)| transcriber)
    };
    split_and_apply(state, id, diarization, transcriber, Names::Inherit).await?;
    settle_people(state, id).await
}

/// Ne garde que les personnes (voir [`people`]) : l’empreinte de chaque passage d’une voix sans nom est prise pour le
/// rendre à qui l’a dit.
pub(crate) async fn settle_people(state: &Arc<AppState>, id: &str) -> AppResult<()> {
    let state = state.clone();
    let id = id.to_string();
    let done = tokio::task::spawn_blocking(move || {
        let wav = audio_path(&state, &id);
        let print = |track: Option<usize>, start: u64, end: u64| {
            diarize::print(&state, &wav, track, &[[start * SAMPLE_RATE / 1000, end * SAMPLE_RATE / 1000]]).unwrap_or_default()
        };
        keep_people(&state, &id, Some(&print))
    })
    .await
    .map_err(|_| AppError::new("Séparation des voix interrompue."))?;
    diarize::release();
    done
}

/// Sous cette durée, un passage n’a pas d’empreinte sûre.
pub(super) const PRINT_MS: u64 = 1_000;

/// L’empreinte de la voix d’un passage : sa piste, son début et sa fin (ms).
pub(super) type PrintOf<'a> = &'a dyn Fn(Option<usize>, u64, u64) -> Vec<f32>;

/// `print` : absent pendant l’enregistrement, où seules les voix sans parole sont écartées.
pub(crate) fn keep_people(state: &AppState, id: &str, print: Option<PrintOf<'_>>) -> AppResult<()> {
    let (mut rows, voices, segments, spans) = {
        let db = db(state)?;
        let saved = store::voices(&db)?;
        let (mut rows, mut voices) = (Vec::new(), Vec::new());
        for speaker in store::speakers(&db, id)? {
            let Some(number) = speaker["speaker"].as_i64().filter(|number| *number >= 0) else { continue };
            let named = speaker["named"] == true;
            let voice = speaker["voice"].as_str().map(str::to_string);
            let embedding = voice_print(&db, id, number)?.unwrap_or_default();
            let kept = voice.as_ref().and_then(|voice| saved.iter().find(|known| known.id == *voice)).map(|known| known.embedding.clone());
            voices.push(people::Voice { speaker: number, named, prints: std::iter::once(embedding.clone()).chain(kept).filter(|print| !print.is_empty()).collect() });
            rows.push(store::Speaker {
                speaker: number,
                name: named.then(|| speaker["name"].as_str().unwrap_or_default().to_string()),
                voice,
                embedding,
                speech_ms: speaker["speechMs"].as_u64().unwrap_or(0),
            });
        }
        (rows, voices, store::segments(&db, id)?, store::segment_spans(&db, id)?)
    };
    // Sans passage transcrit, rien ne dit qui parle : les voix restent.
    if voices.is_empty() || segments.is_empty() {
        return Ok(());
    }
    let someone = voices.iter().any(|voice| voice.named);
    let passages: Vec<people::Passage> = segments
        .iter()
        .filter_map(|segment| {
            let idx = segment["idx"].as_i64()?;
            let speaker = segment["speaker"].as_i64();
            if speaker.is_some_and(|speaker| speaker < 0) {
                return None;
            }
            let span = spans.iter().find(|span| span.idx == idx)?;
            let unnamed = voices.iter().any(|voice| Some(voice.speaker) == speaker && !voice.named);
            // Le calcul se fait hors du verrou de la base.
            let print = print
                .filter(|_| someone && unnamed && span.end.saturating_sub(span.start) >= PRINT_MS)
                .map_or_else(Vec::new, |print| print(span.track, span.start, span.end));
            Some(people::Passage { idx, speaker, words: segment["text"].as_str().unwrap_or_default().split_whitespace().count(), print })
        })
        .collect();
    let settled = people::settle(&voices, &passages);
    if settled == people::Settled::default() {
        return Ok(());
    }
    let mut assignments: Vec<(i64, Option<i64>)> = passages.iter().map(|passage| (passage.idx, passage.speaker)).collect();
    for (idx, to) in &settled.moved {
        let Some((_, from)) = assignments.iter_mut().find(|(known, _)| known == idx) else { continue };
        let length = spans.iter().find(|span| span.idx == *idx).map_or(0, |span| span.end.saturating_sub(span.start));
        let from = std::mem::replace(from, *to);
        for row in &mut rows {
            if Some(row.speaker) == *to {
                row.speech_ms += length;
            }
            if Some(row.speaker) == from {
                row.speech_ms = row.speech_ms.saturating_sub(length);
            }
        }
    }
    rows.retain(|row| !settled.dropped.contains(&row.speaker));
    if print.is_some() {
        diarize::journal(&dir(state, id), &format!("Personnes : {} passages rattachés, {} voix sans parole écartées", settled.moved.len(), settled.dropped.len()));
    }
    store::replace_speakers(&mut *db(state)?, id, &rows, &assignments, false)?;
    Ok(())
}

/// Coupe les passages où un autre locuteur parle (voir [`split_at_speaker_changes`]), puis attribue les locuteurs.
/// Le transcripteur n’est créé que si un passage est à couper.
pub(super) async fn split_and_apply(
    state: &Arc<AppState>,
    id: &str,
    diarization: Diarization,
    transcriber: impl std::future::Future<Output = AppResult<Arc<dyn Transcriber>>>,
    names: Names,
) -> AppResult<()> {
    let plan = split_plan(&*db(state)?, id, &diarization)?;
    if !plan.is_empty() {
        match transcriber.await {
            Ok(transcriber) => split_at_speaker_changes(state, id, plan, transcriber.as_ref()).await,
            Err(error) => log::warn!("Réunion {id} : passages non redécoupés, transcription indisponible ({})", error.message),
        }
    }
    let state = state.clone();
    let id = id.to_string();
    tokio::task::spawn_blocking(move || apply_diarization(&state, &id, &diarization, names, true)).await.map_err(|_| AppError::new("Séparation des voix interrompue."))?
}

/// Les passages à couper : `(numéro, piste, morceaux (début, fin) en ms)`.
pub(super) type SplitPlan = Vec<(i64, Option<usize>, Vec<(u64, u64)>)>;

/// Les pistes d’un passage : le son entier, le micro, le son du système.
pub(super) const TRACKS: [Option<usize>; 3] = [None, Some(diarize::MIC), Some(diarize::SYSTEM)];

/// Les passages à couper, du dernier au premier (une coupe renumérote ceux qui suivent).
pub(super) fn split_plan(db: &crate::kernel::Base, id: &str, diarization: &Diarization) -> AppResult<SplitPlan> {
    let turns = TRACKS.map(|track| diarization.turns_on(track));
    let mut plan: SplitPlan = store::segment_spans(db, id)?
        .into_iter()
        .filter_map(|store::Span { idx, start, end, track }| {
            let pieces = diarize::cluster::pieces(&turns[track.map_or(0, |t| t + 1)], start as f64 / 1000.0, end as f64 / 1000.0, diarize::cluster::MIN_SPLIT_SPEECH);
            let ms: Vec<(u64, u64)> = pieces.iter().map(|(a, b, _)| ((a * 1000.0).round() as u64, (b * 1000.0).round() as u64)).collect();
            (ms.len() > 1).then(|| {
                // Les bornes extrêmes restent celles du passage, au milliseconde près.
                let mut ms = ms;
                ms[0].0 = start;
                ms.last_mut().expect("deux morceaux").1 = end;
                (idx, track, ms)
            })
        })
        .collect();
    plan.sort_by_key(|(idx, ..)| std::cmp::Reverse(*idx));
    Ok(plan)
}

/// Le dernier tour du modèle peut s’arrêter un peu avant la fin du dernier mot d’un passage qu’il a pourtant entendu.
pub(super) const HEARD_SLACK: f64 = 0.5;

/// La séparation a entendu tous les mots d’un passage : `heard`, la fin de son dernier tour (secondes).
pub(super) fn heard_all(words: &[Word], heard: f64) -> bool {
    words.last().is_some_and(|word| word.1 as f64 / 1000.0 <= heard + HEARD_SLACK)
}

fn split_passage(db: &mut crate::kernel::Base, id: &str, idx: i64, parts: &[(u64, u64, String)]) -> AppResult<()> {
    store::split_segment(db, id, idx, parts)?.then_some(()).ok_or_else(|| AppError::new("Ce passage n’existe plus."))
}

/// Coupe aux mots les passages dits par plusieurs voix, du dernier au premier (une coupe renumérote ceux qui suivent).
/// Un passage pas entendu jusqu’au bout attend : une coupe ne se défait pas. Rend le nombre de passages coupés.
/// En direct, c’est la seule coupe ; à la fin, les morceaux retranscrits ne laissent que les répliques courtes.
pub(super) fn cut_at_words(db: &mut crate::kernel::Base, id: &str, turns: &[Vec<providers::Turn>; 3], heard: f64, finished: bool) -> AppResult<usize> {
    let timed = store::segment_words(db, id)?;
    let mut cut = 0;
    for store::Span { idx, start, end, track } in store::segment_spans(db, id)?.into_iter().rev() {
        let Some(words) = timed.get(&idx).filter(|words| heard_all(words, heard)) else { continue };
        let parts = words::pieces(&turns[track.map_or(0, |t| t + 1)], words, start, end, finished);
        if !parts.is_empty() {
            split_passage(db, id, idx, &parts)?;
            cut += 1;
        }
    }
    Ok(cut)
}

/// Un passage transcrit d’un bloc (4 à 25 s, coupé sur les silences) peut contenir plusieurs voix : il prendrait
/// celle qui parle le plus et effacerait les autres. Chaque morceau d’un passage à couper est retranscrit depuis le
/// son, et le passage est remplacé par ses morceaux. Si un morceau ne se transcrit pas, le passage reste entier :
/// aucun texte n’est perdu. Un morceau qui ne rend aucun texte garde les mots que le passage avait à ce moment-là ;
/// sans eux, il rejoint le morceau voisin.
pub(super) async fn split_at_speaker_changes(state: &Arc<AppState>, id: &str, plan: SplitPlan, transcriber: &dyn Transcriber) {
    let folder = dir(state, id);
    let language = language_of(state);
    let mut split = 0;
    'passages: for (idx, track, pieces) in plan {
        let original = db(state).and_then(|db| store::words_of(&db, id, idx)).unwrap_or_default();
        let mut parts: Vec<(u64, u64, String)> = Vec::with_capacity(pieces.len());
        let mut timed: Vec<Vec<Word>> = Vec::with_capacity(pieces.len());
        for (start, end) in pieces {
            let path = folder.clone();
            let samples = match tokio::task::spawn_blocking(move || read_track(&path, track, start * SAMPLE_RATE / 1000, end * SAMPLE_RATE / 1000)).await {
                Ok(Ok(samples)) => samples,
                _ => continue 'passages,
            };
            match transcriber.transcribe_timed(samples).await {
                Ok(heard) => {
                    let mut text = heard.text.trim().to_string();
                    let silent = text.is_empty() || chunker::is_hallucination(&text) || chunker::is_noise(&text, &language, heard.sure);
                    let said = if silent {
                        let within = |word: &&Word| (start..end).contains(&((word.0 + word.1) / 2));
                        let said: Vec<Word> = original.iter().filter(within).cloned().collect();
                        text = said.iter().map(|word| word.2.as_str()).collect::<Vec<_>>().join(" ");
                        said
                    } else {
                        words::placed(&text, heard.words, start)
                    };
                    match parts.last_mut() {
                        // Ni texte ni mot : le temps du morceau revient au précédent (ou au suivant, pour le premier).
                        Some(last) if text.is_empty() => last.1 = end,
                        Some(last) if last.2.is_empty() => {
                            *last = (last.0, end, text);
                            *timed.last_mut().expect("un morceau") = said;
                        }
                        _ => {
                            parts.push((start, end, text));
                            timed.push(said);
                        }
                    }
                }
                Err(error) => {
                    log::warn!("Réunion {id} : passage {idx} gardé entier, morceau non transcrit ({error})");
                    continue 'passages;
                }
            }
        }
        if parts.len() < 2 || parts.iter().any(|part| part.2.is_empty()) {
            continue;
        }
        let written = db(state).and_then(|mut db| {
            split_passage(&mut db, id, idx, &parts)?;
            timed.iter().enumerate().try_for_each(|(i, words)| store::set_segment_words(&db, id, idx + i as i64, words))
        });
        match written {
            Ok(()) => split += 1,
            Err(error) => log::warn!("Réunion {id} : passage {idx} non redécoupé ({})", error.message),
        }
    }
    if split > 0 {
        log::info!("Réunion {id} : {split} passages redécoupés aux changements de locuteur");
    }
}

/// La séparation des voix pendant l’enregistrement, rendue à l’arrêt pour que la séparation finale la complète.
pub(super) type LiveVoices = tokio::task::JoinHandle<Option<diarize::Live>>;

/// Intervalle entre deux passes de la séparation en direct : une voix nouvelle est signalée 27 à 42 s après avoir
/// commencé à parler (Nemotron rend les tours par blocs de 27 s).
pub(super) const LIVE_EVERY: Duration = Duration::from_secs(15);

/// La séparation des voix suit-elle l’enregistrement ? Sur ce poste seulement, modèle installé : un service distant
/// ne rend pas d’empreinte pour relier ses passes.
pub(super) async fn local_diarization(state: &Arc<AppState>) -> bool {
    matches!(state.port::<dyn Engines>().resolve(state, Capability::Diarization).await, Ok(Provider::Local))
        && diarize::installed(state)
}

/// Sépare les voix au fil de l’enregistrement : à chaque passe, chaque passage reçoit son locuteur et la page relit
/// la réunion (`changed` avec `speakers`) ; un locuteur sans nom est une voix à nommer. Rend la séparation à l’arrêt ;
/// `None` après une panne, et la séparation finale reprend alors tout le son.
pub(super) async fn diarize_live(state: Arc<AppState>, id: String, stop: Arc<AtomicBool>) -> Option<diarize::Live> {
    let mut live = diarize::Live::new(state.clone(), audio_path(&state, &id));
    loop {
        let wake = Instant::now() + LIVE_EVERY;
        while Instant::now() < wake {
            if stop.load(Ordering::SeqCst) {
                return Some(live);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        // Le nombre de participants peut être donné pendant l’enregistrement.
        let (state2, id2) = (state.clone(), id.clone());
        let participants = blocking(&state2, move |state| known_participants(&*db(state)?, &id2)).await.unwrap_or(None);
        live.set_participants(participants);
        let (back, result) = tokio::task::spawn_blocking(move || {
            let result = live.advance();
            (live, result)
        })
        .await
        .ok()?;
        live = back;
        match result {
            Ok(Some(diarization)) => {
                let (state2, id2) = (state.clone(), id.clone());
                let applied = tokio::task::spawn_blocking(move || {
                    apply_diarization(&state2, &id2, &diarization, Names::KeepNumbers, false)?;
                    keep_people(&state2, &id2, None)
                });
                match applied.await {
                    Ok(Ok(())) => {
                        live::emit(&state, CHANGED, json!({ "id": id, "speakers": true }));
                        state.port::<dyn MeetingScreen>().meeting_changed(&state, &id);
                    }
                    Ok(Err(error)) => log::warn!("Réunion {id} : voix en direct non enregistrées ({})", error.message),
                    Err(_) => return None,
                }
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("Réunion {id} : séparation des voix en direct arrêtée ({}), elle se fera à la fin", error.message);
                return None;
            }
        }
    }
}

/// Relance la séparation des voix d’une réunion terminée.
pub(super) fn rediarize(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    valid_id(id)?;
    let meeting = meeting_of(&*db(state)?, id)?;
    if activity().busy.contains_key(id) {
        return Err(AppError::new("Cette réunion est encore en cours de traitement."));
    }
    if meeting["status"] == "failed" {
        return Err(AppError::new("Cette réunion n’a pas de son exploitable."));
    }
    activity().busy.insert(id.to_string(), 0.0);
    if let Ok(db) = db(state) {
        let _ = store::set_notice(&db, id, None);
    }
    crate::kernel::blocking::spawn(finish(state.clone(), id.to_string(), None));
    Ok(meeting)
}

/// Plus grand nombre de participants accepté.
pub(super) const MAX_PARTICIPANTS: u32 = 20;

pub(super) fn check_participants(count: Option<u32>) -> AppResult<()> {
    match count {
        Some(count) if !(1..=MAX_PARTICIPANTS).contains(&count) => {
            Err(AppError::new(format!("Le nombre de participants va de 1 à {MAX_PARTICIPANTS}.")))
        }
        _ => Ok(()),
    }
}

/// Les personnes présentes : des voix enregistrées, chacune une fois. Une voix inconnue est refusée.
pub(super) fn check_people(db: &crate::kernel::Base, people: Vec<String>) -> AppResult<Vec<String>> {
    let known: Vec<String> = store::voices(db)?.into_iter().map(|voice| voice.id).collect();
    let mut out: Vec<String> = Vec::new();
    for person in people {
        if !known.contains(&person) {
            return Err(AppError::new("Cette voix n’est pas enregistrée : choisissez parmi les voix connues."));
        }
        if !out.contains(&person) {
            out.push(person);
        }
    }
    Ok(out)
}

/// Ce que l’utilisateur dit d’une réunion pour guider la séparation des voix.
pub(super) enum Hint {
    Participants(Option<u32>),
    People(Vec<String>),
}

/// Donne le nombre de participants (`None` l’oublie : la séparation ne rend pas plus de locuteurs) ou les personnes
/// présentes (vide : rien de dit). Une réunion prête est séparée de nouveau ; pendant l’enregistrement, la passe
/// suivante en tient compte.
pub(super) async fn set_hint(state: &Arc<AppState>, id: String, hint: Hint) -> AppResult<Value> {
    if let Hint::Participants(count) = &hint {
        check_participants(*count)?;
    }
    let key = id.clone();
    let meeting = blocking(state, move |state| {
        valid_id(&key)?;
        let db = db(state)?;
        match hint {
            Hint::Participants(count) => still_there(store::set_participants(&db, &key, count)?)?,
            Hint::People(people) => {
                let people = check_people(&db, people)?;
                still_there(store::set_people(&db, &key, &people)?)?;
            }
        }
        meeting_of(&db, &key)
    })
    .await?;
    if meeting["status"] == "ready" && !activity().busy.contains_key(&id) {
        rediarize(state, &id)?;
    }
    changed(state, &id);
    blocking(state, move |state| get(state, &id)).await
}
