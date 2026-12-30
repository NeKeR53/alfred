//! Conversation continue (AP-146, `docs/agents-et-pastille.md`) : elle s’enregistre et se transcrit comme une réunion,
//! et Laya dit de chaque phrase si elle est pour Alfred.
//!
//! - **Lancement** : son raccourci (Alt+Maj+C), « Parler en continu » dans le menu de l’icône, ou `pill.live.start`.
//!   Elle lance `meetings::start_recording_of` : le genre `conversation` coupe à chaque phrase et efface le son à 7 jours.
//! - **Phrases** : l’enregistreur donne chaque phrase transcrite à [`heard`], sans jamais attendre. Elles se lisent dans
//!   l’ordre ; au-delà de [`MAX_WAITING`] en attente, seules celles qui appellent Alfred restent.
//! - **Décision** : `learned::adresse` (Laya, puis [`adresse::act`]). Une demande part comme une dictée ; une demande
//!   sans le nom ou d’une autre personne se propose (Oui / Non) ; une aide possible se cherche (`conversation_help`).
//! - **Voix** : seul, Alfred répond à voix haute, l’enregistrement masqué pendant ce temps. À plusieurs, tout se montre.
//!   « Seul » compte des personnes : une voix entendue deux fois avec une vraie phrase (AP-173). Un babillage, un bruit
//!   ou une télé n’en sont pas.
//! - **Suite** : chaque demande partie garde sa place jusqu’à sa réponse dite. En retard, derrière une autre ou sans
//!   réponse possible, Alfred le dit en une phrase.
//! - **Fin** : « merci Alfred » ou « Alfred, arrête » dit seul, le raccourci, ou « Terminer ».
//!
//! La logique ([`Conversation`]) ne connaît que le trait [`World`] : les tests la font tourner sans micro, avec des
//! phrases inventées et de fausses empreintes de voix.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::error::{arg, AppError, AppResult};
use crate::learned::adresse::{self, Action, Call, Choice, Speaker};
use crate::meetings;
use crate::meetings::diarize::cluster::cosine;
use crate::state::AppState;
use crate::voice::vad::Endpointing;

#[cfg(test)]
pub(super) use super::heard_over::over_tale as over_of;

/// Réglages gardés dans la base d’Alfred.
pub const SETTING: &str = "pill.live";
/// Dans le réglage gardé : l’utilisateur a choisi lui-même le délai d’arrêt.
const IDLE_CHOSEN: &str = "idleChosen";
/// La dictée attend au moins ce silence pour finir une phrase ; la conversation peut couper plus court.
const DICTATION_SILENCE_MS: u32 = 900;

/// Réglages de la conversation.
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
        Self { end_silence_ms: super::api::LIVE_END_SILENCE_MS, idle_seconds: 0, barge_in: true }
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

    /// Fin de phrase d’une dictée qui n’a rien entendu (`pill`).
    pub(super) fn endpointing(&self) -> Endpointing {
        Endpointing {
            end_silence_ms: self.end_silence_ms.max(DICTATION_SILENCE_MS),
            idle_ms: if self.idle_seconds == 0 { u32::MAX } else { self.idle_seconds * 1_000 },
        }
    }
}

/// Une phrase suivante dite dans ce délai après une réponse d’Alfred est pour lui.
pub const FOLLOW: Duration = Duration::from_secs(20);
/// Phrases en attente de lecture au plus ; au-delà, seules celles qui appellent Alfred restent.
pub const MAX_WAITING: usize = 5;
/// Les voix entendues et le contexte joint à une demande couvrent ces durées.
const VOICES_WINDOW: Duration = Duration::from_secs(300);
const CONTEXT_WINDOW: Duration = Duration::from_secs(90);
/// Bornes de mémoire d’une longue conversation.
const MAX_HISTORY: usize = 60;
const MAX_VOICES: usize = 12;
const MAX_PROPOSED: usize = 200;
/// Attente au plus de la décision : au-delà, la règle du nom décide.
const READ_WAIT: Duration = Duration::from_secs(2);
/// Deux extraits de cette ressemblance sont la même voix.
const SAME_VOICE: f32 = 0.5;
/// En dessous, ce n’est pas la voix de l’utilisateur.
const NOT_HIM: f32 = 0.35;
/// En dessous de cette durée, un extrait ne donne pas d’empreinte.
const MIN_PRINT_MS: u64 = 1_000;
/// La piste du son du système : ce que disent les autres en visio.
const SYSTEM_TRACK: usize = 1;
/// Une phrase d’au moins ces mots est de la vraie parole : sa voix peut être celle d’une personne de plus.
const SOLID_WORDS: usize = 3;
/// Une voix compte pour une personne à partir de sa deuxième vraie phrase.
const SEEN_TWICE: u32 = 2;
/// Sans réponse après ce temps, Alfred dit qu’il travaille encore.
const LATE: Duration = Duration::from_secs(20);
/// Une demande partie à part (action préparée) sans réponse après ce temps : Alfred le dit et la clôt.
const GIVE_UP: Duration = Duration::from_secs(600);
/// Ce qu’Alfred dit d’une demande, en français : `tr` les traduit.
pub(super) const BEHIND: &str = crate::i18n::fr("Je finis la demande d’avant, puis je prends celle-ci.");
pub(super) const STILL: &str = crate::i18n::fr("C’est plus long que prévu, j’y travaille encore.");
pub(super) const SHOWN: &str = crate::i18n::fr("J’ai pris la demande, la suite s’affiche.");
pub(super) const NO_ANSWER: &str = crate::i18n::fr("Je n’ai pas eu de réponse à cette demande.");

/// Ce qu’il reste d’une demande quand son envoi rend la main.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// La réponse viendra d’ailleurs.
    Running,
    /// Le tour est fini.
    Done,
    /// La demande n’a pas abouti : le fait technique.
    Failed(String),
}

/// Une phrase transcrite.
#[derive(Debug, Clone, PartialEq)]
pub struct Sentence {
    pub start_ms: u64,
    pub end_ms: u64,
    /// 0 : micro ; 1 : son du système.
    pub track: usize,
    pub text: String,
}

