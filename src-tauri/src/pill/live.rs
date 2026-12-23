//! Conversation vocale continue (AP-12, `docs/agents-et-pastille.md`) : on parle, Alfred répond à voix haute, puis
//! la pastille réécoute, sans touche.
//!
//! - **Lancement** : son raccourci (Alt+Maj+C), « Parler en continu » dans le menu de l’icône, ou
//!   `pill.live.start`.
//! - **Écoute** : le micro reste ouvert toute la conversation (`voice::Stream`) ; la détection de la voix
//!   (`voice::vad`) repère la fin d’une phrase (silence réglable, 0,9 s par défaut). La phrase est transcrite, puis part
//!   comme une dictée, avec la consigne de la demande vocale (AP-11) : à la question affichée, sinon à l’agent que
//!   l’aiguilleur choisit seul, sinon à Alfred (AP-91, AP-120). Ses mots se lisent d’avance, pendant ce silence.
//! - **Voix** : la phrase utile de la réponse (AP-11) est dite, puis l’écoute reprend. Parler pendant qu’Alfred parle
//!   coupe sa voix, seulement au casque (`voice::output`) : sans annulation d’écho, le micro entendrait Alfred.
//! - **Fin** : « c’est bon », « merci Alfred » (cinq langues), Échap, le raccourci ou « Terminer ». Elle ne finit pas
//!   seule : ni un silence (sauf délai choisi dans les Réglages), ni un agent en panne ne la coupent.
//! - **Toujours visible** : la pastille montre l’écoute, la réflexion ou la voix ; une activité « Conversation à la
//!   voix » (AP-10) dit le micro ouvert dans le menu de l’icône. Rien n’est enregistré : l’audio ne vit que le temps
//!   d’une phrase.
//!
//! La boucle ([`converse`]) ne connaît que le trait [`Io`] : les tests la font tourner sur des signaux synthétiques,
//! avec un faux agent et une fausse voix.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{oneshot, watch};
use tokio::time::Instant;

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::voice::vad::{Endpointer, Endpointing, VadEvent};

/// Réglages gardés dans la base d’Alfred.
pub const SETTING: &str = "pill.live";
/// Dans le réglage gardé : l’utilisateur a choisi lui-même le délai d’arrêt.
const IDLE_CHOSEN: &str = "idleChosen";
/// Relevé du micro.
const TICK: Duration = Duration::from_millis(50);
/// Un micro qui ne donne plus rien pendant ce temps est en panne.
const MUTE_MIC: Duration = Duration::from_secs(3);

/// Réglages de la conversation vocale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Silence qui finit une phrase.
    pub end_silence_ms: u32,
    /// Silence qui finit la conversation, en secondes ; 0 : jamais.
    pub idle_seconds: u32,
    /// Parler pendant qu’Alfred parle coupe sa voix (au casque seulement).
    pub barge_in: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { end_silence_ms: 900, idle_seconds: 0, barge_in: true }
    }
}

impl Settings {
    /// Valeurs ramenées aux bornes : 400 ms à 3 s de silence, 10 s à 10 min d’attente (ou jamais).
    pub fn clamped(self) -> Self {
        Self {
            end_silence_ms: self.end_silence_ms.clamp(400, 3_000),
            idle_seconds: if self.idle_seconds == 0 { 0 } else { self.idle_seconds.clamp(10, 600) },
            barge_in: self.barge_in,
        }
    }

    pub(super) fn endpointing(&self) -> Endpointing {
        Endpointing {
            end_silence_ms: self.end_silence_ms,
            idle_ms: if self.idle_seconds == 0 { u32::MAX } else { self.idle_seconds * 1_000 },
        }
    }
}

/// Ce que montre la pastille pendant la conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Listening,
    Thinking,
    Speaking,
}

/// Pourquoi la conversation s’est arrêtée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// Échap, raccourci, « Terminer », fermeture.
    Stopped,
    /// Personne n’a parlé pendant le délai d’arrêt.
    Idle,
    /// « C’est bon », « merci Alfred ».
    Phrase,
    /// Micro, transcription ou agent en panne : dit dans la pastille.
    Failed(String),
}

/// Temps entre la fin d’une phrase (silence détecté) et chaque étape, en millisecondes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latency {
    pub transcribed_ms: u64,
    pub replied_ms: u64,
    pub voice_ms: u64,
}

