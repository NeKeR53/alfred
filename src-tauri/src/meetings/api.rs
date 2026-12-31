//! Enregistrer, transcrire et résumer une réunion.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn meetings::api::…>()` (`docs/domaines.md`).


use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Voir [`Recording::cutter`].
pub type Cutter = Box<dyn FnMut(Option<&[f32]>) -> Vec<(u64, u64)> + Send>;

/// L’écoute en cours (réunion ou conversation continue), et le son que les réunions savent lire.
pub trait Recording: Send + Sync {
    /// Une écoute tourne-t-elle ?
    fn recording(&self) -> bool;
    /// Ouvre le micro pour une conversation continue ; rend la réunion créée. `silence_ms` : la phrase part à ce silence.
    fn start_conversation<'a>(&'a self, state: &'a Arc<AppState>, silence_ms: u32) -> BoxFuture<'a, AppResult<Value>>;
    fn stop(&self, state: &AppState) -> AppResult<Value>;
    /// L’utilisateur parle à Alfred (`on`) : l’enregistrement n’écrit pas ces mots.
    fn dictation(&self, on: bool);
    /// Note sur le passage qui commence à `start_ms` ce qu’il a demandé à `agent`, et où cela en est.
    fn note_ask(&self, state: &AppState, meeting: &str, start_ms: u64, agent: &str, ask: &str) -> AppResult<()>;
    /// Décode un fichier audio à `rate` Hz, morceau par morceau, tant que `each` rend `true`. `scratch` : fichier de travail.
    fn read_sound(&self, input: &Path, scratch: &Path, rate: u32, each: &mut dyn FnMut(&[f32]) -> bool) -> Result<u64, String>;
    /// La découpe d’un son (16 kHz mono) sur ses silences, comme une réunion : avec du son, rend les morceaux terminés
    /// (bornes en échantillons) ; sans, le dernier.
    fn cutter(&self) -> Cutter;
    /// Une phrase qu’un modèle invente sur du bruit ou de la musique, à ne pas garder.
    fn invented(&self, text: &str) -> bool;
}

/// Alfred dans l’écoute en cours : ce qu’il vient d’entendre, et le silence écrit pendant qu’il parle.
pub trait AlfredInMeeting: Send + Sync {
    /// Les `window` dernières secondes, après avoir attendu leur transcription `wait` au plus.
    fn recent<'a>(&'a self, state: &'a Arc<AppState>, window: Duration, wait: Duration) -> BoxFuture<'a, AppResult<Recent>>;
    /// Il va dire `text` : ni le micro ni le son du système ne l’écrivent, le texte est écrit à son nom.
    fn speech_begins(&self, text: &str) -> AppResult<()>;
    /// Il va dire `text` devant un micro qui écoute. Au casque (`headset`), le micro reste entendu : rend de quoi
    /// apprendre que l’utilisateur parle par-dessus. Sinon, comme [`AlfredInMeeting::speech_begins`].
    fn speech_starts(&self, text: &str, headset: bool) -> AppResult<Option<oneshot::Receiver<()>>>;
    fn speech_heard(&self);
    fn speech_ends(&self);
}

/// Les voix : celles qui sont gardées, et le nom à donner à celles d’une réunion.
pub trait Voices: Send + Sync {
    fn names(&self, state: &AppState) -> AppResult<Vec<String>>;
    /// L’empreinte de la voix entendue sur cette piste entre ces instants. Calcul bloquant.
    fn print(&self, state: &AppState, meeting: &str, track: usize, start_ms: u64, end_ms: u64) -> AppResult<Vec<f32>>;
    /// La voix sans nom à demander, hors de celles déjà demandées.
    fn unknown(&self, state: &AppState, meeting: &str, asked: &[Moment]) -> AppResult<Option<Unknown>>;
    fn matched(&self, said: &str, known: &[String]) -> Match;
    fn name_at(&self, state: &AppState, meeting: &str, at: Moment) -> AppResult<Option<String>>;
    fn moment_of(&self, state: &AppState, meeting: &str, name: &str) -> AppResult<Option<Moment>>;
    fn is_kept(&self, state: &AppState, name: &str) -> AppResult<bool>;
    fn give(&self, state: &AppState, meeting: &str, at: Moment, name: &str) -> AppResult<()>;
    fn keep(&self, state: &AppState, meeting: &str, at: Moment, name: &str) -> AppResult<()>;
    fn refuse(&self, state: &AppState, meeting: &str, at: Moment, voice: &str) -> AppResult<()>;
    /// Annule le dernier nommage de la réunion.
    fn undo_naming(&self, state: &AppState, meeting: &str) -> AppResult<()>;
    /// Fait réentendre la voix de ce moment.
    fn play(&self, state: &Arc<AppState>, meeting: &str, at: Moment) -> AppResult<()>;
    /// Remplace le dernier nom donné : il s’annule, puis `name` se donne.
    fn give_instead(&self, state: &AppState, meeting: &str, at: Moment, name: &str) -> AppResult<()>;
    /// La voix gardée de l’utilisateur, et celles des autres avec leur nom.
    fn user_and_others(&self, state: &AppState) -> (Option<Vec<f32>>, Vec<(String, Vec<f32>)>);
    /// Est-ce la voix d’une autre personne ? Sans empreinte sûre, c’est la sienne. Calcul bloquant.
    fn is_someone_else(&self, state: &AppState, meeting: &str, track: usize, start_ms: u64, end_ms: u64) -> bool;
}

