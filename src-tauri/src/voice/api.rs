//! Micro, dictée, lecture à voix haute.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn voice::api::…>()` (`docs/domaines.md`).

pub mod audio;
pub mod marks;
pub mod spoken;
pub mod vad;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

pub use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
pub use crate::kernel::contracts::user::TurnOrigin as Origin;

/// Dire une phrase à voix haute.
pub trait Speech: Send + Sync {
    /// Garde une phrase, déjà vérifiée, que l’utilisateur a demandé à entendre : elle se dit à la fin du tour.
    fn say_at_the_end(&self, conversation: &str, phrase: String, voice: Option<&str>);
    /// La phrase à dire à la fin du tour commencé à `since`, qui a répondu `reply`, ou rien (AP-134).
    fn turn_phrase(&self, conversation: &str, since: i64, reply: &str, question: Option<&str>, origin: Origin) -> Option<String>;
    /// Celui qui a répondu `reply` dans `conversation`, au tour commencé à `since`.
    fn replier(&self, state: &AppState, conversation: &str, reply: &str, since: i64) -> Speaker;
    /// Dit la phrase quand son tour vient. `false` : rien n’est dit, le texte reste affiché.
    fn say_in_turn<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, asked: bool, speaker: &'a Speaker) -> BoxFuture<'a, AppResult<bool>>;
    /// Une phrase de la conversation vocale continue. `false` : un appel ou un autre son l’a fait taire.
    fn say_in_conversation<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, started: oneshot::Sender<()>) -> BoxFuture<'a, AppResult<bool>>;
    /// Dit la phrase sans regarder les autres applications : dans la réunion.
    fn say_live<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, started: oneshot::Sender<()>) -> BoxFuture<'a, AppResult<()>>;
    /// Une étape d’un récit (AP-129).
    fn tell<'a>(&'a self, state: &'a Arc<AppState>, phrase: &'a str, speaker: &'a Speaker, started: oneshot::Sender<()>) -> BoxFuture<'a, Told>;
    /// Qui parlera quand `phrase` sera dite par un chemin qui ne le précise pas.
    fn remember_speaker(&self, phrase: &str, speaker: Speaker);
    /// Peut-il parler dans la réunion ?
    fn meeting_voice(&self) -> MeetingVoice;
    /// La voix joue aussi sur `also` (le micro de réunion), ou revient à la seule sortie par défaut.
    fn route<'a>(&'a self, state: &'a Arc<AppState>, also: Option<&'a str>) -> BoxFuture<'a, AppResult<()>>;
    /// Joue un court extrait sonore jusqu’à sa fin ou `stop`. Bloquant.
    fn play_clip(&self, samples: &[f32], rate: u32, stop: &AtomicBool) -> Result<(), String>;
}

/// Faire taire Alfred, et savoir s’il parle ou se tait.
pub trait Silencing: Send + Sync {
    /// Coupe la lecture en cours.
    fn stop(&self) -> BoxFuture<'_, ()>;
    /// « Arrêter » : la lecture et les phrases en attente.
    fn hush(&self) -> BoxFuture<'_, ()>;
    /// Comme `stop`, sans attendre, et seulement s’il parle.
    fn hush_now(&self);
    fn speaking(&self) -> bool;
    /// Ce qui coupe la voix en ce moment (appel, micro, son).
    fn muted(&self) -> Option<Hush>;
    /// Les réponses aux demandes écrites dans la pastille se lisent-elles ?
    fn reads_typed(&self, state: &AppState) -> bool;
}

/// Écouter par le micro d’Alfred. `who` : qui le tient ([`PILL_OWNER`]).
pub trait Microphone: Send + Sync {
    fn listen<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<()>>;
    /// Le son de l’écoute en cours, à suivre sans le vider ; `None` tant que le micro n’est pas ouvert.
    fn ear<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, Option<Ear>>;
    /// Ferme le micro et le rend, sans attendre la transcription.
    fn finish<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<Heard>>;
    fn cancel<'a>(&'a self, state: &'a Arc<AppState>, who: &'a str) -> BoxFuture<'a, AppResult<()>>;
    /// Une autre application est en appel.
    fn in_call(&self) -> BoxFuture<'_, bool>;
    /// La sortie son est un casque. Lit le système : hors du fil principal.
    fn headset(&self) -> bool;
}

