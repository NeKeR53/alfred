//! La conversation d’Alfred en vrai : son monde, son départ et ses commandes.

use super::super::sound;
use super::super::learning;
pub use super::super::live_session::{Alfred, active, load};
pub(super) use super::super::live_session::{Running, running};
use super::super::Phase;
use super::super::targets;
use super::super::publish;
use super::super::{background, pill};
use super::super::question;
use crate::kernel::error::AppError;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Duration;
use super::{ADDRESS_ID, AlfredInMeeting, By, Choice, Conversation, Decisions, Ended, Help, IDLE_CHOSEN, Instant, Proposal, Recording, Request, SETTING, Saved, Sentence, Source, Voices, World, help_context, helps, request_context};
use super::super::effect::Run;
use super::super::heard_over::{over_tale, told, Over};

/// Attente au plus d’une réponse Oui / Non, et d’une recherche d’aide.
pub(super) const ASKED_WAIT: Duration = Duration::from_secs(300);
pub(super) const HELP_WAIT: Duration = Duration::from_secs(90);

impl Alfred {
    pub(super) fn meeting(&self) -> &str {
        self.meeting.get().map_or("", String::as_str)
    }

    pub(super) fn target(&self) -> String {
        format!("{}{}", targets::MEETING_TARGET, self.meeting())
    }

    /// Une question de la pastille ; rend le libellé choisi.
    pub(super) async fn ask(&self, said: String, heard: &str, question: String, yes: String, no: String) -> Option<String> {
        let question = super::super::Question {
            id: uuid::Uuid::new_v4().to_string(),
            conversation: self.target(),
            agent: "Alfred".into(),
            context: None,
            question: question.chars().take(super::super::questions::MAX_QUESTION).collect(),
            subject: None,
            // La phrase entendue rappelle de quoi il s’agit, au-dessus de la question (AP-145).
            request: Some(format!("{said} : « {heard} »")),
            room: None,
            note: None,
            problem: None,
            items: Vec::new(),
            together: false,
            choices: Vec::new(),
            actions: vec![question::Action { id: "yes".into(), label: yes, primary: true }, question::Action { id: "no".into(), label: no, primary: false }],
            sheet: None,
            done: Some(crate::kernel::i18n::tr("Je m’en occupe.")),
            approval: None,
            automation: Some("conversation".into()),
            passage: None,
            plan: None,
            own: None,
            from_reply: false,
            full: None,
            turn: None,
            asked_at: chrono::Utc::now().timestamp_millis(),
        };
        super::super::ask_and_wait(&self.state, question, ASKED_WAIT).await.unwrap_or_else(|error| {
            log::warn!("Conversation : question non posée ({})", error.message);
            None
        })
    }

    /// Une information : une phrase dans la barre, sans carte ni compte (AP-145). `wanted` : une nouvelle ordinaire
    /// attend la fin d’un enregistrement ; la sienne passe pendant la conversation.
    pub(super) fn tell(&self, phrase: &str) {
        let wanted = self.state.port::<dyn Recording>().recording();
        super::super::pill().told(super::super::Report { wanted, ..super::super::Report::of(&self.target(), phrase) });
        super::super::publish(&self.state, false);
    }
}

impl World for Alfred {
    fn print(&self, sentence: &Sentence) -> Option<Vec<f32>> {
        self.state.port::<dyn Voices>().print(&self.state, self.meeting(), sentence.track, sentence.start_ms, sentence.end_ms).ok()
    }

    fn saved(&self) -> Saved {
        self.state.port::<dyn Voices>().user_and_others(&self.state)
    }

    async fn read(&self, text: String) -> Option<Choice> {
        self.state.port::<dyn Decisions>().read_address(&self.state, &text).await
    }

    fn say(&self, phrase: &str, aloud: bool) {
        let phrase = crate::kernel::i18n::tr(phrase);
        self.tell(&phrase);
        if let Some(voice) = running().as_ref().filter(|_| aloud).map(|running| running.voice.clone()) {
            // La conversation finit : la phrase n’a plus à se dire.
            let _ = voice.send(phrase);
        }
    }