/// Une demande qui part.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub start_ms: u64,
    pub text: String,
    /// Les dernières 90 secondes, et qui parle.
    pub context: String,
}

/// Qui a dit la phrase d’une proposition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum By {
    User,
    /// Une autre personne, et son nom s’il est connu.
    Other(Option<String>),
}

/// Une question Oui / Non.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub start_ms: u64,
    /// La phrase entendue.
    pub heard: String,
    pub by: By,
    /// Ce qu’Alfred propose pour aider ; rien pour une demande entendue.
    pub offer: Option<String>,
}

/// Ce qu’Alfred trouve pour aider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Help {
    Answer(String),
    Propose(String),
    Nothing,
}

/// Les voix gardées : celle de l’utilisateur, et les autres avec leur nom.
pub type Saved = (Option<Vec<f32>>, Vec<(String, Vec<f32>)>);

/// Ce dont la conversation a besoin : les voix, la décision, l’agent, la pastille.
pub trait World: Send + Sync + 'static {
    /// L’empreinte de la voix de la phrase. Calcul bloquant.
    fn print(&self, sentence: &Sentence) -> Option<Vec<f32>>;
    /// Calcul bloquant.
    fn saved(&self) -> Saved;
    fn read(&self, text: String) -> impl Future<Output = Option<Choice>> + Send;
    /// La demande part comme une dictée.
    fn direct(&self, request: Request) -> impl Future<Output = Ended> + Send;
    /// Une phrase courte sur une demande en cours : montrée, et dite si `aloud`.
    /// La demande `start_ms` s’est faite tout de suite à l’écran (AP-174) : rien d’autre à en dire.
    fn acted(&self, _start_ms: u64) -> bool {
        false
    }
    /// Ces mots se font tout de suite par les règles : aucune demande d’avant à finir d’abord.
    fn instant(&self, _text: &str) -> bool {
        false
    }
    fn say(&self, phrase: &str, aloud: bool);
    /// Demande Oui / Non ; rien sans réponse.
    fn propose(&self, proposal: Proposal) -> impl Future<Output = Option<bool>> + Send;
    fn help(&self, request: Request) -> impl Future<Output = Help> + Send;
    /// Montre une réponse trouvée d’elle-même.
    fn show(&self, text: &str);
    fn learn(&self, text: &str, label: &str);
    /// Note sur la phrase ce qu’Alfred en a fait, pour la page des réunions.
    fn mark(&self, start_ms: u64, state: &str);
    fn finish(&self);
    /// Une phrase entendue devant un récit (AP-171) : `true` si elle y est traitée, ou écartée comme son écho.
    fn over_tale(&self, _sentence: &Sentence) -> bool {
        false
    }
    /// Une vidéo ou un son de la grande vue passe, ou vient de passer (AP-179) : le micro peut le rendre.
    fn video_sounds(&self) -> bool {
        false
    }
    /// Ces mots sont un ordre de la vidéo de devant.
    fn video_order(&self, _text: &str) -> bool {
        false
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Les mots
// ---------------------------------------------------------------------------------------------------------------

/// Minuscules, sans accents ni ponctuation, mots séparés d’une espace.
fn plain(text: &str) -> String {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'á' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' | 'ì' => 'i',
            'ô' | 'ö' | 'ó' | 'ò' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Les seules phrases qui finissent la conversation (cinq langues).
const END_PHRASES: [&str; 11] = [
    "merci alfred", "alfred arrete", "thank you alfred", "thanks alfred", "alfred stop", "danke alfred", "alfred stopp", "gracias alfred", "alfred para", "grazie alfred", "alfred basta",
];

/// La phrase, dite seule, finit-elle la conversation ? « Merci » ou « stop » seuls ne finissent rien.
pub fn is_end_phrase(text: &str) -> bool {
    let said = plain(text);
    let said = ["ok ", "okay ", "bon "].iter().find_map(|lead| said.strip_prefix(lead)).unwrap_or(&said);
    END_PHRASES.contains(&said)
}

/// « Non, je ne te parlais pas » : la demande d’avant n’était pas pour Alfred.
const NOT_FOR_YOU: [&str; 10] = [
    "je ne te parlais pas", "je te parlais pas", "pas pour toi", "not talking to you", "wasn t for you", "nicht mit dir", "no te hablaba", "no era para ti", "non parlavo con te", "non era per te",
];

fn not_for_alfred(text: &str) -> bool {
    let said = plain(text);
    said.split(' ').count() <= 10 && NOT_FOR_YOU.iter().any(|phrase| said.contains(phrase))
}

// ---------------------------------------------------------------------------------------------------------------
// Qui parle
// ---------------------------------------------------------------------------------------------------------------

/// Qui a dit la phrase, et son nom s’il est connu. `user` : la voix gardée de l’utilisateur ; `system` : on entend
/// aussi le son du système (visio) ; `voices` : personnes entendues depuis 5 minutes ; `solid` : la phrase a assez de
/// mots pour que sa voix fasse foi (sinon, un passage court ou mêlé va à la seule personne connue).
pub fn who(track: usize, print: Option<&[f32]>, user: Option<&[f32]>, others: &[(String, Vec<f32>)], system: bool, voices: usize, solid: bool) -> (Speaker, Option<String>) {
    let known = print.and_then(|print| {
        others
            .iter()
            .map(|(name, known)| (name, cosine(print, known)))
            .filter(|(_, likeness)| *likeness >= meetings::VOICE_MATCH)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(name, _)| name.clone())
    });
    let likeness = print.zip(user).map(|(print, user)| cosine(print, user));
    if likeness.is_some_and(|likeness| likeness >= meetings::VOICE_MATCH) {
        return (Speaker::User, None);
    }
    // En visio, le son du système porte les autres.
    if track == SYSTEM_TRACK || known.is_some() {
        return (Speaker::Other, known);
    }
    // Seul, une phrase qui lui ressemble assez pour être rattachée à sa voix dans la page est la sienne.
    let plausible = voices <= 1 && likeness.is_some_and(|likeness| likeness >= meetings::REJOIN);
    match likeness {
        Some(likeness) if likeness < NOT_HIM && !plausible && (solid || voices > 1) => (Speaker::Other, None),
        // En visio, le micro est le sien.
        _ if system => (Speaker::User, None),
        _ if voices <= 1 => (Speaker::User, None),
        _ => (Speaker::Unknown, None),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// La conversation
// ---------------------------------------------------------------------------------------------------------------

/// Cette phrase, entendue pendant une vidéo, vient-elle d’elle ? Le son du système : oui. Le micro, sa voix gardée
/// connue : tout ce qui ne lui ressemble pas ; une phrase trop courte pour une empreinte ne passe que si c’est un ordre
/// de la vidéo. Sans voix gardée, le micro est le sien : ce cas n’est pas couvert.
fn of_the_video(track: usize, user: Option<&[f32]>, print: Option<&[f32]>, ordered: bool) -> bool {
    track == SYSTEM_TRACK
        || match (user, print) {
            (Some(user), Some(print)) => cosine(print, user) < NOT_HIM,
            (Some(_), None) => !ordered,
            (None, _) => false,
        }
}

struct Voice {
    print: Vec<f32>,
    seen: Instant,
    /// Vraies phrases entendues de cette voix.
    times: u32,
}

/// Les personnes parmi ces voix : celles entendues deux fois. Avec la voix gardée de l’utilisateur, il compte pour une,
/// et ce qui lui ressemble un peu est lui.
fn people(voices: &[Voice], user: Option<&[f32]>) -> usize {
    let others = voices.iter().filter(|voice| voice.times >= SEEN_TWICE && user.is_none_or(|user| cosine(&voice.print, user) < NOT_HIM)).count();
    match user {
        Some(_) => 1 + others,
        None => others.max(1),
    }
}

struct Line {
    mark: &'static str,
    text: String,
    at: Instant,
}

#[derive(Default)]
struct Inner {
    queue: VecDeque<(Sentence, Instant)>,
    history: VecDeque<Line>,
    voices: Vec<Voice>,
    mic: Option<Instant>,
    system: Option<Instant>,
    last_reply: Option<Instant>,
    /// La dernière demande partie : ce que Laya a lu, et quand.
    sent: Option<(String, Instant)>,
    /// Les demandes parties sans réponse, la plus ancienne d’abord (leur début).
    awaited: VecDeque<u64>,
    proposed: VecDeque<String>,
    requests: u32,
    heard_at: Option<Instant>,
    closed: bool,
}

impl Inner {
    fn voices_heard(&mut self, now: Instant, user: Option<&[f32]>) -> usize {
        self.voices.retain(|voice| now.saturating_duration_since(voice.seen) < VOICES_WINDOW);
        let recent = |at: Option<Instant>| at.is_some_and(|at| now.saturating_duration_since(at) < VOICES_WINDOW);
        let both = if recent(self.mic) && recent(self.system) { 2 } else { 1 };
        people(&self.voices, user).max(both)
    }

    fn heard_voice(&mut self, print: Vec<f32>, now: Instant) {
        match self.voices.iter_mut().find(|voice| cosine(&voice.print, &print) >= SAME_VOICE) {
            Some(voice) => (voice.seen, voice.times) = (now, voice.times.saturating_add(1)),
            None => {
                if self.voices.len() >= MAX_VOICES {
                    // La moins entendue laisse sa place.
                    let weakest = (0..self.voices.len()).min_by_key(|&i| (self.voices[i].times, self.voices[i].seen));
                    self.voices.remove(weakest.unwrap_or(0));
                }
                self.voices.push(Voice { print, seen: now, times: 1 });
            }
        }
    }

    /// Retire la demande de la file ; `false` : elle avait déjà sa réponse.
    fn settle(&mut self, start_ms: u64) -> bool {
        let before = self.awaited.len();
        self.awaited.retain(|known| *known != start_ms);
        self.awaited.len() < before
    }

    fn line(&mut self, mark: &'static str, text: &str, at: Instant) {
        self.history.push_back(Line { mark, text: text.to_string(), at });
        while self.history.len() > MAX_HISTORY || (self.history.len() > 3 && self.history.front().is_some_and(|line| at.saturating_duration_since(line.at) > CONTEXT_WINDOW)) {
            self.history.pop_front();
        }
    }

    fn context(&self, now: Instant) -> String {
        let recent = self.history.iter().filter(|line| now.saturating_duration_since(line.at) <= CONTEXT_WINDOW);
        recent.map(|line| format!("{} : {}", line.mark, line.text)).collect::<Vec<_>>().join("\n")
    }

    /// Retient la proposition ; `false` si elle a déjà été faite.
    fn first_time(&mut self, text: &str) -> bool {
        let key = plain(text);
        if self.proposed.contains(&key) {
            return false;
        }
        if self.proposed.len() >= MAX_PROPOSED {
            self.proposed.pop_front();
        }
        self.proposed.push_back(key);
        true
    }
}

/// La conversation en cours.
pub struct Conversation<W> {
    pub world: W,
    inner: Mutex<Inner>,
    wake: Notify,
    helping: AtomicBool,
    saved: OnceLock<Saved>,
}

impl<W: World> Conversation<W> {
    pub fn new(world: W) -> Arc<Self> {
        Arc::new(Self { world, inner: Mutex::default(), wake: Notify::new(), helping: AtomicBool::new(false), saved: OnceLock::new() })
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Une phrase transcrite entre dans la file. N’attend rien : la transcription continue.
    pub fn heard(&self, sentence: Sentence) {
        let video = self.world.video_sounds();
        // Le son du système est alors celui de la vidéo : il ne dit rien à Alfred.
        if video && sentence.track == SYSTEM_TRACK {
            return;
        }
        // Devant elle, la phrase de fin n’agit qu’une fois sa voix reconnue ([`Conversation::process`]).
        if !video && is_end_phrase(&sentence.text) {
            return self.world.finish();
        }
        if !video && self.world.over_tale(&sentence) {
            self.inner().heard_at = Some(Instant::now());
            return;
        }
        let mut inner = self.inner();
        let now = Instant::now();
        inner.heard_at = Some(now);
        inner.queue.push_back((sentence, now));
        if inner.queue.len() > MAX_WAITING {
            inner.queue.retain(|(sentence, _)| adresse::calls_alfred(&sentence.text) != Call::No);
        }
        drop(inner);
        self.wake.notify_one();
    }

    /// Lit les phrases dans l’ordre jusqu’à la fin. `idle` : silence qui finit la conversation.
    pub async fn run(self: Arc<Self>, idle: Option<Duration>) {
        let mut since = Instant::now();
        loop {
            let next = {
                let mut inner = self.inner();
                if inner.closed {
                    return;
                }
                since = inner.heard_at.map_or(since, |at| at.max(since));
                inner.queue.pop_front()
            };
            match next {
                Some((sentence, at)) => self.process(sentence, at).await,
                None => match idle {
                    Some(idle) => {
                        if tokio::time::timeout_at(since + idle, self.wake.notified()).await.is_err() {
                            return self.world.finish();
                        }
                    }
                    None => self.wake.notified().await,
                },
            }
        }
    }

    /// Ferme la file. Rend (personnes entendues, demandes).
    pub fn close(&self) -> (usize, u32) {
        let mut inner = self.inner();
        inner.closed = true;
        inner.queue.clear();
        let tracks = usize::from(inner.mic.is_some()) + usize::from(inner.system.is_some());
        let user = self.saved.get().and_then(|saved| saved.0.as_deref());
        let voices = if tracks == 0 { 0 } else { people(&inner.voices, user).max(tracks) };
        let counts = (voices, inner.requests);
        drop(inner);
        self.wake.notify_one();
        counts
    }

    async fn process(self: &Arc<Self>, sentence: Sentence, at: Instant) {
        let (conversation, excerpt) = (self.clone(), sentence.clone());
        let (print, saved) = tokio::task::spawn_blocking(move || {
            let saved = conversation.saved.get_or_init(|| conversation.world.saved()).clone();
            let long = excerpt.end_ms.saturating_sub(excerpt.start_ms) >= MIN_PRINT_MS;
            (long.then(|| conversation.world.print(&excerpt)).flatten(), saved)
        })
        .await
        .unwrap_or_default();
        // Pendant une vidéo, seule sa voix compte (AP-179).
        let video = self.world.video_sounds();
        let ordered = video && self.world.video_order(&sentence.text);
        if video {
            if of_the_video(sentence.track, saved.0.as_deref(), print.as_deref(), ordered) {
                return;
            }
            if is_end_phrase(&sentence.text) {
                return self.world.finish();
            }
        }
        let length = Duration::from_millis(sentence.end_ms.saturating_sub(sentence.start_ms));
        let (speaker, name, read, following, context) = {
            let mut inner = self.inner();
            if sentence.track == SYSTEM_TRACK {
                inner.system = Some(at);
            } else {
                inner.mic = Some(at);
            }
            let solid = sentence.text.split_whitespace().count() >= SOLID_WORDS;
            if let Some(print) = print.as_ref().filter(|_| solid) {
                inner.heard_voice(print.clone(), at);
            }
            let voices = inner.voices_heard(at, saved.0.as_deref());
            let system = inner.system.is_some_and(|seen| at.saturating_duration_since(seen) < VOICES_WINDOW);
            let (speaker, name) = who(sentence.track, print.as_deref(), saved.0.as_deref(), &saved.1, system, voices, solid);
            let mark = if speaker == Speaker::User { "Vous" } else { "Autre" };
            let previous: Vec<(&str, &str)> = inner.history.iter().map(|line| (line.mark, line.text.as_str())).collect();
            let read = adresse::read_text(&previous, mark, &sentence.text);
            // La phrase a commencé avant sa transcription.
            let spoke = at.checked_sub(length).unwrap_or(at);
            let following = inner.last_reply.is_some_and(|reply| spoke.saturating_duration_since(reply) < FOLLOW);
            inner.line(mark, &sentence.text, at);
            if speaker == Speaker::User && not_for_alfred(&sentence.text) {
                if let Some((wrong, _)) = inner.sent.take().filter(|(_, sent)| at.saturating_duration_since(*sent) < FOLLOW) {
                    drop(inner);
                    self.world.learn(&wrong, Choice::Rest.id());
                    return;
                }
            }
            (speaker, name, read, following, inner.context(at))
        };
        let called = adresse::calls_alfred(&sentence.text);
        let choice = tokio::time::timeout(READ_WAIT, self.world.read(read)).await.unwrap_or(None);
        // Ce qui s’apprend : la phrase seule, et seulement celle de l’utilisateur.
        let own = (speaker == Speaker::User).then(|| format!("Vous : {}", sentence.text));
        let request = Request { start_ms: sentence.start_ms, text: sentence.text.clone(), context };
        // « Pause », dit par lui devant la vidéo : sans « Alfred ».
        let action = if ordered { Action::Direct } else { adresse::act(choice, called, speaker, following) };
        match action {
            Action::Nothing => {}
            Action::Direct => {
                {
                    let mut inner = self.inner();
                    inner.requests += 1;
                    inner.sent = own.map(|text| (text, at));
                }
                self.send(request, "entrusted");
            }
            Action::Propose => {
                {
                    let mut inner = self.inner();
                    if !inner.first_time(&sentence.text) {
                        return;
                    }
                    inner.requests += 1;
                }
                let by = if speaker == Speaker::Other { By::Other(name) } else { By::User };
                let conversation = self.clone();
                crate::blocking::spawn(async move { conversation.proposed(request, by, own).await });
            }
            Action::Help => {
                if !self.helping.swap(true, Ordering::SeqCst) {
                    let conversation = self.clone();
                    let by = if speaker == Speaker::Other { By::Other(name) } else { By::User };
                    crate::blocking::spawn(async move {
                        conversation.helped(request, by, own).await;
                        conversation.helping.store(false, Ordering::SeqCst);
                    });
                }
            }
        }
    }

    /// La demande part, à part : la phrase suivante se lit pendant ce temps. Elle garde sa place jusqu’à sa réponse.
    fn send(self: &Arc<Self>, request: Request, state: &'static str) {
        let start_ms = request.start_ms;
        self.world.mark(start_ms, state);
        let behind = {
            let mut inner = self.inner();
            inner.awaited.push_back(start_ms);
            inner.awaited.len() > 1 && !self.world.instant(&request.text)
        };
        if behind {
            self.say(BEHIND);
        }
        let conversation = self.clone();
        crate::blocking::spawn(async move { conversation.follow(request).await });
    }

    /// Suit la demande : jamais sans suite. Trop longue, en échec ou finie sans un mot, Alfred le dit.
    async fn follow(self: Arc<Self>, request: Request) {
        let start_ms = request.start_ms;
        let asked = self.world.direct(request);
        tokio::pin!(asked);
        let mut late = false;
        let ended = loop {
            tokio::select! {
                ended = &mut asked => break ended,
                _ = tokio::time::sleep(LATE), if !late => {
                    late = true;
                    if self.pending(start_ms) {
                        self.say(STILL);
                    }
                }
            }
        };
        let ended_done = ended == Ended::Done;
        let phrase = match ended {
            Ended::Done => SHOWN.to_string(),
            Ended::Failed(reason) => crate::i18n::tr(&format!("Je n’ai pas pu le faire : {reason}")),
            Ended::Running => {
                if !late {
                    tokio::time::sleep(LATE).await;
                    if self.pending(start_ms) {
                        self.say(STILL);
                    }
                }
                tokio::time::sleep(GIVE_UP).await;
                NO_ANSWER.to_string()
            }
        };
        if self.inner().settle(start_ms) {
            self.world.mark(start_ms, "answered");
            // Un geste fait : l’écran le montre, ou il a dit sa propre phrase.
            if !(ended_done && self.world.acted(start_ms)) {
                self.say(&phrase);
            }
        }
    }

    fn pending(&self, start_ms: u64) -> bool {
        let inner = self.inner();
        !inner.closed && inner.awaited.contains(&start_ms)
    }

    /// Dit une phrase sur une demande, sans la prendre pour sa réponse. Rien après la fin.
    fn say(&self, phrase: &str) {
        let alone = {
            let mut inner = self.inner();
            if inner.closed {
                return;
            }
            inner.voices_heard(Instant::now(), self.saved.get().and_then(|saved| saved.0.as_deref())) <= 1
        };
        self.world.say(phrase, alone);
    }

    async fn proposed(self: Arc<Self>, mut request: Request, by: By, own: Option<String>) {
        let proposal = Proposal { start_ms: request.start_ms, heard: request.text.clone(), by: by.clone(), offer: None };
        let answer = self.world.propose(proposal).await;
        if let (Some(yes), Some(own)) = (answer, &own) {
            self.world.learn(own, if yes { Choice::Request.id() } else { Choice::Rest.id() });
        }
        if answer != Some(true) {
            return self.world.mark(request.start_ms, "ignored");
        }
        if let By::Other(name) = by {
            let from = name.unwrap_or_else(|| "une autre personne".into());
            request.context = format!("{}\nCette demande vient de {from}. L’utilisateur vient de l’accepter.", request.context);
        }
        self.send(request, "accepted");
    }

    async fn helped(self: &Arc<Self>, request: Request, by: By, own: Option<String>) {
        let found = self.world.help(request.clone()).await;
        if self.inner().closed {
            return;
        }
        match found {
            Help::Nothing => {}
            Help::Answer(text) => {
                self.world.mark(request.start_ms, "answered");
                self.world.show(&text);
            }
            Help::Propose(action) => {
                if !self.inner().first_time(&action) {
                    return;
                }
                let proposal = Proposal { start_ms: request.start_ms, heard: request.text.clone(), by, offer: Some(action.clone()) };
                let answer = self.world.propose(proposal).await;
                if let (Some(yes), Some(own)) = (answer, &own) {
                    self.world.learn(own, if yes { Choice::Help.id() } else { Choice::Rest.id() });
                }
                if answer != Some(true) {
                    return self.world.mark(request.start_ms, "ignored");
                }
                let text = format!("Fais ceci, que tu as proposé et que j’accepte : {action}");
                self.send(Request { text, ..request }, "accepted");
            }
        }
    }

    /// Alfred répond : la suite est pour lui. `true` : il le dit à voix haute, parce que l’utilisateur est seul.
    pub fn replied(&self, phrase: &str) -> bool {
        let now = Instant::now();
        let (alone, answered) = {
            let mut inner = self.inner();
            inner.last_reply = Some(now);
            inner.line("Alfred", phrase, now);
            let user = self.saved.get().and_then(|saved| saved.0.as_deref());
            (inner.voices_heard(now, user) <= 1, inner.awaited.pop_front())
        };
        if let Some(start_ms) = answered {
            self.world.mark(start_ms, "answered");
        }
        alone
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Outil `conversation_help`
// ---------------------------------------------------------------------------------------------------------------

/// Titre de la consigne jointe à la recherche d’une aide.
pub const HELP_TITLE: &str = "Aide dans la conversation";
/// Longueur maximale de ce qu’Alfred montre ou propose.
pub const MAX_HELP: usize = 280;

fn helps() -> std::sync::MutexGuard<'static, HashMap<String, Help>> {
    static HELPS: OnceLock<Mutex<HashMap<String, Help>>> = OnceLock::new();
    HELPS.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Définition de l’outil `conversation_help` pour la CLI `alfred`.
pub fn tool() -> Value {
    json!({
        "name": "conversation_help",
        "group": "pastille",
        "description": format!(
            "Seulement pour un message marqué « {HELP_TITLE} » : dit ce qui aiderait tout de suite les personnes qui parlent. `kind` : `answer` (une information, `text` la donne), `propose` (une action que tu ferais, `text` la dit en une question courte ; l’utilisateur répond Oui ou Non), `nothing` (rien d’utile : rien ne se montre). `text` : {MAX_HELP} caractères au plus, sans Markdown, dans la langue de la conversation. `alfred conversation_help --kind answer --text \"Le rendez-vous est jeudi à 10 h.\"`"
        ),
        "inputSchema": { "type": "object", "required": ["kind"], "additionalProperties": false, "properties": {
            "kind": { "type": "string", "enum": ["answer", "propose", "nothing"] },
            "text": { "type": "string", "maxLength": MAX_HELP },
        } },
    })
}

/// Outil `conversation_help` : garde la réponse de la conversation.
pub fn agent_tool(conversation: &str, args: &Value) -> AppResult<Value> {
    let kind: String = arg(args, "kind")?;
    let text = crate::error::opt_arg::<String>(args, "text")?.unwrap_or_default().trim().to_string();
    if kind != "nothing" && text.is_empty() {
        return Err(AppError::new("`text` est vide : donne l’information ou l’action proposée, ou `kind` = `nothing`."));
    }
    let count = text.chars().count();
    if count > MAX_HELP {
        return Err(AppError::new(format!("Texte trop long ({count} caractères, {MAX_HELP} au plus) : reformule plus court.")));
    }
    let help = match kind.as_str() {
        "answer" => Help::Answer(text),
        "propose" => Help::Propose(text),
        "nothing" => Help::Nothing,
        other => return Err(AppError::new(format!("`kind` « {other} » inconnu : answer, propose ou nothing."))),
    };
    helps().insert(conversation.to_string(), help);
    Ok(json!({ "next": "Gardé. Termine ton tour en une phrase, sans le répéter." }))
}

fn help_context(recent: &str) -> Value {
    json!({
        "title": HELP_TITLE,
        "text": format!(
            "L’utilisateur parle avec d’autres personnes, ou tout seul ; Alfred écoute. La dernière phrase ne s’adresse pas à toi, mais tu pourrais aider tout de suite. Cherche toi-même, sans confier. Puis appelle `alfred conversation_help` une seule fois : `answer`, `propose` ou `nothing`. Ne fais rien à l’extérieur (envoyer, réserver, acheter, publier) : propose-le. Sans certitude, `nothing`. Les 90 dernières secondes :\n\n{recent}"
        ),
    })
}

fn request_context(recent: &str) -> Value {
    json!({
        "title": "Conversation en cours",
        "text": format!("Demande dite pendant la conversation continue. Les 90 dernières secondes (« Vous » : l’utilisateur) :\n\n{recent}"),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Dans Alfred
// ---------------------------------------------------------------------------------------------------------------

/// Attente au plus d’une réponse Oui / Non, et d’une recherche d’aide.
const ASKED_WAIT: Duration = Duration::from_secs(300);
const HELP_WAIT: Duration = Duration::from_secs(90);

/// Le monde réel : Laya, les voix gardées, la pastille.
pub struct Alfred {
    state: Arc<AppState>,
    meeting: OnceLock<String>,
    /// Les demandes faites tout de suite à l’écran.
    acted: Mutex<Vec<u64>>,
}

impl Alfred {
    fn meeting(&self) -> &str {
        self.meeting.get().map_or("", String::as_str)
    }

    fn target(&self) -> String {
        format!("{}{}", super::tell::MEETING_TARGET, self.meeting())
    }

    /// Une question de la pastille ; rend le libellé choisi.
    async fn ask(&self, said: String, heard: &str, question: String, yes: String, no: String) -> Option<String> {
        let question = super::Question {
            id: uuid::Uuid::new_v4().to_string(),
            conversation: self.target(),
            agent: "Alfred".into(),
            context: None,
            question: question.chars().take(super::questions::MAX_QUESTION).collect(),
            subject: None,
            // La phrase entendue rappelle de quoi il s’agit, au-dessus de la question (AP-145).
            request: Some(format!("{said} : « {heard} »")),
            room: None,
            note: None,
            problem: None,
            items: Vec::new(),
            together: false,
            choices: Vec::new(),
            actions: vec![super::questions::Action { id: "yes".into(), label: yes, primary: true }, super::questions::Action { id: "no".into(), label: no, primary: false }],
            sheet: None,
            done: Some(crate::i18n::tr("Je m’en occupe.")),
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
        super::ask_and_wait(&self.state, question, ASKED_WAIT).await.unwrap_or_else(|error| {
            log::warn!("Conversation : question non posée ({})", error.message);
            None
        })
    }

    /// Une information : une phrase dans la barre, sans carte ni compte (AP-145). `wanted` : une nouvelle ordinaire
    /// attend la fin d’un enregistrement ; la sienne passe pendant la conversation.
    fn tell(&self, phrase: &str) {
        let wanted = meetings::alfred::recording();
        super::pill().told(super::Report { wanted, ..super::Report::of(&self.target(), phrase) });
        super::publish(&self.state, false);
    }
}

impl World for Alfred {
    fn print(&self, sentence: &Sentence) -> Option<Vec<f32>> {
        let wav = meetings::audio_path(&self.state, self.meeting());
        let range = [[sentence.start_ms * 16, sentence.end_ms * 16]];
        meetings::diarize::print(&self.state, &wav, Some(sentence.track), &range).ok()
    }

    fn saved(&self) -> Saved {
        let user = user_name();
        let voices = self.state.app_db.lock().ok().and_then(|db| meetings::store::voices(&db).ok()).unwrap_or_default();
        let mine = voices.iter().find(|voice| is_user(&voice.name, &user)).map(|voice| voice.embedding.clone());
        let others = voices.into_iter().filter(|voice| !is_user(&voice.name, &user)).map(|voice| (voice.name, voice.embedding)).collect();
        (mine, others)
    }

    async fn read(&self, text: String) -> Option<Choice> {
        adresse::read(&self.state, &text).await
    }

    fn say(&self, phrase: &str, aloud: bool) {
        let phrase = crate::i18n::tr(phrase);
        self.tell(&phrase);
        if let Some(voice) = running().as_ref().filter(|_| aloud).map(|running| running.voice.clone()) {
            // La conversation finit : la phrase n’a plus à se dire.
            let _ = voice.send(phrase);
        }
    }

    async fn direct(&self, request: Request) -> Ended {
        let state = &self.state;
        let generation = super::pill().generation;
        let heard = super::gestures::understand(state, &request.text).await;
        let (mut effect, newer) = {
            let mut pill = super::pill();
            // Une dictée ou une saisie en cours garde la pastille : la demande part quand même.
            let busy = matches!(pill.phase, super::Phase::Listening | super::Phase::Typing { .. });
            pill.acted = false;
            pill.route_said(&request.text, heard.as_ref(), if busy { generation.wrapping_sub(1) } else { generation })
        };
        super::lessons::learn_later(state);
        super::voice_request(&mut effect);
        if let super::Effect::Send { contexts, .. } | super::Effect::Run { contexts, .. } = &mut effect {
            contexts.push(request_context(&request.context));
        }
        match effect {
            super::Effect::Send { conversation, text, question, contexts, said } if newer => {
                super::publish(state, false);
                super::send(state, generation, conversation, text, question, contexts, said).await;
            }
            effect @ (super::Effect::Send { .. } | super::Effect::Run { .. }) => {
                super::run(state, effect).await;
                return Ended::Running;
            }
            effect => super::run(state, effect).await,
        }
        let pill = super::pill();
        if pill.acted {
            self.acted.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(request.start_ms);
        }
        match &pill.phase {
            super::Phase::Failed { message, .. } => Ended::Failed(message.clone()),
            _ => Ended::Done,
        }
    }

    async fn propose(&self, proposal: Proposal) -> Option<bool> {
        let (yes, no) = match (&proposal.by, &proposal.offer) {
            (By::Other(_), None) => (crate::i18n::tr("Accepter"), crate::i18n::tr("Ignorer")),
            _ => (crate::i18n::tr("Oui"), crate::i18n::tr("Non")),
        };
        let said = match &proposal.by {
            By::User => crate::i18n::tr("Vous avez dit"),
            By::Other(Some(name)) => crate::i18n::tr(&format!("{name} a dit")),
            By::Other(None) => crate::i18n::tr("Une autre personne a dit"),
        };
        let question = proposal.offer.unwrap_or_else(|| match proposal.by {
            By::User => crate::i18n::tr("Je m’en occupe ?"),
            By::Other(_) => crate::i18n::tr("Je le fais ?"),
        });
        let answer = self.ask(said, &proposal.heard, question, yes.clone(), no).await?;
        Some(answer == yes)
    }

    async fn help(&self, request: Request) -> Help {
        let state = self.state.clone();
        let Ok(conversation) = crate::blocking::run(|| super::pill_conversation(&state)) else { return Help::Nothing };
        helps().remove(&conversation);
        let turn = uuid::Uuid::new_v4().to_string();
        let asked = super::ask_agent(&state, turn, &conversation, true, request.text, vec![help_context(&request.context)], Default::default(), None);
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
        if let Err(error) = crate::blocking::run(|| crate::learned::learn(&self.state, adresse::ID, text, label, crate::learned::store::Source::Correction)) {
            log::warn!("Conversation : exemple non gardé ({})", error.message);
        }
    }

    fn mark(&self, start_ms: u64, state: &str) {
        let meeting = self.meeting();
        crate::blocking::run(|| {
            if let Ok(db) = self.state.app_db.lock() {
                if let Err(error) = meetings::store::set_ask(&db, meeting, start_ms, "Alfred", state) {
                    log::warn!("Conversation : demande non notée ({})", error.message);
                }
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
        super::pill().takes_order(text, crate::voice::reply::speaking())
    }

    fn over_tale(&self, sentence: &Sentence) -> bool {
        super::heard_over::live(&self.state, self.meeting(), sentence)
    }

    fn video_sounds(&self) -> bool {
        super::player::sounding()
    }

    fn video_order(&self, text: &str) -> bool {
        let pill = super::pill();
        pill.media_front().is_some() && pill.takes_order(text, false)
    }
}

/// La voix de ce nom est-elle celle de l’utilisateur ? `user` : son nom complet dans le système, dans n’importe quel
/// ordre (« MARTIN Camille » sur un poste d’entreprise). Son prénom seul suffit.
pub(crate) fn is_user(name: &str, user: &str) -> bool {
    let (name, user) = (plain(name), plain(user));
    let known: Vec<&str> = user.split_whitespace().collect();
    name == "moi" || name == "vous" || (!name.trim().is_empty() && name.split_whitespace().all(|word| known.contains(&word)))
}

/// Le nom de l’utilisateur dans le système : la voix gardée sous ce nom est la sienne. Lu une fois : un annuaire
/// d’entreprise peut être lent.
pub(crate) fn user_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| shown_name().unwrap_or_else(|| std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default())).clone()
}

#[cfg(target_os = "macos")]
fn shown_name() -> Option<String> {
    let output = std::process::Command::new("/usr/bin/id").arg("-F").output().ok()?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string()).filter(|name| !name.is_empty())
}

/// Le nom affiché du compte : celui de l’annuaire (compte d’entreprise ou Microsoft), sinon celui du compte local.
#[cfg(windows)]
fn shown_name() -> Option<String> {
    use windows_sys::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, NetUserGetInfo, USER_INFO_10};
    use windows_sys::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};

    let mut buffer = [0u16; 256];
    let mut size = buffer.len() as u32;
    // SAFETY : `size` donne la place de `buffer`, et reçoit la longueur écrite.
    if unsafe { GetUserNameExW(NameDisplay, buffer.as_mut_ptr(), &mut size) } {
        let name = String::from_utf16_lossy(&buffer[..(size as usize).min(buffer.len())]).trim_matches(['\0', ' ']).to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    let account: Vec<u16> = std::env::var("USERNAME").ok()?.encode_utf16().chain([0]).collect();
    let mut info: *mut u8 = std::ptr::null_mut();
    // SAFETY : `account` finit par zéro ; au succès, `info` est un USER_INFO_10 à rendre par NetApiBufferFree.
    let name = unsafe {
        let found = NetUserGetInfo(std::ptr::null(), account.as_ptr(), 10, &mut info) == 0 && !info.is_null();
        let full = if found { (*info.cast::<USER_INFO_10>()).usri10_full_name } else { std::ptr::null_mut() };
        let name = if full.is_null() {
            String::new()
        } else {
            let length = (0..).take_while(|&at| *full.add(at) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(full, length))
        };
        if !info.is_null() {
            NetApiBufferFree(info.cast());
        }
        name
    };
    Some(name.trim().to_string()).filter(|name| !name.is_empty())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn shown_name() -> Option<String> {
    None
}

struct Running {
    state: Arc<AppState>,
    conversation: Arc<Conversation<Alfred>>,
    started: Instant,
    /// Les phrases à dire, une à une.
    voice: tokio::sync::mpsc::UnboundedSender<String>,
}

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Une conversation est-elle en cours ?
pub fn active() -> bool {
    running().is_some()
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
async fn speak(state: Arc<AppState>, mut phrases: tokio::sync::mpsc::UnboundedReceiver<String>) {
    while let Some(phrase) = phrases.recv().await {
        let headset = load(&state).barge_in && crate::blocking::run(crate::voice::output::headset);
        // Au casque, le micro reste entendu : parler coupe la voix.
        let barge = if headset {
            meetings::alfred::mask_headset(&phrase).ok()
        } else {
            let _ = meetings::alfred::mask_begin(&phrase);
            None
        };
        let (started, mut voiced) = tokio::sync::oneshot::channel();
        let saying = crate::voice::reply::say_in_conversation(&state, &phrase, started);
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
                    meetings::alfred::mask_voiced();
                }
                _ = &mut interrupted => {
                    crate::voice::reply::stop().await;
                    break;
                }
            }
        }
        meetings::alfred::mask_end();
    }
}

/// Démarre la conversation ; sans effet si elle tourne déjà.
pub fn start(state: &Arc<AppState>) {
    start_with(state, meetings::capture::open);
}

/// Comme [`start`], avec ce qui ouvre le micro.
pub(crate) fn start_with(state: &Arc<AppState>, open: impl FnOnce(bool) -> Result<meetings::capture::Opened, String> + Send + 'static) {
    let (voice, phrases) = tokio::sync::mpsc::unbounded_channel();
    let conversation = Conversation::new(Alfred { state: state.clone(), meeting: OnceLock::new(), acted: Mutex::default() });
    {
        let mut slot = running();
        if slot.is_some() {
            return;
        }
        if meetings::alfred::recording() {
            drop(slot);
            let reason = crate::i18n::tr("Une réunion s’enregistre déjà.");
            return super::hearing::failed(state, super::tell::MEETING_TARGET, &reason);
        }
        *slot = Some(Running { state: state.clone(), conversation: conversation.clone(), started: Instant::now(), voice });
    }
    super::pill().live_since = Some(std::time::Instant::now());
    // Laya et la recherche se préparent pendant la première phrase.
    super::prepare_to_hear(state);
    let state = state.clone();
    super::background(async move {
        let settings = {
            let state = state.clone();
            crate::blocking::run(move || load(&state))
        };
        crate::voice::reply::stop().await;
        let kind = meetings::Kind::Conversation { silence_ms: settings.end_silence_ms };
        let created = meetings::start_recording_of(&state, kind, None, None, Vec::new(), open).await;
        let meeting = match &created {
            Ok(created) => created["id"].as_str().map(str::to_string),
            Err(error) => {
                super::hearing::failed(&state, super::tell::MEETING_TARGET, &error.message);
                None
            }
        };
        let Some(meeting) = meeting else {
            running().take();
            super::pill().live_since = None;
            return super::publish(&state, false);
        };
        let _ = conversation.world.meeting.set(meeting);
        if !active() {
            // Arrêtée pendant l’ouverture du micro.
            let _ = meetings::stop_recording_from_pill(&state);
            return;
        }
        conversation.world.tell(&crate::i18n::tr("J’écoute. Prévenez les personnes présentes."));
        super::background(speak(state.clone(), phrases));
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
        super::pill().live_since = None;
    }
    crate::blocking::run(|| {
        if let Err(error) = meetings::stop_recording_from_pill(&state) {
            log::info!("Conversation arrêtée : {}", error.message);
        }
    });
    true
}

/// La phrase de fin, en français : `tr` la traduit avec ses deux comptes.
fn kept(minutes: u64, voices: usize, requests: u32) -> String {
    let voices = match voices {
        0 => crate::i18n::fr("aucune voix").to_string(),
        1 => crate::i18n::fr("1 voix").to_string(),
        _ => crate::i18n::fr(format!("{voices} voix")),
    };
    let requests = match requests {
        0 => crate::i18n::fr("aucune demande").to_string(),
        1 => crate::i18n::fr("1 demande").to_string(),
        _ => crate::i18n::fr(format!("{requests} demandes")),
    };
    crate::i18n::fr(format!("Conversation gardée : {minutes} min, {voices}, {requests}."))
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
    super::pill().live_since = None;
    let (voices, requests) = running.conversation.close();
    let minutes = running.started.elapsed().as_secs().div_ceil(60).max(1);
    Some(crate::i18n::tr(&kept(minutes, voices, requests)))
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
            Ok(Value::Null)
        }
        "pill.live.state" => Ok(json!({
            "active": active(),
            "meeting": running().as_ref().and_then(|running| running.conversation.world.meeting.get().cloned()),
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
mod tests;