/// La réunion à côté de la voix. Tenu par `meetings`.
pub trait Gathering: Send + Sync {
    /// Une écoute tourne-t-elle ?
    fn recording(&self) -> bool;
    /// L’utilisateur parle à Alfred (`on`) : l’enregistrement n’écrit pas ces mots.
    fn dictation(&self, on: bool);
    /// Les personnes dont Alfred connaît la voix.
    fn known_people(&self, state: &AppState) -> AppResult<Vec<String>>;
}

/// Voir [`SoundReading::cutter`].
pub type Cutter = Box<dyn FnMut(Option<&[f32]>) -> Vec<(u64, u64)> + Send>;

/// Lire un son comme une réunion le fait. Tenu par `meetings`.
pub trait SoundReading: Send + Sync {
    /// Décode un fichier audio à `rate` Hz, morceau par morceau, tant que `each` rend `true`. `scratch` : fichier de travail.
    fn read_sound(&self, input: &Path, scratch: &Path, rate: u32, each: &mut dyn FnMut(&[f32]) -> bool) -> Result<u64, String>;
    /// La découpe d’un son (16 kHz mono) sur ses silences : avec du son, rend les morceaux terminés (bornes en
    /// échantillons) ; sans, le dernier.
    fn cutter(&self) -> Cutter;
    /// Une phrase qu’un modèle invente sur du bruit ou de la musique, à ne pas garder.
    fn invented(&self, text: &str) -> bool;
    /// Le modèle de transcription local qui sert (identifiant, fichier).
    fn transcription_model(&self, state: &AppState) -> AppResult<(String, PathBuf)>;
}

/// Les agents qui parlent par la voix, et le fil où leurs phrases s’écrivent. Tenu par `agents`.
pub trait Cast: Send + Sync {
    /// Agent d’une conversation.
    fn agent_of(&self, state: &AppState, conversation: &str) -> String;
    fn name_of(&self, state: &AppState, agent: &str) -> Option<String>;
    fn names(&self, state: &AppState) -> AppResult<Vec<String>>;
    /// Les questions posées depuis `since` lisibles dans le fil : identifiant et texte.
    fn asked_since(&self, state: &AppState, since: i64) -> AppResult<Vec<(String, String)>>;
    fn mark_said(&self, state: &AppState, id: &str, said: &str) -> AppResult<()>;
    /// Écrit dans le fil une phrase dite à l’utilisateur ; `source` : ce qui l’a déclenchée.
    fn write_spoken(&self, state: &AppState, agent: &str, text: &str, source: Option<&str>);
}

/// Le silence que l’utilisateur a demandé. Tenu par `desk`.
pub trait AskedSilence: Send + Sync {
    fn silenced(&self) -> bool;
}

/// Les modèles de dictée et de voix, et leurs réglages.
pub trait Dictation: Send + Sync {
    /// Une commande `voice.*`, telle que l’écran l’envoie ; `None` : inconnue.
    fn command<'a>(&'a self, state: &'a Arc<AppState>, command: &'a str, args: &'a Value) -> BoxFuture<'a, Option<AppResult<Value>>>;
    /// Les réglages de la voix, tels qu’ils sont rangés.
    fn settings(&self, state: &AppState) -> AppResult<Value>;
    /// De quoi montrer la voix d’Alfred parmi les modèles.
    fn speech_setup(&self, state: &AppState) -> AppResult<SpeechSetup>;
    /// La dictée locale est prête : modèle choisi et présent.
    fn ready(&self, state: &AppState) -> bool;
    /// Le modèle de transcription choisi, présent ou non.
    fn choice(&self, state: &AppState) -> AppResult<DictationChoice>;
    fn model(&self, id: &str) -> Option<Model>;
    /// Un modèle est-il déjà choisi dans les réglages de la voix ?
    fn chosen(&self, state: &AppState) -> AppResult<bool>;
    /// Range `id`, déjà téléchargé, comme modèle choisi, sans relancer le moteur.
    fn keep(&self, state: &AppState, id: &str) -> AppResult<()>;
    /// Les modèles de dictée à montrer, `current` étant le choisi.
    fn levels(&self, state: &AppState, current: &str) -> AppResult<Value>;
    /// Télécharge `id` ; `done` suit la réussite.
    fn download(&self, state: &Arc<AppState>, id: &str, done: Downloaded) -> AppResult<()>;
    /// La dictée se sert tout de suite de `id`, déjà téléchargé.
    fn use_model<'a>(&'a self, state: &'a Arc<AppState>, id: &'a str) -> BoxFuture<'a, AppResult<()>>;
    /// Un fournisseur de la dictée ou de la voix a changé.
    fn reload<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, ()>;
    /// Un transcripteur local à soi, sur ce modèle.
    fn transcriber(&self, state: &AppState, model: PathBuf, language: &str) -> AppResult<Arc<dyn Transcriber>>;
}