    async fn direct(&self, request: Request) -> Ended {
        let state = &self.state;
        let generation = super::super::pill().generation;
        let heard = super::super::gestures::understand(state, &request.text).await;
        let (mut effect, newer) = {
            let mut pill = super::super::pill();
            // Une dictée ou une saisie en cours garde la pastille : la demande part quand même.
            let busy = matches!(pill.phase, super::super::Phase::Listening | super::super::Phase::Typing { .. });
            pill.acted = false;
            pill.route_said(&request.text, heard.as_ref(), if busy { generation.wrapping_sub(1) } else { generation })
        };
        learning::learn_later(state);
        super::super::voice_request(&mut effect);
        if let super::super::Effect::Send { contexts, .. } | super::super::Effect::Run { contexts, .. } = &mut effect {
            contexts.push(request_context(&request.context));
        }
        match effect {
            super::super::Effect::Send { conversation, text, question, contexts, said } if newer => {
                super::super::publish(state, false);
                super::super::send(state, generation, conversation, text, question, contexts, said).await;
            }
            effect @ (super::super::Effect::Send { .. } | super::super::Effect::Run { .. }) => {
                (self.run)(state, effect).await;
                return Ended::Running;
            }
            effect => (self.run)(state, effect).await,
        }
        let pill = super::super::pill();
        if pill.acted {
            self.acted.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(request.start_ms);
        }
        match &pill.phase {
            super::super::Phase::Failed { message, .. } => Ended::Failed(message.clone()),
            _ => Ended::Done,
        }
    }

    async fn propose(&self, proposal: Proposal) -> Option<bool> {
        let (yes, no) = match (&proposal.by, &proposal.offer) {
            (By::Other(_), None) => (crate::kernel::i18n::tr("Accepter"), crate::kernel::i18n::tr("Ignorer")),
            _ => (crate::kernel::i18n::tr("Oui"), crate::kernel::i18n::tr("Non")),
        };
        let said = match &proposal.by {
            By::User => crate::kernel::i18n::tr("Vous avez dit"),
            By::Other(Some(name)) => crate::kernel::i18n::tr(&format!("{name} a dit")),
            By::Other(None) => crate::kernel::i18n::tr("Une autre personne a dit"),
        };
        let question = proposal.offer.unwrap_or_else(|| match proposal.by {
            By::User => crate::kernel::i18n::tr("Je m’en occupe ?"),
            By::Other(_) => crate::kernel::i18n::tr("Je le fais ?"),
        });
        let answer = self.ask(said, &proposal.heard, question, yes.clone(), no).await?;
        Some(answer == yes)
    }

    async fn help(&self, request: Request) -> Help {
        let state = self.state.clone();
        let Ok(conversation) = crate::kernel::blocking::run(|| super::super::pill_conversation(&state)) else { return Help::Nothing };
        helps().remove(&conversation);
        let turn = uuid::Uuid::new_v4().to_string();
        let asked = super::super::ask_agent(&state, turn, &conversation, true, request.text, vec![help_context(&request.context)], Default::default(), None);
        match tokio::time::timeout(HELP_WAIT, asked).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => log::warn!("Conversation : aide non cherchée ({})", error.message),
            Err(_) => log::info!("Conversation : aide trop longue à chercher"),
        }
        helps().remove(&conversation).unwrap_or(Help::Nothing)
    }

    fn show(&self, text: &str) {
        self.tell(text);
        announce(text);
    }

    fn learn(&self, text: &str, label: &str) {
        if let Err(error) = crate::kernel::blocking::run(|| self.state.port::<dyn Decisions>().learn(&self.state, ADDRESS_ID, text, label, Source::Correction)) {
            log::warn!("Conversation : exemple non gardé ({})", error.message);
        }
    }

    fn mark(&self, start_ms: u64, state: &str) {
        let meeting = self.meeting();
        crate::kernel::blocking::run(|| {
            if let Err(error) = self.state.port::<dyn Recording>().note_ask(&self.state, meeting, start_ms, "Alfred", state) {
                log::warn!("Conversation : demande non notée ({})", error.message);
            }
        });
    }

    fn finish(&self) {
        stop();
    }

    fn acted(&self, start_ms: u64) -> bool {
        self.acted.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&start_ms)
    }

    fn instant(&self, text: &str) -> bool {
        super::super::pill().takes_order(text, super::super::ties::speaking())
    }

    fn over_tale(&self, sentence: &Sentence) -> bool {
        live(&self.state, self.meeting(), sentence, self.run)
    }

    fn video_sounds(&self) -> bool {
        sound::sounding()
    }

    fn video_order(&self, text: &str) -> bool {
        let pill = super::super::pill();
        pill.media_front().is_some() && pill.takes_order(text, false)
    }
}

/// Alfred répond pendant la conversation : la phrase se dit s’il est seul avec l’utilisateur, sinon elle se montre
/// seulement. `false` : aucune conversation.
pub fn announce(phrase: &str) -> bool {
    let Some((conversation, voice)) = running().as_ref().map(|running| (running.conversation.clone(), running.voice.clone())) else { return false };
    if conversation.replied(phrase) {
        // La conversation finit : la phrase n’a plus à se dire.
        let _ = voice.send(phrase.to_string());
    }
    true
}

/// Une phrase transcrite de l’enregistrement `meeting`.
pub(crate) fn heard(meeting: &str, start_ms: u64, end_ms: u64, track: usize, text: &str) {
    let conversation = running().as_ref().map(|running| running.conversation.clone());
    if let Some(conversation) = conversation.filter(|conversation| conversation.world.meeting() == meeting) {
        conversation.heard(Sentence { start_ms, end_ms, track, text: text.to_string() });
    }
}

