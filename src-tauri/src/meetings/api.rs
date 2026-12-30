//! Enregistrer, transcrire et résumer une réunion.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn meetings::api::…>()` (`docs/domaines.md`).

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::error::AppResult;
use crate::state::AppState;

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
}

/// Alfred dans l’écoute en cours : ce qu’il vient d’entendre, et le silence écrit pendant qu’il parle.
pub trait AlfredInMeeting: Send + Sync {
    /// Les `window` dernières secondes, après avoir attendu leur transcription `wait` au plus.
    fn recent<'a>(&'a self, state: &'a Arc<AppState>, window: Duration, wait: Duration) -> BoxFuture<'a, AppResult<Recent>>;
    /// Il va dire `text` : ni le micro ni le son du système ne l’écrivent, le texte est écrit à son nom.
    fn speech_begins(&self, text: &str) -> AppResult<()>;
    /// Au casque : le micro reste entendu. Rend de quoi apprendre que l’utilisateur parle par-dessus.
    fn speech_begins_on_headset(&self, text: &str) -> AppResult<oneshot::Receiver<()>>;
    fn speech_heard(&self);
    fn speech_ends(&self);
}

/// Les voix : celles qui sont gardées, et le nom à donner à celles d’une réunion.
pub trait Voices: Send + Sync {
    fn names(&self, state: &AppState) -> AppResult<Vec<String>>;
    fn kept(&self, state: &AppState) -> AppResult<Vec<KeptVoice>>;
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
    /// Coupe l’extrait en cours ; `false` : il n’y en avait pas.
    fn stop_playing(&self) -> bool;
}

/// La suite d’une réunion finie : la liste à cocher et le sort de chaque action.
pub trait Followups: Send + Sync {
    /// `None` : plus rien à choisir.
    fn card(&self, state: &AppState, meeting: &str) -> Option<View>;
    /// Accepte les propositions cochées, écarte les autres ; rend ce qui part.
    fn take(&self, state: &AppState, meeting: &str, checked: &[String]) -> AppResult<Vec<Proposal>>;
    fn finished(&self, state: &AppState, meeting: &str, proposal: &str, done: bool);
    /// Le contexte joint à la demande : le passage d’où vient chaque proposition.
    fn context(&self, state: &AppState, meeting: &str, proposals: &[Proposal]) -> AppResult<Value>;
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

/// Ce que l’utilisateur peut faire quand le micro ne s’ouvre pas.
pub fn mic_help() -> &'static str {
    if cfg!(windows) {
        crate::i18n::fr("Vérifiez qu’un micro est branché et choisi par défaut (Paramètres Windows → Système → Son), et que les applications de bureau y ont accès (Paramètres Windows → Confidentialité et sécurité → Microphone).")
    } else {
        crate::i18n::fr("Vérifiez qu’un micro est branché et choisi comme entrée (Réglages du système → Son), et qu’Alfred y a accès (Réglages du système → Confidentialité et sécurité → Micro).")
    }
}

pub fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32_767.0) as i16
}