/// La bibliothèque des voix.
pub trait Voices: Send + Sync {
    /// La voix que `said` désigne ; jamais une erreur, un conseil si elle manque.
    fn wanted(&self, state: &AppState, said: &str) -> Wanted;
    /// La voix `id` n’a pas pu servir à sa dernière phrase.
    fn failed(&self, id: &str) -> bool;
    /// La ligne des consignes d’un agent : les voix qu’il peut prendre.
    fn session_line(&self, state: &AppState) -> Option<String>;
    fn library(&self, state: &AppState) -> AppResult<Vec<LibraryVoice>>;
}

/// Suite d’un téléchargement réussi : l’état, et l’identifiant du modèle.
pub type Downloaded = Box<dyn FnOnce(Arc<AppState>, &'static str) -> BoxFuture<'static, ()> + Send>;

/// Le son d’une écoute en cours, 16 kHz mono.
pub struct Ear(pub Box<dyn Fn(usize) -> Vec<f32> + Send + Sync>);

impl Ear {
    /// Les échantillons depuis le `from`ᵉ.
    pub fn since(&self, from: usize) -> Vec<f32> {
        (self.0)(from)
    }
}

/// Une écoute finie, micro fermé : son texte attend le modèle.
pub struct Heard(pub Box<dyn FnOnce() -> BoxFuture<'static, AppResult<String>> + Send>);

impl Heard {
    pub fn text(self) -> BoxFuture<'static, AppResult<String>> {
        (self.0)()
    }
}

/// Un modèle de dictée qu’Alfred sait télécharger.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: &'static str,
    pub label: &'static str,
    /// Son fichier, s’il est sur cet ordinateur.
    pub path: Option<PathBuf>,
}

/// La voix d’Alfred : ce qui sert, ce qu’il lui faut, et les fichiers Kokoro indiqués.
#[derive(Debug, Clone)]
pub struct SpeechSetup {
    pub backend: String,
    /// La carte graphique suffit à la voix d’Alfred.
    pub fits: bool,
    /// Taille du modèle de la voix d’Alfred.
    pub bytes: u64,
    pub kokoro_python: Option<PathBuf>,
    pub kokoro_model: Option<PathBuf>,
    pub kokoro_voices: Option<PathBuf>,
}

/// Les voix qui ne sont pas dans la bibliothèque. `ALFRED` est aussi celui qui parle quand personne d’autre n’est nommé.
pub const ALFRED: &str = "alfred";
/// La voix du démarrage, jamais une voix de la bibliothèque : « Répondre en réunion ».
pub const USUAL: &str = "usual";
/// Propriétaire de l’écoute ouverte par le raccourci de la pastille (AP-2).
pub const PILL_OWNER: &str = "pill";

/// Un mot et ses bornes en millisecondes depuis le début du son transcrit.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Word(pub u64, pub u64, pub String);

/// Ce qu’un son dit : le texte, sa sûreté et, si le moteur les donne, le temps de chaque mot.
#[derive(Clone, Debug, Default)]
pub struct Transcribed {
    pub text: String,
    pub sure: Option<f32>,
    pub words: Vec<Word>,
}

/// Un backend de reconnaissance : transcribe.cpp en local, ou un service. Rendu par [`Dictation::transcriber`], jamais
/// demandé à l’état : d’où `pub(crate)`, hors de `every_contract_is_registered`.
pub(crate) trait Transcriber: Send + Sync {
    /// Transcrit `samples` (16 kHz mono) et rend le texte nettoyé.
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>>;