/// Ce dont la boucle a besoin : le micro, la transcription, l’agent, la voix, l’affichage.
pub trait Io: Send + Sync {
    /// Échantillons du micro arrivés depuis le dernier relevé.
    fn take(&self) -> Vec<f32>;
    fn transcribe(&self, samples: Vec<f32>) -> impl Future<Output = AppResult<String>> + Send;
    /// Montre ce qui est dit pendant la phrase, d’après l’audio déjà pris. `pausing` : l’utilisateur vient de se taire,
    /// ces mots sont sans doute toute sa phrase.
    fn partial(&self, _samples: Vec<f32>, _pausing: bool) -> impl Future<Output = ()> + Send {
        async {}
    }
    /// Le temps à laisser entre deux textes de la phrase en cours.
    fn cadence(&self) -> Duration {
        Duration::ZERO
    }
    /// Dit le texte à l’agent ; rend la phrase à dire (ou rien).
    fn ask(&self, text: String) -> impl Future<Output = AppResult<Option<String>>> + Send;
    /// Dit la phrase et rend la main à la fin (ou à la coupure) ; `started` est prévenu quand la voix se fait entendre.
    /// `false` : un appel ou un autre son l’a fait taire (AP-72).
    fn say(&self, phrase: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<bool>> + Send;
    /// Coupe la voix tout de suite.
    fn silence(&self) -> impl Future<Output = ()> + Send;
    /// La sortie du son est un casque : parler peut couper Alfred sans qu’il s’entende.
    fn headset(&self) -> bool;
    fn show(&self, stage: Stage, text: Option<&str>);
    fn measured(&self, _latency: Latency) {}
    /// Une phrase à dire sans qu’on ait parlé : le compte rendu d’une mission confiée pendant la conversation.
    fn announcement(&self) -> Option<String> {
        None
    }
}

/// Phrases qui finissent la conversation, dites seules (ou au bout de quelques mots : « ok, c’est bon »).
const END_PHRASES: [&str; 26] = [
    "c'est bon", "c'est tout", "merci alfred", "merci", "merci beaucoup", "au revoir", "terminé", "stop",
    "that's all", "that's it", "thank you alfred", "thanks alfred", "thank you", "thanks", "goodbye", "bye",
    "das ist alles", "danke alfred", "danke", "eso es todo", "gracias alfred", "gracias", "è tutto", "grazie alfred",
    "grazie", "basta",
];

/// La phrase dite demande-t-elle la fin ? Minuscules, sans ponctuation ; cinq mots au plus, finissant par une
/// formule de fin.
pub fn is_end_phrase(text: &str) -> bool {
    let normalized: String = text
        .to_lowercase()
        .replace(['’', '`'], "'")
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' || c.is_whitespace() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = normalized.split_whitespace().collect();
    if words.is_empty() || words.len() > 5 {
        return false;
    }
    let said = words.join(" ");
    END_PHRASES.iter().any(|phrase| said == *phrase || said.ends_with(&format!(" {phrase}")))
}

async fn stopped(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        // L’émetteur est parti : la conversation n’a plus de maître, elle s’arrête.
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

/// Son gardé avant le début d’une phrase (0,5 s) et phrase minimale (0,6 s) pour en montrer le texte.
const LEAD_SAMPLES: usize = 8_000;
const MIN_SHOWN_SAMPLES: usize = 9_600;

/// Ce qui finit une écoute.
enum Heard {
    Utterance(Vec<f32>),
    Announcement(String),
}

/// La conversation : écoute, envoi, voix, réécoute, jusqu’à une fin.
pub async fn converse<I: Io>(io: &I, settings: &Settings, mut stop: watch::Receiver<bool>) -> End {
    let settings = settings.clamped();
    let mut vad = Endpointer::new(settings.endpointing());
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let _ = io.take();
    let mut heard = Instant::now();
    // L’utilisateur a coupé la voix : sa phrase est déjà commencée quand l’écoute reprend.
    let mut talking = false;
    // Réponse qu’un appel ou un autre son a fait taire : elle se lit pendant l’écoute, jusqu’à la demande suivante (AP-72).
    let mut unsaid: Option<String> = None;
    loop {
        io.show(Stage::Listening, unsaid.as_deref());
        // Le texte paraît pendant la phrase : une transcription à la fois, sur tout ce qui a été dit (AP-50).
        let mut spoken: Vec<f32> = Vec::new();
        let mut partial: Option<Pin<Box<dyn Future<Output = ()> + Send + '_>>> = None;
        let mut next_partial = Instant::now();
        // Le texte de cette pause est demandé : une fois par pause, sans attendre la cadence.
        let mut paused = false;
        // 1. Écoute jusqu’à la fin d’une phrase, ou jusqu’à une annonce (jamais pendant que l’utilisateur parle).
        let heard_now = 'listen: loop {
            tokio::select! {
                biased;
                _ = stopped(&mut stop) => return End::Stopped,
                _ = tick.tick() => {}
                _ = async { if let Some(running) = partial.as_mut() { running.await } }, if partial.is_some() => {
                    partial = None;
                    next_partial = Instant::now() + io.cadence();
                    continue;
                }
            }
            if !talking {
                if let Some(phrase) = io.announcement() {
                    break 'listen Heard::Announcement(phrase);
                }
            }
            let samples = io.take();
            if samples.is_empty() {
                if heard.elapsed() >= MUTE_MIC {
                    return End::Failed(crate::i18n::tr("Le micro ne donne plus de son."));
                }
                continue;
            }
            heard = Instant::now();
            for event in vad.push(&samples) {
                match event {
                    VadEvent::Utterance(audio) => break 'listen Heard::Utterance(audio),
                    VadEvent::Idle => return End::Idle,
                    VadEvent::Started => talking = true,
                }
            }
            spoken.extend_from_slice(&samples);
            let pausing = vad.pausing();
            paused &= pausing;
            if !talking {
                spoken.drain(..spoken.len().saturating_sub(LEAD_SAMPLES));
            } else if partial.is_none() && spoken.len() >= MIN_SHOWN_SAMPLES && (Instant::now() >= next_partial || pausing && !paused) {
                paused = pausing;
                partial = Some(Box::pin(io.partial(spoken.clone(), pausing)));
            }
        };
        // Phrase finie : la transcription entière remplace celle en cours.
        drop(partial);
        talking = false;
        let ended = Instant::now();
        // Temps de transcription et de réponse ; rien à mesurer pour une annonce.
        let mut timings = None;
        let phrase = match heard_now {
            Heard::Announcement(phrase) => {
                vad.reset();
                Some(phrase)
            }
            Heard::Utterance(utterance) => {
                io.show(Stage::Thinking, None);
                // 2. Transcription.
                let text = tokio::select! {
                    biased;
                    _ = stopped(&mut stop) => return End::Stopped,
                    text = io.transcribe(utterance) => text,
                };
                let text = match text {
                    Ok(text) => text.trim().to_string(),
                    Err(error) => return End::Failed(error.message),
                };
                vad.reset();
                if text.is_empty() {
                    let _ = io.take();
                    continue;
                }
                if is_end_phrase(&text) {
                    return End::Phrase;
                }
                unsaid = None;
                let transcribed_ms = elapsed_ms(ended);
                io.show(Stage::Thinking, Some(&text));
                // 3. L’agent. Une panne se dit, et la conversation continue : seul l’utilisateur la coupe.
                let phrase = tokio::select! {
                    biased;
                    _ = stopped(&mut stop) => return End::Stopped,
                    phrase = io.ask(text) => phrase,
                };
                timings = Some((transcribed_ms, elapsed_ms(ended)));
                phrase.unwrap_or_else(|error| {
                    log::warn!("Conversation vocale, demande sans réponse : {}", error.message);
                    Some(crate::i18n::tr("Je n’ai pas pu répondre. Vous pouvez réessayer."))
                })
            }
        };
        // Ce que le micro a pris pendant la réflexion ne compte pas.
        let _ = io.take();
        heard = Instant::now();
        let Some(phrase) = phrase else { continue };
        // 4. La voix, en écoutant une interruption (au casque).
        io.show(Stage::Speaking, Some(&phrase));
        let barge_in = settings.barge_in && io.headset();
        let (started, mut voice) = oneshot::channel();
        let saying = io.say(phrase.clone(), started);
        tokio::pin!(saying);
        let mut voiced = false;
        let mut interrupted = false;
        loop {
            tokio::select! {
                biased;
                _ = stopped(&mut stop) => {
                    io.silence().await;
                    return End::Stopped;
                }
                said = &mut saying => {
                    match said {
                        Ok(true) => unsaid = None,
                        Ok(false) => unsaid = Some(phrase),
                        Err(error) => return End::Failed(error.message),
                    }
                    break;
                }
                _ = &mut voice, if !voiced => {
                    voiced = true;
                    if let Some((transcribed_ms, replied_ms)) = timings {
                        io.measured(Latency { transcribed_ms, replied_ms, voice_ms: elapsed_ms(ended) });
                    }
                }
                _ = tick.tick() => {
                    let samples = io.take();
                    if !samples.is_empty() {
                        heard = Instant::now();
                    }
                    if barge_in && vad.push(&samples).contains(&VadEvent::Started) {
                        io.silence().await;
                        interrupted = true;
                        break;
                    }
                }
            }
        }
        if !interrupted {
            // La fin de la voix peut encore sonner dans la pièce : l’écoute repart d’un silence.
            vad.reset();
            let _ = io.take();
        }
        talking = interrupted;
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Dans Alfred
// ---------------------------------------------------------------------------------------------------------------

/// La conversation en cours : de quoi l’arrêter.
struct Running {
    stop: watch::Sender<bool>,
}

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Une conversation vocale est-elle en cours ?
pub fn active() -> bool {
    running().is_some()
}

/// Dernière latence mesurée (`pill.live.state`).
fn last_latency() -> &'static Mutex<Option<Latency>> {
    static LAST: Mutex<Option<Latency>> = Mutex::new(None);
    &LAST
}

pub fn load(state: &AppState) -> Settings {
    let stored = state.app_db.lock().ok().and_then(|db| crate::app_db::get_setting(&db, SETTING).ok().flatten());
    settings_of(stored)
}

/// Un délai d’arrêt ne vaut que s’il a été choisi : les réglages d’avant gardaient l’ancien défaut (30 s) avec les autres.
fn settings_of(stored: Option<Value>) -> Settings {
    let chosen = stored.as_ref().is_some_and(|value| value[IDLE_CHOSEN] == json!(true));
    let mut settings = stored.and_then(|value| serde_json::from_value::<Settings>(value).ok()).unwrap_or_default();
    if !chosen {
        settings.idle_seconds = 0;
    }
    settings.clamped()
}

/// Phrases à dire dès que l’utilisateur se tait, pendant la conversation.
fn announcements() -> std::sync::MutexGuard<'static, std::collections::VecDeque<String>> {
    static WAITING: Mutex<std::collections::VecDeque<String>> = Mutex::new(std::collections::VecDeque::new());
    WAITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Fait dire la phrase par la conversation en cours ; `false` s’il n’y en a pas.
pub fn announce(phrase: &str) -> bool {
    let slot = running();
    if slot.is_some() {
        announcements().push_back(phrase.to_string());
    }
    slot.is_some()
}

/// Le micro, la voix et l’agent d’Alfred.
struct AlfredIo {
    state: Arc<AppState>,
    stream: crate::voice::Stream,
}

impl Io for AlfredIo {
    fn take(&self) -> Vec<f32> {
        self.stream.take()
    }

    fn transcribe(&self, samples: Vec<f32>) -> impl Future<Output = AppResult<String>> + Send {
        self.stream.transcribe(samples)
    }

    async fn partial(&self, samples: Vec<f32>, pausing: bool) {
        if let Some(text) = self.stream.partial(&self.state, samples).await.filter(|_| pausing) {
            super::read_ahead(&self.state, &text);
        }
    }

    fn cadence(&self) -> Duration {
        self.stream.partial_interval()
    }

    fn ask(&self, text: String) -> impl Future<Output = AppResult<Option<String>>> + Send {
        let state = self.state.clone();
        async move { super::live_request(&state, &text).await }
    }

    fn say(&self, phrase: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<bool>> + Send {
        let state = self.state.clone();
        async move { crate::voice::reply::say_in_conversation(&state, &phrase, started).await }
    }

    fn silence(&self) -> impl Future<Output = ()> + Send {
        crate::voice::reply::stop()
    }

    fn headset(&self) -> bool {
        crate::blocking::run(crate::voice::output::headset)
    }

    fn show(&self, stage: Stage, text: Option<&str>) {
        super::live_show(&self.state, stage, text);
    }

    fn measured(&self, latency: Latency) {
        log::info!(
            "Conversation vocale : transcrite en {} ms, réponse en {} ms, voix en {} ms après la fin de la phrase",
            latency.transcribed_ms,
            latency.replied_ms,
            latency.voice_ms
        );
        *last_latency().lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(latency);
    }

    fn announcement(&self) -> Option<String> {
        announcements().pop_front()
    }
}

/// Démarre la conversation vocale ; sans effet si elle tourne déjà.
pub fn start(state: &Arc<AppState>) {
    let (sender, receiver) = watch::channel(false);
    {
        let mut slot = running();
        if slot.is_some() {
            return;
        }
        announcements().clear();
        *slot = Some(Running { stop: sender });
    }
    super::pill().live_since = Some(std::time::Instant::now());
    // Laya et la recherche se préparent pendant la première phrase.
    super::prepare_to_hear(state);
    super::live_show(state, Stage::Listening, None);
    super::shortcut::escape(true);
    let state = state.clone();
    super::background(async move {
        // La voix d’Alfred se tait, le micro de la dictée se ferme : la conversation prend la main.
        crate::voice::reply::stop().await;
        let opened = {
            let _voice = super::voice_lock().lock().await;
            crate::voice::stream_open(&state, crate::voice::PILL_OWNER).await
        };
        let end = match opened {
            Ok(stream) => {
                super::activities::live_started(&state);
                let io = AlfredIo { state: state.clone(), stream };
                let settings = load(&state);
                let end = converse(&io, &settings, receiver).await;
                io.stream.close().await;
                super::activities::live_ended(&state);
                end
            }
            Err(error) => End::Failed(error.message),
        };
        running().take();
        super::free_escape();
        super::live_ended(&state, end);
    });
}

/// Arrête la conversation (Échap, raccourci, « Terminer », activité arrêtée).
pub fn stop() -> bool {
    let slot = running();
    match slot.as_ref() {
        Some(running) => {
            let _ = running.stop.send(true);
            true
        }
        None => false,
    }
}

/// Commandes `pill.live.*`.
pub async fn command(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "pill.live.start" => {
            start(state);
            Ok(json!({ "active": true }))
        }
        "pill.live.stop" => Ok(json!({ "active": false, "stopped": stop() })),
        "pill.live.silence" => {
            crate::voice::reply::stop().await;
            super::live_read(state);
            Ok(Value::Null)
        }
        "pill.live.state" => Ok(json!({
            "active": active(),
            "latency": *last_latency().lock().unwrap_or_else(|poisoned| poisoned.into_inner()),
        })),
        "pill.live.settings" => {
            let state = state.clone();
            Ok(serde_json::to_value(crate::blocking::run(move || load(&state)))?)
        }
        "pill.live.setSettings" => {
            let mut settings = {
                let state = state.clone();
                crate::blocking::run(move || load(&state))
            };
            if let Some(value) = crate::error::opt_arg::<u32>(args, "endSilenceMs")? {
                settings.end_silence_ms = value;
            }
            if let Some(value) = crate::error::opt_arg::<u32>(args, "idleSeconds")? {
                settings.idle_seconds = value;
            }
            if let Some(value) = crate::error::opt_arg::<bool>(args, "bargeIn")? {
                settings.barge_in = value;
            }
            let settings = settings.clamped();
            // Zéro : jamais. Un autre délai vient forcément d’un choix (`load` écarte l’ancien défaut).
            let mut stored = serde_json::to_value(settings)?;
            stored[IDLE_CHOSEN] = json!(settings.idle_seconds != 0);
            crate::blocking::run(|| -> AppResult<()> {
                let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
                crate::app_db::set_setting(&db, SETTING, &stored)
            })?;
            Ok(serde_json::to_value(settings)?)
        }
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::vad::tests::{noise, voice};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const RATE: usize = 16_000;

    /// Faux micro qui joue un scénario au rythme du temps (virtuel) de tokio ; faux agent et fausse voix lents.
    struct Fake {
        /// Échantillons à venir.
        audio: Mutex<VecDeque<f32>>,
        last: Mutex<Option<Instant>>,
        transcripts: Mutex<VecDeque<String>>,
        replies: Mutex<VecDeque<Option<String>>>,
        transcribe_delay: Duration,
        ask_delay: Duration,
        voice_delay: Duration,
        voice_length: Duration,
        headset: bool,
        /// Ce que le micro entend pendant que la voix parle (sans casque, Alfred lui-même).
        during_voice: Mutex<VecDeque<f32>>,
        speaking: AtomicBool,
        /// Une autre application a le micro ou joue du son : la voix se tait.
        in_call: AtomicBool,
        silenced: AtomicUsize,
        asked: Mutex<Vec<String>>,
        said: Mutex<Vec<String>>,
        shown: Mutex<Vec<(Stage, Option<String>)>>,
        latencies: Mutex<Vec<Latency>>,
        partials: Mutex<Vec<usize>>,
        pauses: Mutex<Vec<bool>>,
        stop_wake: tokio::sync::Notify,
    }

    impl Fake {
        fn new(audio: Vec<f32>) -> Self {
            Self {
                audio: Mutex::new(audio.into()),
                last: Mutex::new(None),
                transcripts: Mutex::new(VecDeque::new()),
                replies: Mutex::new(VecDeque::new()),
                transcribe_delay: Duration::from_millis(300),
                ask_delay: Duration::from_millis(1_200),
                voice_delay: Duration::from_millis(250),
                voice_length: Duration::from_millis(1_500),
                headset: true,
                during_voice: Mutex::new(VecDeque::new()),
                speaking: AtomicBool::new(false),
                in_call: AtomicBool::new(false),
                silenced: AtomicUsize::new(0),
                asked: Mutex::new(Vec::new()),
                said: Mutex::new(Vec::new()),
                shown: Mutex::new(Vec::new()),
                latencies: Mutex::new(Vec::new()),
                partials: Mutex::new(Vec::new()),
                pauses: Mutex::new(Vec::new()),
                stop_wake: tokio::sync::Notify::new(),
            }
        }

        fn transcripts(self, texts: &[&str]) -> Self {
            *self.transcripts.lock().unwrap() = texts.iter().map(|text| text.to_string()).collect();
            self
        }

        fn replies(self, replies: &[Option<&str>]) -> Self {
            *self.replies.lock().unwrap() = replies.iter().map(|reply| reply.map(str::to_string)).collect();
            self
        }

        fn stages(&self) -> Vec<Stage> {
            let mut stages: Vec<Stage> = Vec::new();
            for (stage, _) in self.shown.lock().unwrap().iter() {
                if stages.last() != Some(stage) {
                    stages.push(*stage);
                }
            }
            stages
        }
    }

    impl Io for Fake {
        fn take(&self) -> Vec<f32> {
            let now = Instant::now();
            let mut last = self.last.lock().unwrap();
            let since = last.replace(now).unwrap_or(now);
            let count = (now - since).as_micros() as usize * RATE / 1_000_000;
            let speaking = self.speaking.load(Ordering::Relaxed);
            let mut source = if speaking && !self.during_voice.lock().unwrap().is_empty() {
                self.during_voice.lock().unwrap()
            } else {
                self.audio.lock().unwrap()
            };
            let mut seed = count as u32 + 1;
            (0..count).map(|_| source.pop_front().unwrap_or_else(|| noise(1, 0.003, &mut seed).first().copied().unwrap_or(0.0))).collect()
        }

        fn transcribe(&self, _samples: Vec<f32>) -> impl Future<Output = AppResult<String>> + Send {
            let text = self.transcripts.lock().unwrap().pop_front().unwrap_or_default();
            let delay = self.transcribe_delay;
            async move {
                tokio::time::sleep(delay).await;
                Ok(text)
            }
        }

        fn partial(&self, samples: Vec<f32>, pausing: bool) -> impl Future<Output = ()> + Send {
            self.partials.lock().unwrap().push(samples.len());
            self.pauses.lock().unwrap().push(pausing);
            tokio::time::sleep(Duration::from_millis(700))
        }

        fn ask(&self, text: String) -> impl Future<Output = AppResult<Option<String>>> + Send {
            self.asked.lock().unwrap().push(text);
            let reply = self.replies.lock().unwrap().pop_front().unwrap_or(Some("C’est fait.".into()));
            let delay = self.ask_delay;
            async move {
                tokio::time::sleep(delay).await;
                Ok(reply)
            }
        }

        fn say(&self, phrase: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<bool>> + Send {
            self.said.lock().unwrap().push(phrase);
            let (delay, length) = (self.voice_delay, self.voice_length);
            async move {
                if self.in_call.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                tokio::time::sleep(delay).await;
                self.speaking.store(true, Ordering::Relaxed);
                let _ = started.send(());
                tokio::select! {
                    _ = tokio::time::sleep(length) => {}
                    _ = self.stop_wake.notified() => {}
                }
                self.speaking.store(false, Ordering::Relaxed);
                Ok(true)
            }
        }

        fn silence(&self) -> impl Future<Output = ()> + Send {
            self.silenced.fetch_add(1, Ordering::Relaxed);
            self.speaking.store(false, Ordering::Relaxed);
            self.stop_wake.notify_waiters();
            async {}
        }

        fn headset(&self) -> bool {
            self.headset
        }

        fn show(&self, stage: Stage, text: Option<&str>) {
            self.shown.lock().unwrap().push((stage, text.map(str::to_string)));
        }

        fn measured(&self, latency: Latency) {
            self.latencies.lock().unwrap().push(latency);
        }
    }

    fn scene(parts: &[(&str, usize)]) -> Vec<f32> {
        let mut seed = 21;
        let mut audio = noise(300, 0.003, &mut seed);
        for (kind, ms) in parts {
            audio.extend(if *kind == "voix" { voice(*ms, &mut seed) } else { noise(*ms, 0.003, &mut seed) });
        }
        audio
    }

    fn settings() -> Settings {
        Settings { end_silence_ms: 900, idle_seconds: 30, barge_in: true }
    }

    #[tokio::test(start_paused = true)]
    async fn a_sentence_goes_to_alfred_then_his_voice_then_listening_again() {
        let fake = Fake::new(scene(&[("voix", 1_200), ("silence", 6_000), ("voix", 800), ("silence", 3_000)]))
            .transcripts(&["Quelle heure est-il à Tokyo ?", "Merci Alfred"])
            .replies(&[Some("Il est 18 h 42 à Tokyo.")]);
        let (_stop, receiver) = watch::channel(false);
        let end = converse(&fake, &settings(), receiver).await;
        assert_eq!(end, End::Phrase, "« merci Alfred » finit la conversation");
        assert_eq!(*fake.asked.lock().unwrap(), vec!["Quelle heure est-il à Tokyo ?".to_string()]);
        assert_eq!(*fake.said.lock().unwrap(), vec!["Il est 18 h 42 à Tokyo.".to_string()]);
        assert_eq!(
            fake.stages(),
            vec![Stage::Listening, Stage::Thinking, Stage::Speaking, Stage::Listening, Stage::Thinking],
            "écoute → réflexion → voix → réécoute, sans touche"
        );
        // La réflexion montre ce qui a été entendu ; la voix, ce qui est dit.
        let shown = fake.shown.lock().unwrap().clone();
        assert!(shown.contains(&(Stage::Thinking, Some("Quelle heure est-il à Tokyo ?".into()))));
        assert!(shown.contains(&(Stage::Speaking, Some("Il est 18 h 42 à Tokyo.".into()))));
        // Latence : transcription 300 ms, agent 1,2 s, voix 250 ms ; la boucle n’ajoute qu’un relevé au plus.
        let latency = fake.latencies.lock().unwrap()[0];
        assert!((300..=350).contains(&latency.transcribed_ms), "{latency:?}");
        assert!((1_500..=1_550).contains(&latency.replied_ms), "{latency:?}");
        assert!((1_750..=1_800).contains(&latency.voice_ms), "{latency:?}");
        assert_eq!(fake.silenced.load(Ordering::Relaxed), 0);
    }

    /// AP-72 : en appel, la réponse se montre pendant l’écoute, jusqu’à la demande suivante ; un bruit ne l’efface pas.
    #[tokio::test(start_paused = true)]
    async fn a_reply_silenced_by_a_call_stays_shown_while_listening() {
        let fake = Fake::new(scene(&[("voix", 1_200), ("silence", 6_000), ("voix", 800), ("silence", 3_000), ("voix", 800), ("silence", 3_000)]))
            .transcripts(&["Quelle heure est-il à Tokyo ?", "", "Merci Alfred"])
            .replies(&[Some("Il est 18 h 42 à Tokyo.")]);
        fake.in_call.store(true, Ordering::Relaxed);
        let (_stop, receiver) = watch::channel(false);
        assert_eq!(converse(&fake, &settings(), receiver).await, End::Phrase, "la conversation continue");
        let shown = fake.shown.lock().unwrap().clone();
        let listening: Vec<Option<&str>> = shown.iter().filter(|(stage, _)| *stage == Stage::Listening).map(|(_, text)| text.as_deref()).collect();
        let reply = Some("Il est 18 h 42 à Tokyo.");
        assert_eq!(listening, [None, reply, reply]);
        assert!(fake.latencies.lock().unwrap().is_empty(), "rien n’a été dit");
    }

    #[tokio::test(start_paused = true)]
    async fn the_words_show_while_the_sentence_is_spoken() {
        let fake = Fake::new(scene(&[("silence", 2_000), ("voix", 4_000), ("silence", 6_000), ("voix", 800), ("silence", 3_000)]))
            .transcripts(&["Lis mes dix derniers mails et dis-moi lesquels attendent une réponse", "stop"]);
        let (_stop, receiver) = watch::channel(false);
        assert_eq!(converse(&fake, &settings(), receiver).await, End::Phrase);
        let partials = fake.partials.lock().unwrap().clone();
        // Chaque passe reprend toute la phrase, plus longue qu’avant ; la phrase suivante repart de zéro.
        let sentences: Vec<&[usize]> = partials.chunk_by(|before, after| after > before).collect();
        assert_eq!(sentences.len(), 2, "{partials:?}");
        // Une passe à la fois : 4 s de voix et 0,9 s de silence, une passe toutes les 0,7 s au plus vite.
        assert!((4..=7).contains(&sentences[0].len()), "{partials:?}");
        assert!(partials[0] < RATE, "le silence d’avant n’y est pas : {partials:?}");
        assert!(fake.pauses.lock().unwrap().contains(&true), "la phrase se lit d’avance pendant le silence qui la finit");
        assert_eq!(fake.asked.lock().unwrap().len(), 1, "seule la phrase entière part à Alfred");
    }

    #[tokio::test(start_paused = true)]
    async fn speaking_over_alfred_cuts_his_voice_with_a_headset() {
        // La deuxième phrase commence 400 ms après le début de la voix (1,5 s de voix).
        let mut fake = Fake::new(Vec::new()).transcripts(&["Raconte-moi la météo", "Non, plutôt demain", "c’est bon"]);
        fake.voice_length = Duration::from_secs(4);
        let mut seed = 4;
        let mut audio = scene(&[("voix", 1_000)]);
        // Fin de phrase (900 ms) + transcription (300) + agent (1 200) + début de la voix (250) + 400 ms.
        audio.extend(noise(900 + 300 + 1_200 + 250 + 400, 0.003, &mut seed));
        audio.extend(voice(900, &mut seed));
        // La deuxième réponse (4 s) va au bout : « c’est bon » vient après.
        audio.extend(noise(7_000, 0.003, &mut seed));
        audio.extend(voice(600, &mut seed));
        audio.extend(noise(2_000, 0.003, &mut seed));
        *fake.audio.lock().unwrap() = audio.into();
        let (_stop, receiver) = watch::channel(false);
        let started = Instant::now();
        let end = converse(&fake, &settings(), receiver).await;
        assert_eq!(end, End::Phrase);
        assert_eq!(fake.silenced.load(Ordering::Relaxed), 1, "la voix est coupée dès que l’utilisateur parle");
        // La phrase qui a coupé la voix est entendue en entier, puis part à Alfred.
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(asked, vec!["Raconte-moi la météo".to_string(), "Non, plutôt demain".to_string()]);
        assert!(started.elapsed() < Duration::from_secs(16), "{:?}", started.elapsed());
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_headset_alfred_hearing_himself_does_not_cut_his_voice() {
        let mut fake = Fake::new(scene(&[("voix", 1_000), ("silence", 8_000)])).transcripts(&["Quoi de neuf ?"]);
        fake.headset = false;
        let mut seed = 8;
        // Sans casque, le micro entend la voix d’Alfred tout du long.
        *fake.during_voice.lock().unwrap() = voice(1_500, &mut seed).into();
        let (stop, receiver) = watch::channel(false);
        let chosen = settings();
        let run = converse(&fake, &chosen, receiver);
        tokio::pin!(run);
        tokio::select! {
            _ = &mut run => panic!("la conversation continue"),
            _ = tokio::time::sleep(Duration::from_secs(7)) => {}
        }
        assert_eq!(fake.silenced.load(Ordering::Relaxed), 0, "Alfred ne se coupe pas lui-même");
        assert_eq!(fake.said.lock().unwrap().len(), 1);
        assert_eq!(fake.asked.lock().unwrap().len(), 1, "sa propre voix n’est pas reprise comme une phrase");
        stop.send(true).unwrap();
        assert_eq!(run.await, End::Stopped);
    }

    #[tokio::test(start_paused = true)]
    async fn barge_in_can_be_turned_off() {
        let mut fake = Fake::new(Vec::new()).transcripts(&["Bonjour", "stop"]);
        let mut seed = 6;
        let mut audio = scene(&[("voix", 800)]);
        audio.extend(noise(900 + 300 + 1_200 + 250 + 300, 0.003, &mut seed));
        audio.extend(voice(700, &mut seed));
        audio.extend(noise(4_000, 0.003, &mut seed));
        *fake.audio.lock().unwrap() = audio.into();
        fake.voice_length = Duration::from_secs(2);
        let (_stop, receiver) = watch::channel(false);
        let end = converse(&fake, &Settings { barge_in: false, ..settings() }, receiver).await;
        assert_eq!(fake.silenced.load(Ordering::Relaxed), 0, "réglage éteint : la voix va au bout");
        // Ce qui a été dit pendant la voix est perdu ; la conversation finit au délai.
        assert_eq!(end, End::Idle);
        assert_eq!(fake.asked.lock().unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn thirty_seconds_of_silence_end_the_conversation() {
        let fake = Fake::new(Vec::new());
        let (_stop, receiver) = watch::channel(false);
        let started = Instant::now();
        assert_eq!(converse(&fake, &settings(), receiver).await, End::Idle);
        let waited = started.elapsed();
        assert!(waited >= Duration::from_secs(30) && waited < Duration::from_millis(30_600), "{waited:?}");

        // Réglable : 15 s ; jamais (0) ne finit pas seul.
        let fake = Fake::new(Vec::new());
        let (_stop, receiver) = watch::channel(false);
        let started = Instant::now();
        assert_eq!(converse(&fake, &Settings { idle_seconds: 15, ..settings() }, receiver).await, End::Idle);
        assert!(started.elapsed() < Duration::from_secs(16));

        let fake = Fake::new(Vec::new());
        let (stop, receiver) = watch::channel(false);
        let never = Settings { idle_seconds: 0, ..settings() };
        let run = converse(&fake, &never, receiver);
        tokio::pin!(run);
        tokio::select! {
            _ = &mut run => panic!("jamais : la conversation reste ouverte"),
            _ = tokio::time::sleep(Duration::from_secs(120)) => {}
        }
        stop.send(true).unwrap();
        assert_eq!(run.await, End::Stopped);
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_works_at_every_stage() {
        for (wait_ms, stage) in [(500, Stage::Listening), (1_500 + 900 + 100, Stage::Thinking), (300 + 1_000 + 900 + 300 + 1_200 + 500, Stage::Speaking)] {
            let mut fake = Fake::new(scene(&[("voix", 1_000), ("silence", 10_000)])).transcripts(&["Bonjour"]);
            fake.voice_length = Duration::from_secs(5);
            let (stop, receiver) = watch::channel(false);
            let chosen = settings();
            let run = converse(&fake, &chosen, receiver);
            tokio::pin!(run);
            tokio::select! {
                _ = &mut run => panic!("pas encore fini"),
                _ = tokio::time::sleep(Duration::from_millis(wait_ms)) => {}
            }
            assert_eq!(fake.stages().last(), Some(&stage), "attente de {wait_ms} ms");
            stop.send(true).unwrap();
            let before = Instant::now();
            assert_eq!(run.await, End::Stopped);
            assert!(before.elapsed() <= TICK, "arrêt immédiat ({stage:?})");
            if stage == Stage::Speaking {
                assert_eq!(fake.silenced.load(Ordering::Relaxed), 1, "Terminer coupe aussi la voix");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_mute_microphone_or_a_broken_agent_ends_with_the_reason() {
        struct Mute(Fake);
        impl Io for Mute {
            fn take(&self) -> Vec<f32> {
                Vec::new()
            }
            fn transcribe(&self, samples: Vec<f32>) -> impl Future<Output = AppResult<String>> + Send {
                self.0.transcribe(samples)
            }
            fn ask(&self, text: String) -> impl Future<Output = AppResult<Option<String>>> + Send {
                self.0.ask(text)
            }
            fn say(&self, phrase: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<bool>> + Send {
                self.0.say(phrase, started)
            }
            fn silence(&self) -> impl Future<Output = ()> + Send {
                self.0.silence()
            }
            fn headset(&self) -> bool {
                true
            }
            fn show(&self, stage: Stage, text: Option<&str>) {
                self.0.show(stage, text)
            }
        }
        let (_stop, receiver) = watch::channel(false);
        let end = converse(&Mute(Fake::new(Vec::new())), &settings(), receiver).await;
        assert!(matches!(end, End::Failed(ref message) if message.contains("micro")), "{end:?}");

        struct Broken(Fake);
        impl Io for Broken {
            fn take(&self) -> Vec<f32> {
                self.0.take()
            }
            fn transcribe(&self, samples: Vec<f32>) -> impl Future<Output = AppResult<String>> + Send {
                self.0.transcribe(samples)
            }
            fn ask(&self, _text: String) -> impl Future<Output = AppResult<Option<String>>> + Send {
                async { Err(AppError::new("L’agent ne répond pas.")) }
            }
            fn say(&self, phrase: String, started: oneshot::Sender<()>) -> impl Future<Output = AppResult<bool>> + Send {
                self.0.say(phrase, started)
            }
            fn silence(&self) -> impl Future<Output = ()> + Send {
                self.0.silence()
            }
            fn headset(&self) -> bool {
                true
            }
            fn show(&self, stage: Stage, text: Option<&str>) {
                self.0.show(stage, text)
            }
        }
        let (_stop, receiver) = watch::channel(false);
        let end = converse(&Broken(Fake::new(scene(&[("voix", 900), ("silence", 2_000)])).transcripts(&["Bonjour"])), &settings(), receiver).await;
        // La panne est dite, puis Alfred réécoute : seul le silence réglé finit la conversation.
        assert_eq!(end, End::Idle);
    }

    #[tokio::test(start_paused = true)]
    async fn an_empty_transcript_or_a_reply_without_voice_goes_back_to_listening() {
        let fake = Fake::new(scene(&[("voix", 900), ("silence", 2_500), ("voix", 900), ("silence", 4_000), ("voix", 700), ("silence", 2_000)]))
            .transcripts(&["", "Range mon bureau", "c'est tout"])
            .replies(&[None]);
        let (_stop, receiver) = watch::channel(false);
        assert_eq!(converse(&fake, &settings(), receiver).await, End::Phrase);
        assert_eq!(*fake.asked.lock().unwrap(), vec!["Range mon bureau".to_string()]);
        assert!(fake.said.lock().unwrap().is_empty());
        assert!(!fake.stages().contains(&Stage::Speaking));
    }

    #[test]
    fn end_phrases_are_recognised_alone_or_at_the_end_of_a_few_words() {
        for said in ["C’est bon.", "c'est bon", "Merci Alfred !", "Ok, merci.", "That's all", "Thanks Alfred", "OK c'est tout", "Grazie Alfred", "Danke", "Gracias."] {
            assert!(is_end_phrase(said), "{said}");
        }
        for said in [
            "Merci de répondre à Paul que c'est bon pour mardi",
            "c'est bon pour demain ?",
            "Stoppe la musique",
            "Rappelle-moi de dire merci à Paul demain matin",
            "",
        ] {
            assert!(!is_end_phrase(said), "{said}");
        }
    }

    #[test]
    fn settings_stay_within_bounds() {
        assert_eq!(Settings::default(), Settings { end_silence_ms: 900, idle_seconds: 0, barge_in: true });
        // L’ancien défaut gardé avec un autre réglage ne coupe plus la conversation ; un délai choisi, si.
        let old = json!({ "endSilenceMs": 1_200, "idleSeconds": 30, "bargeIn": true });
        assert_eq!(settings_of(Some(old.clone())), Settings { end_silence_ms: 1_200, idle_seconds: 0, barge_in: true });
        let mut chosen = old;
        chosen[IDLE_CHOSEN] = json!(true);
        assert_eq!(settings_of(Some(chosen)).idle_seconds, 30);
        let wild = Settings { end_silence_ms: 50, idle_seconds: 5, barge_in: false }.clamped();
        assert_eq!((wild.end_silence_ms, wild.idle_seconds), (400, 10));
        assert_eq!(Settings { idle_seconds: 0, ..Settings::default() }.clamped().idle_seconds, 0, "jamais");
        let read: Settings = serde_json::from_value(json!({ "endSilenceMs": 1200 })).unwrap();
        assert_eq!(read, Settings { end_silence_ms: 1_200, ..Settings::default() }, "un champ absent prend son défaut");
    }
}
