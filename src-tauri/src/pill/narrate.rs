//! Le récit dit à voix haute : une étape après l’autre, tant que la vue le demande.


use super::story::{Hold};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;






use super::story::GLANCE;
use super::{Pill};
use crate::meetings::api::AlfredInMeeting;
use crate::kernel::state::AppState;
use crate::voice::api::{Speaker, Told};

/// La voix dit un récit en ce moment.
pub(super) static VOICED: AtomicBool = AtomicBool::new(false);

/// Après chaque affichage : la voix suit le récit, ou se tait avec lui.
pub(super) fn follow(state: &Arc<AppState>, publish: fn(&AppState, bool)) {
    static PLAYED: Mutex<Option<u64>> = Mutex::new(None);
    let live = super::live_session::active();
    let cue = {
        let mut pill = super::pill();
        if let Some(tale) = &mut pill.tale {
            tale.gaps = live;
        }
        pill.tale_cue()
    };
    if std::mem::replace(&mut *PLAYED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), cue) == cue {
        return;
    }
    let state = state.clone();
    super::background(async move {
        if VOICED.load(Ordering::SeqCst) {
            super::ties::stop_voice().await;
        }
        let Some(run) = cue else { return };
        play(
            run,
            super::pill,
            || publish(&state, false),
            |phrase, title, conversation, voice, started| {
                let state = state.clone();
                async move {
                    let source = crate::kernel::i18n::tr(&crate::kernel::i18n::fr(format!("Récit : {title}")));
                    // Les mots d’un récit se lisent à l’écran : aucune trace par étape.
                    let aloud = super::pill().tale.as_ref().is_some_and(|tale| tale.aloud) || super::request::asked_aloud(&conversation);
                    let speaker = Speaker { source: Some(source), written: true, voice, aloud, ..Speaker::of_reply(&state, &conversation) };
                    VOICED.store(true, Ordering::SeqCst);
                    super::heard_over::saying(&phrase);
                    let told = say_step(&state, &phrase, &speaker, started, publish).await;
                    super::heard_over::said();
                    VOICED.store(false, Ordering::SeqCst);
                    told
                }
            },
        )
        .await;
    });
}

/// Après une voix coupée par un bruit, sans phrase : le récit repart.
pub(super) const NOTHING_SAID: Duration = Duration::from_secs(6);