/// La voix d’Alfred, une phrase après l’autre : l’enregistrement écrit du silence pendant ce temps.
pub(super) async fn speak(state: Arc<AppState>, mut phrases: tokio::sync::mpsc::UnboundedReceiver<String>) {
    while let Some(phrase) = phrases.recv().await {
        let headset = load(&state).barge_in && crate::kernel::blocking::run(|| state.port::<dyn crate::voice::api::Microphone>().headset());
        // Au casque, le micro reste entendu : parler coupe la voix.
        let meeting = state.port::<dyn AlfredInMeeting>();
        let barge = meeting.speech_starts(&phrase, headset).ok().flatten();
        let (started, mut voiced) = tokio::sync::oneshot::channel();
        let voice = state.port::<dyn crate::voice::api::Speech>();
        let saying = voice.say_in_conversation(&state, &phrase, started);
        tokio::pin!(saying);
        let interrupted = async {
            let spoke = match barge {
                Some(barge) => barge.await.is_ok(),
                None => false,
            };
            if !spoke {
                std::future::pending::<()>().await;
            }
        };
        tokio::pin!(interrupted);
        let mut marked = false;
        loop {
            tokio::select! {
                said = &mut saying => {
                    if let Err(error) = said {
                        log::warn!("Conversation : réponse non dite ({})", error.message);
                    }
                    break;
                }
                _ = &mut voiced, if !marked => {
                    marked = true;
                    meeting.speech_heard();
                }
                _ = &mut interrupted => {
                    super::super::ties::stop_voice().await;
                    break;
                }
            }
        }
        meeting.speech_ends();
    }
}

/// Démarre la conversation ; sans effet si elle tourne déjà.
pub fn start(state: &Arc<AppState>, run: Run) {
    let (voice, phrases) = tokio::sync::mpsc::unbounded_channel();
    let conversation = Conversation::new(Alfred { state: state.clone(), run, meeting: OnceLock::new(), acted: Mutex::default() });
    {
        let mut slot = running();
        if slot.is_some() {
            return;
        }
        if state.port::<dyn Recording>().recording() {
            drop(slot);
            let reason = crate::kernel::i18n::tr("Une réunion s’enregistre déjà.");
            return super::super::hearing::failed(state, targets::MEETING_TARGET, &reason);
        }
        *slot = Some(Running { state: state.clone(), conversation: conversation.clone(), started: Instant::now(), voice });
    }
    super::super::pill().live_since = Some(std::time::Instant::now());
    // Laya et la recherche se préparent pendant la première phrase.
    super::super::prepare_to_hear(state);
    let state = state.clone();
    super::super::background(async move {
        let settings = {
            let state = state.clone();
            crate::kernel::blocking::run(move || load(&state))
        };
        super::super::ties::stop_voice().await;
        let created = state.port::<dyn Recording>().start_conversation(&state, settings.end_silence_ms).await;
        let meeting = match &created {
            Ok(created) => created["id"].as_str().map(str::to_string),
            Err(error) => {
                super::super::hearing::failed(&state, targets::MEETING_TARGET, &error.message);
                None
            }
        };
        let Some(meeting) = meeting else {
            running().take();
            super::super::pill().live_since = None;
            return super::super::publish(&state, false);
        };
        let _ = conversation.world.meeting.set(meeting);
        if !active() {
            // Arrêtée pendant l’ouverture du micro.
            let _ = state.port::<dyn Recording>().stop(&state);
            return;
        }
        conversation.world.tell(&crate::kernel::i18n::tr("J’écoute. Prévenez les personnes présentes."));
        super::super::background(speak(state.clone(), phrases));
        let idle = (settings.idle_seconds > 0).then(|| Duration::from_secs(u64::from(settings.idle_seconds)));
        conversation.run(idle).await;
    });
}

/// Arrête la conversation (raccourci, « Terminer », « merci Alfred »).
pub fn stop() -> bool {
    let Some((state, opened)) = running().as_ref().map(|running| (running.state.clone(), running.conversation.world.meeting.get().is_some())) else { return false };
    if !opened {
        // Le micro s’ouvre encore.
        running().take();
        super::super::pill().live_since = None;
    }
    crate::kernel::blocking::run(|| {
        if let Err(error) = state.port::<dyn Recording>().stop(&state) {
            log::info!("Conversation arrêtée : {}", error.message);
        }
    });
    true
}

