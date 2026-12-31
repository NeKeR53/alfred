//! Conversation continue (AP-146, `docs/agents-et-pastille.md`) : elle s’enregistre et se transcrit comme une réunion,
//! et Laya dit de chaque phrase si elle est pour Alfred.
//!
//! - **Lancement** : son raccourci (Alt+Maj+C), « Parler en continu » dans le menu de l’icône, ou `pill.live.start`.
//!   Elle lance `Recording::start_conversation` : le genre `conversation` coupe à chaque phrase et efface le son à 7 jours.
//! - **Phrases** : l’enregistreur donne chaque phrase transcrite à [`heard`], sans jamais attendre. Elles se lisent dans
//!   l’ordre ; au-delà de [`MAX_WAITING`] en attente, seules celles qui appellent Alfred restent.
//! - **Décision** : `learned::adresse` (Laya, puis les règles d’adresse). Une demande part comme une dictée ; une demande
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

mod alfred;
#[cfg(test)]
use alfred::{kept, settings_of};
pub use alfred::{active, load, announce, start, stop, command};
pub(crate) use alfred::{heard, recorded};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::kernel::error::{arg, AppError, AppResult};
use super::ties::laya;
use crate::ai::api::{calls_alfred, Action, Call, Choice, Decisions, Source, Speaker, ADDRESS_ID};
use crate::meetings::api::{cosine, AlfredInMeeting, Recording, Voices, NOT_HIM, REJOIN, VOICE_MATCH};
use crate::kernel::state::AppState;
use crate::voice::api::vad::Endpointing;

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

/// Silence qui finit une phrase en conversation à voix haute, tant qu’il n’est pas réglé.
pub const LIVE_END_SILENCE_MS: u32 = 700;

impl Default for Settings {
    fn default() -> Self {
        Self { end_silence_ms: LIVE_END_SILENCE_MS, idle_seconds: 0, barge_in: true }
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
pub(super) const BEHIND: &str = crate::kernel::i18n::fr("Je finis la demande d’avant, puis je prends celle-ci.");
pub(super) const STILL: &str = crate::kernel::i18n::fr("C’est plus long que prévu, j’y travaille encore.");
pub(super) const SHOWN: &str = crate::kernel::i18n::fr("J’ai pris la demande, la suite s’affiche.");
pub(super) const NO_ANSWER: &str = crate::kernel::i18n::fr("Je n’ai pas eu de réponse à cette demande.");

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
            .filter(|(_, likeness)| *likeness >= VOICE_MATCH)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(name, _)| name.clone())
    });
    let likeness = print.zip(user).map(|(print, user)| cosine(print, user));
    if likeness.is_some_and(|likeness| likeness >= VOICE_MATCH) {
        return (Speaker::User, None);
    }
    // En visio, le son du système porte les autres.
    if track == SYSTEM_TRACK || known.is_some() {
        return (Speaker::Other, known);
    }
    // Seul, une phrase qui lui ressemble assez pour être rattachée à sa voix dans la page est la sienne.
    let plausible = voices <= 1 && likeness.is_some_and(|likeness| likeness >= REJOIN);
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
            inner.queue.retain(|(sentence, _)| calls_alfred(&sentence.text) != Call::No);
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
            let read = laya().address_text(&previous, mark, &sentence.text);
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
        let called = calls_alfred(&sentence.text);
        let choice = tokio::time::timeout(READ_WAIT, self.world.read(read)).await.unwrap_or(None);
        // Ce qui s’apprend : la phrase seule, et seulement celle de l’utilisateur.
        let own = (speaker == Speaker::User).then(|| format!("Vous : {}", sentence.text));
        let request = Request { start_ms: sentence.start_ms, text: sentence.text.clone(), context };
        // « Pause », dit par lui devant la vidéo : sans « Alfred ».
        let action = if ordered { Action::Direct } else { laya().address_action(choice, called, speaker, following) };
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
                crate::kernel::blocking::spawn(async move { conversation.proposed(request, by, own).await });
            }
            Action::Help => {
                if !self.helping.swap(true, Ordering::SeqCst) {
                    let conversation = self.clone();
                    let by = if speaker == Speaker::Other { By::Other(name) } else { By::User };
                    crate::kernel::blocking::spawn(async move {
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
        crate::kernel::blocking::spawn(async move { conversation.follow(request).await });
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
            Ended::Failed(reason) => crate::kernel::i18n::tr(&format!("Je n’ai pas pu le faire : {reason}")),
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
    let text = crate::kernel::error::opt_arg::<String>(args, "text")?.unwrap_or_default().trim().to_string();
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

#[cfg(test)]
mod tests;
