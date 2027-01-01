//! La dictée de la pastille : de l’appui sur le raccourci au texte envoyé.

use crate::kernel::state::AppState;
use crate::voice::api::vad::Endpointer;
use crate::voice::api::vad::Endpointing;
use crate::voice::api::vad::VadEvent;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;
use super::{Agents, Effect, Phase, Pill, background, gestures, lessons, live, meeting, pill, run, shared, shortcut, toggle_agents, voice_request, publish, send};
use crate::voice::api::Microphone;
use crate::meetings::api::Recording;

/// Relevé du micro pendant la dictée mains libres (AP-41).
const SILENCE_TICK: Duration = Duration::from_millis(50);
/// Attente au plus de la fin d’une conversation vocale ou d’une réponse en réunion, avant d’ouvrir le micro.
const FREE_AFTER: Duration = Duration::from_secs(2);
/// Sans parole pendant ce temps après un appui court, le micro se ferme (AP-41).
pub(super) const NO_SPEECH_MS: u32 = 8_000;

/// Événement d’un raccourci global (plugin `global-shortcut`).
pub fn on_shortcut(slot: shortcut::Slot, pressed: bool) {
    let Some(state) = shared() else { return };
    if pressed && matches!(slot, shortcut::Slot::Pill | shortcut::Slot::Dictate) {
        prepare_to_hear(&state);
    }
    match slot {
        shortcut::Slot::Pill | shortcut::Slot::Dictate => on_talk(&state, slot, pressed),
        // Chaque raccourci fait toujours la même chose (AP-71) : ce qui tourne lui laisse la place.
        shortcut::Slot::Write if pressed => {
            stop_running();
            write(&state);
        }
        // Un second appui arrête.
        shortcut::Slot::Live if pressed => {
            if !live::stop() {
                meeting::stop();
                live::start(&state);
            }
        }
        shortcut::Slot::Bar if pressed => toggle_agents(&state),
        // « Répondre en réunion » (AP-13) : un appui lance la recherche, un second l’annule.
        shortcut::Slot::Meeting if pressed => {
            if pill().is_hands_free() {
                cancel_listening(&state);
            }
            meeting::toggle(&state);
        }
        _ => {}
    }
}

/// Finit la réponse en réunion (AP-13), si elle tourne. La conversation continue est un enregistrement : dicter ou
/// écrire ne la finit pas.
fn stop_running() -> bool {
    meeting::stop()
}

/// Les raccourcis qui dictent (AP-2, AP-34, AP-71) : maintenu, relâcher envoie ; un appui court ouvre le micro, un second
/// envoie.
fn on_talk(state: &Arc<AppState>, slot: shortcut::Slot, pressed: bool) {
    let gesture = shortcut::gesture(slot, pressed, std::time::Instant::now());
    // Dictée mains libres : un appui l’envoie.
    if gesture == shortcut::Gesture::Start && pill().is_hands_free() {
        shortcut::swallow_release(slot);
        send_dictation(state);
        return;
    }
    match gesture {
        shortcut::Gesture::Start => {
            // La conversation vocale ou la réponse en réunion laisse la place à la dictée.
            stop_running();
            // Dès l’appui, avant même que le micro d’Alfred s’ouvre : la réunion en cours n’écrit pas ces mots.
            state.port::<dyn Recording>().dictation(true);
            {
                let mut pill = pill();
                pill.dictated_by = slot;
                pill.start_listening();
            }
            publish(state, false);
            let state = state.clone();
            background(async move {
                // Une nouvelle dictée coupe la voix d’Alfred tout de suite (AP-11).
                super::ties::stop_voice().await;
                // Pris avant l’attente : un relâchement, ou un second appui, passe après l’ouverture du micro.
                let _voice = voice_lock().lock().await;
                wait_until_free().await;
                if let Err(error) = state.port::<dyn Microphone>().listen(&state, crate::voice::api::PILL_OWNER).await {
                    state.port::<dyn Recording>().dictation(false);
                    let generation = pill().generation;
                    pill().failed(generation, None, &error.message, None);
                    publish(&state, false);
                }
            });
        }
        shortcut::Gesture::Hold => send_dictation(state),
        shortcut::Gesture::Tap => {
            pill().keep_listening();
            publish(state, false);
            close_unspoken(state);
        }
        shortcut::Gesture::Ignore => {}
    }
}