/// La phrase de fin, en français : `tr` la traduit avec ses deux comptes.
pub(super) fn kept(minutes: u64, voices: usize, requests: u32) -> String {
    let voices = match voices {
        0 => crate::kernel::i18n::fr("aucune voix").to_string(),
        1 => crate::kernel::i18n::fr("1 voix").to_string(),
        _ => crate::kernel::i18n::fr(format!("{voices} voix")),
    };
    let requests = match requests {
        0 => crate::kernel::i18n::fr("aucune demande").to_string(),
        1 => crate::kernel::i18n::fr("1 demande").to_string(),
        _ => crate::kernel::i18n::fr(format!("{requests} demandes")),
    };
    crate::kernel::i18n::fr(format!("Conversation gardée : {minutes} min, {voices}, {requests}."))
}

/// L’enregistrement `meeting` est fini. Si c’était la conversation, rend sa phrase de fin : elle se dit après l’analyse
/// de la suite (AP-147), sauf si une carte la remplace.
pub(crate) fn recorded(meeting: &str) -> Option<String> {
    let running = {
        let mut slot = running();
        if slot.as_ref().is_none_or(|running| running.conversation.world.meeting() != meeting) {
            return None;
        }
        slot.take()
    };
    let running = running?;
    super::super::pill().live_since = None;
    let (voices, requests) = running.conversation.close();
    let minutes = running.started.elapsed().as_secs().div_ceil(60).max(1);
    Some(crate::kernel::i18n::tr(&kept(minutes, voices, requests)))
}

/// Commandes `pill.live.*`.
pub async fn command(state: &Arc<AppState>, command: &str, args: &Value, run: Run) -> AppResult<Value> {
    match command {
        "pill.live.start" => {
            start(state, run);
            Ok(json!({ "active": true }))
        }
        "pill.live.stop" => Ok(json!({ "active": false, "stopped": stop() })),
        "pill.live.silence" => {
            super::super::ties::stop_voice().await;
            Ok(Value::Null)
        }
        "pill.live.state" => Ok(json!({
            "active": active(),
            "meeting": running().as_ref().and_then(|running| running.conversation.world.meeting.get().cloned()),
        })),
        "pill.live.settings" => {
            let state = state.clone();
            Ok(serde_json::to_value(crate::kernel::blocking::run(move || load(&state)))?)
        }
        "pill.live.setSettings" => {
            let mut settings = {
                let state = state.clone();
                crate::kernel::blocking::run(move || load(&state))
            };
            if let Some(value) = crate::kernel::error::opt_arg::<u32>(args, "endSilenceMs")? {
                settings.end_silence_ms = value;
            }
            if let Some(value) = crate::kernel::error::opt_arg::<u32>(args, "idleSeconds")? {
                settings.idle_seconds = value;
            }
            if let Some(value) = crate::kernel::error::opt_arg::<bool>(args, "bargeIn")? {
                settings.barge_in = value;
            }
            let settings = settings.clamped();
            // Zéro : jamais. Un autre délai vient forcément d’un choix (`load` écarte l’ancien défaut).
            let mut stored = serde_json::to_value(settings)?;
            stored[IDLE_CHOSEN] = json!(settings.idle_seconds != 0);
            crate::kernel::blocking::run(|| -> AppResult<()> {
                let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
                crate::kernel::app_db::set_setting(&db, SETTING, &stored)
            })?;
            Ok(serde_json::to_value(settings)?)
        }
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

/// Les mots passent par le chemin ordinaire du récit : un ordre s’applique, une question part, récit en pause.
pub(super) async fn route(state: &Arc<AppState>, words: &str, run: Run) {
    let effect = {
        let mut pill = pill();
        // Une dictée ou une saisie garde la pastille.
        if matches!(pill.phase, Phase::Listening | Phase::Typing { .. }) {
            return;
        }
        pill.route_heard(words, None)
    };
    run(state, effect).await;
}

/// L’entrée de la conversation continue : `true` si la phrase est traitée ici. Rien n’attend la transcription.
pub(super) fn live(state: &Arc<AppState>, meeting: &str, sentence: &Sentence, run: Run) -> bool {
    let over = over_tale(&pill(), sentence, &told());
    let Some(over) = over else { return false };
    let (state, meeting, sentence) = (state.clone(), meeting.to_string(), sentence.clone());
    match over {
        Over::Echo => {}
        Over::Order(words) => background(async move { route(&state, &words, run).await }),
        Over::Speech => {
            // La voix s’arrête d’abord ; qui parle se vérifie ensuite.
            pill().tale_barged();
            publish(&state, false);
            background(async move {
                let other = {
                    let (state, sentence) = (state.clone(), sentence.clone());
                    tokio::task::spawn_blocking(move || state.port::<dyn Voices>().is_someone_else(&state, &meeting, sentence.track, sentence.start_ms, sentence.end_ms)).await.unwrap_or(false)
                };
                if other {
                    pill().tale_goes_on();
                    return publish(&state, false);
                }
                route(&state, &sentence.text, run).await;
            });
        }
    }
    true
}