/// La suite d’une réunion finie : la liste à cocher et le sort de chaque action.
pub trait Followups: Send + Sync {
    /// `None` : plus rien à choisir.
    fn card(&self, state: &AppState, meeting: &str) -> Option<View>;
    /// Accepte les propositions cochées, écarte les autres ; rend ce qui est accepté.
    fn take(&self, state: &AppState, meeting: &str, checked: &[String]) -> AppResult<Vec<Proposal>>;
}

/// Les modèles dont les réunions se servent.
pub trait Models: Send + Sync {
    fn diarization_status(&self, state: &AppState) -> Value;
    fn diarization_installed(&self, state: &AppState) -> bool;
    /// Lance le téléchargement et rend l’état du modèle.
    fn download_diarization(&self, state: &Arc<AppState>) -> Value;
    /// Le modèle de transcription local qui sert (identifiant, fichier).
    fn transcription_model(&self, state: &AppState) -> AppResult<(String, PathBuf)>;
}

// ---------------------------------------------------------------------------------------------------------------
// Les données échangées, et les calculs sans état
// ---------------------------------------------------------------------------------------------------------------

/// Les dernières secondes d’une réunion, pour l’agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub meeting: String,
    pub title: String,
    /// Une ligne par passage : `[mm:ss] Nom : texte` (`?` sans nom).
    pub transcript: String,
    pub passages: usize,
    /// La transcription a rattrapé la coupe (sinon, la question n’est peut-être pas encore transcrite).
    pub complete: bool,
}

/// Un moment de la réunion, sur une piste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub start: u64,
    pub end: u64,
    pub track: Option<usize>,
}

/// Une voix gardée.
pub struct KeptVoice {
    pub id: String,
    pub name: String,
    /// L’empreinte du dernier locuteur nommé avec ce nom : le dernier nommage fait foi, sans moyenne.
    pub embedding: Vec<f32>,
    /// Nombre de fois où la voix a été nommée.
    pub samples: i64,
    /// La réunion et le locuteur d’où vient l’empreinte (rien pour une voix d’avant).
    pub source_meeting: Option<String>,
    pub source_speaker: Option<i64>,
}

/// Le nom proposé.
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub name: String,
    /// Sa voix gardée.
    pub voice: Option<String>,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// Sa voix ressemble à la voix gardée.
    Sounds,
    /// Quelqu’un l’a appelée, juste avant qu’elle parle.
    Called { by: Option<String>, at: u64 },
    /// L’utilisateur l’a dit, et Alfred n’est pas sûr de l’avoir bien écrit.
    Said,
}

/// Une voix sans nom.
#[derive(Debug, Clone, PartialEq)]
pub struct Unknown {
    /// Son numéro, tel que l’écran le montre (à partir de 1).
    pub number: i64,
    pub at: Moment,
    pub guess: Option<Guess>,
    /// Les noms à rapprocher de ce que dira l’utilisateur.
    pub known: Vec<String>,
}

/// Un nom dit, rapproché des noms connus.
#[derive(Debug, Clone, PartialEq)]
pub enum Match {
    /// C’est lui, écrit comme on le connaît.
    Known(String),
    /// À une lettre près : à montrer avant de l’appliquer.
    Near(String),
    New,
}

/// Ressemblance au-delà de laquelle une voix est reconnue.
pub const VOICE_MATCH: f32 = 0.6;
/// Ressemblance qui suffit à rattacher un passage à une voix déjà entendue.
pub const REJOIN: f32 = 0.30;
/// En dessous de cette ressemblance avec sa voix gardée, ce n’est pas l’utilisateur.
pub const NOT_HIM: f32 = 0.35;