/// La réponse en réunion rend le micro et la voix en quelques instants.
async fn wait_until_free() {
    let asked = std::time::Instant::now();
    while meeting::active() && asked.elapsed() < FREE_AFTER {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Appui court (AP-71) : le micro reste ouvert jusqu’au second appui. Personne ne parle : il se ferme, rien ne part.
fn close_unspoken(state: &Arc<AppState>) {
    let generation = pill().generation;
    let state = state.clone();
    background(async move {
        let settings = live::load(&state);
        let mut vad = Endpointer::new(Endpointing { idle_ms: NO_SPEECH_MS, ..settings.endpointing() });
        let mut sink = None;
        let mut read = 0;
        loop {
            tokio::time::sleep(SILENCE_TICK).await;
            {
                let pill = pill();
                if pill.generation != generation || !pill.is_hands_free() {
                    return;
                }
            }
            // Le micro peut s’ouvrir après le relâchement (modèle à charger).
            if sink.is_none() {
                sink = state.port::<dyn Microphone>().ear(&state, crate::voice::api::PILL_OWNER).await;
            }
            let Some(sink) = &sink else { continue };
            let samples = sink.since(read);
            read += samples.len();
            match silence_verdict(&vad.push(&samples)) {
                Silence::Wait => {}
                Silence::Spoken => return,
                Silence::Close => {
                    let closed = pill().close_unheard(generation);
                    if closed {
                        publish(&state, false);
                        cancel_listening(&state);
                    }
                    return;
                }
            }
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Silence {
    Wait,
    /// L’utilisateur parle : lui seul finit sa dictée.
    Spoken,
    Close,
}

pub(super) fn silence_verdict(events: &[VadEvent]) -> Silence {
    if events.iter().any(|event| matches!(event, VadEvent::Started | VadEvent::Utterance(_))) {
        Silence::Spoken
    } else if events.contains(&VadEvent::Idle) {
        Silence::Close
    } else {
        Silence::Wait
    }
}

/// Finit la dictée et envoie ce qui a été dit.
pub(super) fn send_dictation(state: &Arc<AppState>) {
    {
        let mut pill = pill();
        if pill.phase != Phase::Listening {
            return;
        }
        pill.took = false;
        pill.phase = Phase::Thinking;
        pill.transcribing = true;
    }
    let generation = pill().generation;
    publish(state, false);
    let state = state.clone();
    background(async move {
        // Le verrou ne couvre que le micro : pendant une transcription longue, un nouvel appui l’ouvre tout de suite.
        let heard = {
            let _voice = voice_lock().lock().await;
            state.port::<dyn Microphone>().finish(&state, crate::voice::api::PILL_OWNER).await
        };
        let said = match heard {
            Ok(heard) => heard.text().await,
            Err(error) => Err(error),
        };
        match said {
            Ok(text) => {
                let heard = gestures::understand(&state, &text).await;
                let (mut effect, newer) = pill().route_said(&text, heard.as_ref(), generation);
                lessons::learn_later(&state);
                voice_request(&mut effect);
                match effect {
                    // La réponse de ces mots-là viendra en compte rendu, quand la pastille sera libre.
                    Effect::Send { conversation, text, question, contexts, said } if newer => {
                        publish(&state, false);
                        send(&state, generation, conversation, text, question, contexts, said).await;
                    }
                    _ => run(&state, effect).await,
                }
            }
            // Le micro n’a pas pu s’ouvrir : la panne est déjà dite par l’appui.
            Err(_) if matches!(pill().phase, Phase::Failed { .. }) => pill().transcribing = false,
            Err(error) => {
                pill().transcribing = false;
                pill().failed(generation, None, &error.message, None);
                publish(&state, false);
            }
        }
    });
}

/// La dictée ne peut pas aboutir (modèle qui ne se charge pas, micro muet) : le micro se ferme, la pastille le dit.
pub(crate) async fn listening_failed(state: &Arc<AppState>, message: &str) {
    let _voice = voice_lock().lock().await;
    let generation = {
        let pill = pill();
        if pill.phase != Phase::Listening {
            return;
        }
        pill.generation
    };
    let _ = state.port::<dyn Microphone>().cancel(state, crate::voice::api::PILL_OWNER).await;
    pill().failed(generation, None, message, None);
    publish(state, false);
}

/// L’utilisateur commence à parler ou à écrire, par n’importe quel chemin : Laya et la recherche se chargent pendant ce
/// temps (AP-91, AP-120). Sa demande ne les attendra pas.
pub(super) fn prepare_to_hear(state: &Arc<AppState>) {
    state.port::<dyn crate::ai::api::Decisions>().ready(state);
    state.port::<dyn crate::functions::api::Embeddings>().warm(state);
}

/// La pastille s’ouvre en saisie au clavier ; la voix d’Alfred et le micro se ferment.
pub(super) fn write(state: &Arc<AppState>) {
    prepare_to_hear(state);
    pill().start_typing();
    publish(state, true);
    cancel_listening(state);
}

/// Ferme le micro de la pastille sans rien envoyer, et coupe la voix d’Alfred.
pub(super) fn cancel_listening(state: &Arc<AppState>) {
    let state = state.clone();
    background(async move {
        super::ties::stop_voice().await;
        let _voice = voice_lock().lock().await;
        let _ = state.port::<dyn Microphone>().cancel(&state, crate::voice::api::PILL_OWNER).await;
    });
}

/// Le démarrage et l’arrêt du micro se suivent : un relâchement attend que l’appui ait fini d’ouvrir le micro.
fn voice_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

impl Pill {
    /// Le raccourci est appuyé : la dictée commence, la question en attente revient.
    pub fn start_listening(&mut self) {
        self.set_news_aside();
        self.talk_of_card();
        self.hands_free = false;
        self.generation += 1;
        self.dismissed = None;
        self.agents = Agents::Closed;
        self.opened = false;
        self.took = false;
        self.phase = Phase::Listening;
    }

    /// Appui court (AP-34, AP-41) : le micro reste ouvert, un autre appui envoie.
    pub fn keep_listening(&mut self) {
        self.hands_free = self.phase == Phase::Listening;
    }

    /// La dictée tourne-t-elle sans touche tenue ?
    pub fn is_hands_free(&self) -> bool {
        self.hands_free && self.phase == Phase::Listening
    }

    /// Personne n’a parlé pendant cette dictée mains libres : la pastille se ferme, la question en attente reste.
    pub(super) fn close_unheard(&mut self, generation: u64) -> bool {
        let closes = self.generation == generation && self.is_hands_free();
        if closes {
            self.phase = Phase::Closed;
        }
        closes
    }

    /// « Écrire » ou « Parler à Alfred » : saisie au clavier.
    pub fn start_typing(&mut self) {
        self.set_news_aside();
        self.generation += 1;
        self.dismissed = None;
        self.agents = Agents::Closed;
        self.opened = false;
        self.phase = Phase::Typing { change: None };
    }
}