/// La voix d’une étape, avec ce que l’enregistrement en cours demande. Au casque, en conversation continue, le micro
/// reste entendu et un début de parole coupe la voix. Sur des haut-parleurs, rien n’est masqué (`heard_over`). Dans
/// une réunion où il demande le récit, l’enregistrement écrit du silence, comme pour « Dire ».
pub(super) async fn say_step(state: &Arc<AppState>, phrase: &str, speaker: &Speaker, started: oneshot::Sender<()>, publish: fn(&AppState, bool)) -> Told {
    let live = super::live_session::active();
    let headset = live && super::live_session::load(state).barge_in && crate::kernel::blocking::run(|| state.port::<dyn crate::voice::api::Microphone>().headset());
    let meeting = state.port::<dyn AlfredInMeeting>();
    let started_mask = (headset || speaker.aloud && !live).then(|| meeting.speech_starts(phrase, headset).ok()).flatten();
    let masked = started_mask.is_some();
    let barge = started_mask.flatten();
    let (voiced, mut heard) = oneshot::channel();
    let voice = state.port::<dyn crate::voice::api::Speech>();
    let saying = voice.tell(state, phrase, speaker, voiced);
    tokio::pin!(saying);
    let interrupted = async {
        if let Some(barge) = barge {
            if barge.await.is_ok() {
                return;
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::pin!(interrupted);
    let mut started = Some(started);
    let told = loop {
        tokio::select! {
            told = &mut saying => break told,
            Ok(()) = &mut heard, if started.is_some() => {
                if masked {
                    meeting.speech_heard();
                }
                if let Some(started) = started.take() {
                    let _ = started.send(());
                }
            }
            _ = &mut interrupted => {
                super::pill().tale_barged();
                publish(state, false);
                let state = state.clone();
                super::background(async move {
                    tokio::time::sleep(NOTHING_SAID).await;
                    super::pill().tale_goes_on();
                    publish(&state, false);
                });
                break Told::Stopped;
            }
        }
    };
    if masked {
        meeting.speech_ends();
    }
    told
}

/// Entre deux phrases d’un récit écouté : assez pour que l’enregistreur coupe.
pub(super) const HEARD_BREATH: Duration = Duration::from_millis(1_000);

/// Joue une étape, puis passe à la suivante. `say` : la voix ; elle prévient quand elle se fait entendre.
pub(super) async fn play<P, V, F>(run: u64, pill: P, show: impl Fn(), say: V)
where
    P: Fn() -> crate::kernel::held::Guard<'static, Pill>,
    V: FnOnce(String, String, String, Option<String>, oneshot::Sender<()>) -> F,
    F: std::future::Future<Output = Told>,
{
    let current = || pill().tale_cue() == Some(run);
    let since = Instant::now();
    while since.elapsed() < SETTLE || (!pill().tale_opened() && since.elapsed() < OPENS_WITHIN) {
        tokio::time::sleep(TICK).await;
        if !current() {
            return;
        }
    }
    // La vidéo de l’étape se regarde déjà : ses mots sont passés.
    if pill().tale.as_ref().is_some_and(|tale| tale.run == run && tale.watching) {
        return watch(run, pill, show).await;
    }
    let Some((phrase, title, conversation, voice, film)) = ({
        let pill = pill();
        pill.tale().filter(|tale| tale.run == run).and_then(|tale| {
            let question = pill.question(&tale.of).ok()?;
            let voice = tale.step().voice.as_ref().map(|voice| voice.id.clone());
            Some((tale.part().to_string(), question.question.clone(), question.conversation.clone(), voice, tale.step().film))
        })
    }) else {
        return;
    };
    // Une vidéo sans mots part tout de suite.
    if film && phrase.is_empty() {
        return watch(run, pill, show).await;
    }
    let told = if phrase.is_empty() {
        Told::Silent
    } else {
        let (heard, starts) = oneshot::channel();
        let begins = async {
            if starts.await.is_ok() && pill().tale_begins(run, false).is_some() {
                show();
            }
        };
        tokio::join!(say(phrase, title, conversation, voice, heard), begins).0
    };
    match told {
        Told::Whole => pill().tale_measured(run),
        // Un appel, ou une voix éteinte : les mots continuent seuls.
        Told::Silent => {
            let muted = !pill().tale_of(run).is_some_and(|tale| tale.rest().is_empty());
            let Some(left) = pill().tale_begins(run, muted) else { return };
            show();
            let since = Instant::now();
            while since.elapsed() < left {
                tokio::time::sleep(TICK).await;
                if !current() {
                    return;
                }
            }
        }
        // Coupé par des mots entendus, le récit est déjà en attente : `tale_of` ne le rend plus.
        Told::Stopped => {
            if let Some(tale) = pill().tale_of(run) {
                tale.pause(Hold::Asked);
            }
            return show();
        }
    }
    let gaps = pill().tale.as_ref().is_some_and(|tale| tale.gaps);
    tokio::time::sleep(if gaps { HEARD_BREATH } else { BREATH }).await;
    let films = {
        let pill = pill();
        // Une phrase à la fois en conversation : la vidéo attend la dernière.
        pill.tale().is_some_and(|tale| tale.run == run && tale.step().film && tale.said + tale.part().len() >= tale.step().say.len())
    };
    if films {
        return watch(run, pill, show).await;
    }
    let moved = pill().tale_next(run);
    if moved {
        show();
    }
}

/// La vidéo d’une étape : le récit attend sa fin, puis passe à la suivante. Absente ou illisible, sa fiche reste le
/// temps d’un coup d’œil.
pub(super) async fn watch<P>(run: u64, pill: P, show: impl Fn())
where
    P: Fn() -> crate::kernel::held::Guard<'static, Pill>,
{
    if pill().tale_films(run) {
        show();
        let since = Instant::now();
        loop {
            tokio::time::sleep(TICK).await;
            let waits = {
                let pill = pill();
                if pill.tale_cue() != Some(run) {
                    return;
                }
                !pill.media_over() && (pill.media_opened() || since.elapsed() < OPENS_WITHIN)
            };
            if !waits {
                break;
            }
        }
        if pill().media_failed() {
            tokio::time::sleep(Duration::from_secs_f32(GLANCE)).await;
        }
    }
    if pill().tale_next(run) {
        show();
    }
}

/// Une touche tenue passe dix pages : la voix n’en commence qu’une.
pub(super) const SETTLE: Duration = Duration::from_millis(300);

/// Entre deux étapes.
pub(super) const BREATH: Duration = Duration::from_millis(450);

pub(super) const TICK: Duration = Duration::from_millis(100);

/// Un document qui ne s’ouvre pas n’arrête pas le récit.
pub(super) const OPENS_WITHIN: Duration = Duration::from_secs(15);