    /// Le texte et, si le modèle la donne, la probabilité moyenne de ses mots (un service distant ne la donne pas).
    fn transcribe_scored(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<(String, Option<f32>), VoiceError>> {
        Box::pin(async move { Ok((self.transcribe(samples).await?, None)) })
    }

    /// Avec le temps de chaque mot (un service distant ne le donne pas).
    fn transcribe_timed(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<Transcribed, VoiceError>> {
        Box::pin(async move {
            let (text, sure) = self.transcribe_scored(samples).await?;
            Ok(Transcribed { text, sure, words: Vec::new() })
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("réglages vocaux invalides : {0}")]
    Config(String),
    #[error("modèle de dictée introuvable : {}", .0.display())]
    ModelMissing(PathBuf),
    #[error("impossible de lancer {program} : {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("transcription impossible : {0}")]
    Transcription(String),
    #[error("micro indisponible : {0}")]
    Capture(String),
    /// Micro ouvert, mais aucun son n'en sort (coupé, débranché, ou refusé par le système).
    #[error("le micro ne donne aucun son")]
    Mute,
    #[error("synthèse vocale impossible : {0}")]
    Speech(String),
    #[error("aucune écoute en cours")]
    NotListening,
    #[error("moteur vocal arrêté")]
    Closed,
}

/// Qui parle, et d’où vient la phrase (AP-66).
#[derive(Debug, Clone, PartialEq)]
pub struct Speaker {
    /// Agent qui parle (identifiant) ; Alfred par défaut.
    pub agent: String,
    /// Ce qui l’a déclenchée : une automatisation, une page, une notification, une réunion.
    pub source: Option<String>,
    /// La conversation qui répond : elle montre la phrase comme dite (AP-145).
    pub reply: Option<String>,
    /// La phrase est déjà écrite là où l’utilisateur la lit : aucune trace dans le fil d’Alfred (AP-153).
    pub written: bool,
    /// La réponse de ce tour, quand le fil d’Alfred la montre : ses phrases n’ont pas de trace (AP-159).
    pub shown: Option<String>,
    /// Début du tour : les questions posées depuis se lisent dans le fil (AP-159) ; `0` : aucun tour.
    pub since: i64,
    /// Une réécoute : ni trace ni ligne de journal.
    pub replay: bool,
    /// La voix demandée pour cette phrase (`library`) ; absente : la principale.
    pub voice: Option<String>,
    /// Il a demandé à l’entendre : un récit se dit même pendant une réunion (AP-171).
    pub aloud: bool,
}

/// Ce qu’est devenue une étape d’un récit (AP-129).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// Dite jusqu’au bout.
    Whole,
    /// Voix éteinte, appel, réunion, autre son, panne : ses mots se lisent.
    Silent,
    /// « Arrêter la voix », ou un micro qui s’ouvre.
    Stopped,
}

/// Pourquoi une réponse attendue à la voix ne se dirait pas, pour l’écran (AP-89). « Ne pas déranger » n’en est pas une :
/// elle se dit quand même (AP-134).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Hush {
    /// Un appel est en cours.
    Call,
    /// Le micro est ouvert par une autre application.
    Mic,
    /// Du son sort des haut-parleurs.
    Sound,
}

/// Alfred peut-il parler dans la réunion ? Ne dépend pas du pont : son micro à lui est la sortie du processus de la voix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeetingVoice {
    /// L’utilisateur ne veut pas que la réunion l’entende.
    Off,
    /// Aucun micro virtuel.
    Missing,
    /// Le micro virtuel où parler.
    Ready(String),
}

/// Une voix de la bibliothèque : son son est `voices/<id>.wav`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryVoice {
    pub id: String,
    pub name: String,
    /// Ce que dit son enregistrement, mot pour mot.
    pub text: String,
    pub seconds: f32,
    pub created_at: i64,
}

/// La voix demandée par un agent : son identifiant et son nom, et ce qu’il faut lui dire (jamais une erreur).
#[derive(Debug, Default, PartialEq)]
pub struct Wanted {
    pub id: Option<String>,
    /// Son nom, s’il diffère de la voix principale : la grande vue le montre.
    pub name: Option<String>,
    pub hint: Option<String>,
}