/// Minuscules, sans accents ni ponctuation, mots séparés d’une espace.
fn folded(text: &str) -> String {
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

/// La voix de ce nom est-elle celle de l’utilisateur ? `user` : son nom complet dans le système, dans n’importe quel
/// ordre (« MARTIN Camille » sur un poste d’entreprise). Son prénom seul suffit.
pub fn is_user(name: &str, user: &str) -> bool {
    let (name, user) = (folded(name), folded(user));
    let known: Vec<&str> = user.split_whitespace().collect();
    name == "moi" || name == "vous" || (!name.trim().is_empty() && name.split_whitespace().all(|word| known.contains(&word)))
}

/// Le nom de l’utilisateur dans le système : la voix gardée sous ce nom est la sienne. Lu une fois : un annuaire
/// d’entreprise peut être lent.
pub fn user_name() -> String {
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

/// Un mot écrit comme un nom : une majuscule, puis des lettres (« Jean-Luc », « O’Neill »).
pub fn is_name_word(word: &str) -> bool {
    let mut letters = word.chars();
    letters.next().is_some_and(char::is_uppercase) && word.chars().count() > 1 && letters.all(|c| c.is_alphabetic() || matches!(c, '-' | '’' | '\''))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Proposed,
    Accepted,
    Done,
    Failed,
    Dismissed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    /// Ce qu’Alfred ferait.
    pub text: String,
    pub detail: String,
    /// Un ou deux mots, pour la phrase de la barre.
    pub tag: String,
    /// Instant du passage d’où cela vient, en millisecondes.
    pub at: Option<i64>,
    pub sure: bool,
    /// Envoie, réserve, achète, publie ou supprime.
    pub outward: bool,
    pub state: Step,
}

impl Proposal {
    /// Cochée au départ.
    pub fn checked(&self) -> bool {
        self.sure && !self.outward
    }
}

/// Ce que la carte « suite » de la pastille montre : la liste à cocher, et le compte rendu.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub meeting: String,
    pub title: String,
    pub created_at: Option<i64>,
    pub duration_ms: i64,
    /// Les personnes nommées, sans l’utilisateur ni Alfred.
    pub people: Vec<String>,
    pub summary: String,
    pub decisions: Vec<String>,
    pub actions: Vec<Task>,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Task {
    pub owner: String,
    pub task: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub id: String,
    pub text: String,
    pub detail: String,
    pub time: Option<String>,
    pub lines: Vec<Said>,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Said {
    pub by: String,
    pub text: String,
}

/// Ce que la pastille a à dire à la fin.
#[derive(Debug, Clone, PartialEq)]
pub struct Ready {
    pub proposals: usize,
    pub failed: bool,
}

/// Le compte rendu, joint à la demande d’un mail.
pub fn report_context(view: &View) -> Value {
    let mut text = view.summary.clone();
    for decision in &view.decisions {
        text.push_str(&format!("\n- Décidé : {decision}"));
    }
    for action in &view.actions {
        text.push_str(&format!("\n- À faire ({}) : {}", action.owner, action.task));
    }
    json!({ "title": "Compte rendu d’une réunion", "text": text })
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut na, mut nb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

pub fn clock(ms: i64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

pub use crate::voice::api::{audio::to_i16, mic_help};

/// L’écran d’une réunion : ce que la pastille en montre à mesure qu’elle avance.
pub trait MeetingScreen: Send + Sync {
    /// La réunion a changé, ou vient de se montrer : ses questions sur les voix se revoient.
    fn meeting_changed(&self, state: &AppState, meeting: &str);
    /// Propose de garder la voix qui vient d’être nommée.
    fn offer_voice(&self, state: &Arc<AppState>, meeting: &str, name: &str);
    /// Une réunion effacée ne reste pas à l’écran.
    fn forget_meeting(&self, state: &AppState, meeting: &str);
    /// L’enregistrement est fini : dit ce qui est gardé, avant toute analyse.
    fn recording_kept(&self, state: &AppState, meeting: &str);
    /// La suite de la réunion est préparée : un choix à faire, une panne, ou rien.
    fn follow_up_ready(&self, state: &Arc<AppState>, meeting: &str, proposals: usize, failed: bool);
    /// Au lancement : la suite encore à choisir revient, sans s’ouvrir.
    fn restore_follow_up(&self, state: &AppState, meeting: &str);
    /// Une phrase sur cette réunion ; un clic l’ouvre.
    fn meeting_says(&self, state: &AppState, meeting: &str, phrase: &str);
    /// Plus rien à choisir pour cette réunion.
    fn withdraw_follow_up(&self, state: &AppState, meeting: &str);
}