/// Le modèle de transcription local choisi dans Réglages → Modèles d’IA : le même pour la dictée, les réunions et
/// les fichiers audio, quel que soit son moteur (Parakeet, Qwen3-ASR, Whisper ou un fichier).
#[derive(Debug, Clone, PartialEq)]
pub struct DictationChoice {
    /// Identifiant du modèle téléchargé par Alfred ; `None` : un fichier indiqué à la main.
    pub id: Option<String>,
    /// Nom montré à l’utilisateur.
    pub label: String,
    /// Son fichier, s’il est sur cet ordinateur.
    pub path: Option<std::path::PathBuf>,
}

/// Le message d’un modèle choisi mais absent : il nomme ce modèle et dit où le télécharger.
pub fn missing_model_message(label: &str) -> String {
    crate::kernel::i18n::fr(format!("Le modèle {label} n’est pas téléchargé : téléchargez-le dans Réglages › Modèles › Voir, entendre, chercher."))
}

/// Les façons de dire « ma voix » dans les cinq langues.
const MINE: [&str; 5] = ["ma voix", "my voice", "meine stimme", "mi voz", "la mia voce"];
/// Ce qui précède un nom sans en faire partie.
const BEFORE: [&str; 11] = ["avec", "with", "mit", "con", "in", "la voix de", "the voice of", "la voz de", "la voce di", "voix de", "voix"];

/// La voix que `said` désigne (casse, accents, « avec … » ignorés) : un identifiant de la bibliothèque, ou `alfred`.
pub fn named(voices: &[LibraryVoice], said: &str) -> Option<String> {
    let mut said = words(said).join(" ");
    loop {
        if let Some(voice) = voices.iter().find(|voice| words(&voice.name).join(" ") == said) {
            return Some(voice.id.clone());
        }
        match BEFORE.iter().find_map(|before| said.strip_prefix(before)?.strip_prefix(' ')) {
            Some(rest) => said = rest.to_string(),
            None => break,
        }
    }
    if said == ALFRED {
        return Some(ALFRED.into());
    }
    let mine = || voices.iter().find(|voice| MINE.contains(&words(&voice.name).join(" ").as_str()));
    MINE.contains(&said.as_str()).then(mine).flatten().map(|voice| voice.id.clone())
}

pub(crate) fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'á' | 'ä' | 'ã' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' | 'ì' => 'i',
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect();
    folded.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// Fermer un flux prend quelques millisecondes.
const CLOSE_TIMEOUT: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 2_000 });
/// Attend la fin du fil d’un flux qui se ferme, au plus [`CLOSE_TIMEOUT`]. Un pilote peut ne jamais rendre la main (casque
/// débranché, WASAPI) : sans borne, « Arrêter » ne revenait pas, le verrou de la voix restait pris et Alfred n’entendait
/// plus rien. Le fil abandonné finit seul ; son flux n’écrit plus que dans un tampon oublié. `false` : abandonné.
pub(crate) fn closed(thread: std::thread::JoinHandle<()>) -> bool {
    let asked = std::time::Instant::now();
    while !thread.is_finished() {
        if asked.elapsed() >= CLOSE_TIMEOUT {
            log::warn!("Le son ne se ferme pas après {} s : son fil est abandonné.", CLOSE_TIMEOUT.as_secs_f32());
            return false;
        }
        std::thread::park_timeout(Duration::from_millis(5));
    }
    let _ = thread.join();
    true
}

/// Ce qui fait aussi du son hors de la voix (la réécoute d’une réunion) se coupe avec elle. Sans état : « Arrêter »
/// n’en reçoit pas.
static ALSO_STOPS: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

pub fn stops_with(stop: fn()) {
    let _ = ALSO_STOPS.set(stop);
}

pub(crate) fn stop_the_rest() {
    if let Some(stop) = ALSO_STOPS.get() {
        stop();
    }
}

/// Ce que l’utilisateur peut faire quand le micro ne s’ouvre pas.
pub fn mic_help() -> &'static str {
    if cfg!(windows) {
        crate::kernel::i18n::fr("Vérifiez qu’un micro est branché et choisi par défaut (Paramètres Windows → Système → Son), et que les applications de bureau y ont accès (Paramètres Windows → Confidentialité et sécurité → Microphone).")
    } else {
        crate::kernel::i18n::fr("Vérifiez qu’un micro est branché et choisi comme entrée (Réglages du système → Son), et qu’Alfred y a accès (Réglages du système → Confidentialité et sécurité → Micro).")
    }
}
