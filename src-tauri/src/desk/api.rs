//! Commandes de l’ordinateur sans agent : son, minuteurs, applications.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn desk::api::…>()` (`docs/domaines.md`).
#![allow(dead_code)]

pub mod slots;

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Les gestes sur l’ordinateur.
pub trait Computer: Send + Sync {
    /// Fait `order`. Un geste lent finit en arrière-plan et se montre seul.
    fn make<'a>(&'a self, state: &'a Arc<AppState>, order: Desk) -> BoxFuture<'a, AppResult<Done>>;
}

/// Ce qui attend son heure : minuteurs, rappels, fin d’un silence.
pub trait Timers: Send + Sync {
    /// Le prochain moment où il y a quelque chose à faire.
    fn next_due(&self, state: &AppState) -> Option<i64>;
    /// Fait ce dont l’heure est venue, à `now`.
    fn due(&self, state: &Arc<AppState>, now: i64);
}

/// « Silence pendant une heure ».
pub trait Silence: Send + Sync {
    fn silenced(&self) -> bool;
    /// Au démarrage : un silence demandé avant l’arrêt tient toujours.
    fn restore(&self, state: &AppState);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Timer,
    Reminder,
}

impl Kind {
    pub(crate) fn action(self) -> &'static str {
        match self {
            Kind::Timer => "timer",
            Kind::Reminder => "reminder",
        }
    }
}

/// Un ordre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desk {
    VolumeUp,
    VolumeDown,
    Volume(u8),
    Mute,
    Unmute,
    /// Un minuteur, ou un rappel, et ce qu’il rappelle (« ça » : le contenu ou la phrase de l’appelant).
    Alarm { kind: Kind, when: slots::When, subject: Option<String> },
    Alarms,
    /// Un identifiant, un bout du sujet, « tout », ou rien : le seul qui attend.
    Cancel(Option<String>),
    Pause,
    Resume,
    Next,
    Previous,
    Open(String),
    Lock,
    BrightnessUp,
    BrightnessDown,
    Brightness(u8),
    Capture,
    Time,
    Date,
    Battery,
    NextEvent,
    /// Alfred se tait pendant ce temps.
    Silence(u64),
    SilenceEnd,
}

/// Le nom de chaque ordre : l’outil `desk` des agents et `phrases.json` disent les mêmes.
pub const ACTIONS: [&str; 25] = [
    "volume_up", "volume_down", "volume_set", "mute", "unmute", "timer", "reminder", "alarms", "cancel", "pause", "resume", "next", "previous",
    "open", "lock", "brightness_up", "brightness_down", "brightness_set", "capture", "time", "date", "battery", "next_event", "silence", "silence_end",
];

/// Ce qu’un ordre a fait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// La phrase courte à montrer dans la barre.
    pub said: String,
    /// L’ordre était une question : la phrase se dit aussi.
    pub aloud: bool,
    /// L’ordre qui le défait, s’il se défait.
    pub undo: Option<Desk>,
}

impl Done {
    pub(crate) fn shown(said: String) -> Self {
        Self { said, aloud: false, undo: None }
    }

    pub(crate) fn answered(said: String) -> Self {
        Self { said, aloud: true, undo: None }
    }

    pub(crate) fn undone_by(mut self, undo: Desk) -> Self {
        self.undo = Some(undo);
        self
    }
}

/// Un ordre écrit par ses trois mots : l’outil des agents, et toute phrase reconnue.
impl Desk {
    /// `action` : l’un de [`ACTIONS`]. `value` : niveau, durée ou heure. `target` : application, sujet, minuteur.
    pub fn from_action(action: &str, value: Option<&str>, target: Option<&str>) -> AppResult<Desk> {
        let value = value.map(str::trim).filter(|value| !value.is_empty());
        let target = target.map(str::trim).filter(|target| !target.is_empty()).map(str::to_string);
        let level = || value.and_then(slots::level).ok_or_else(|| AppError::new("Donnez un niveau, de 0 à 100."));
        let subject = target.clone();
        Ok(match action {
            "volume_up" => value.and_then(slots::level).map_or(Desk::VolumeUp, Desk::Volume),
            "volume_down" => value.and_then(slots::level).map_or(Desk::VolumeDown, Desk::Volume),
            "volume_set" => Desk::Volume(level()?),
            "mute" => Desk::Mute,
            "unmute" => Desk::Unmute,
            "timer" => Desk::Alarm { kind: Kind::Timer, when: value.and_then(slots::delay).ok_or_else(|| AppError::new("Donnez une durée, par exemple « 10 minutes »."))?, subject },
            "reminder" => Desk::Alarm { kind: Kind::Reminder, when: value.and_then(slots::when).ok_or_else(|| AppError::new("Donnez une heure ou une durée, par exemple « 14 h » ou « dans 10 minutes »."))?, subject },
            "alarms" => Desk::Alarms,
            "cancel" => Desk::Cancel(target.or_else(|| value.map(str::to_string))),
            "pause" => Desk::Pause,
            "resume" => Desk::Resume,
            "next" => Desk::Next,
            "previous" => Desk::Previous,
            "open" => Desk::Open(target.or_else(|| value.map(str::to_string)).ok_or_else(|| AppError::new("Donnez le nom de l’application."))?),
            "lock" => Desk::Lock,
            "brightness_up" => value.and_then(slots::level).map_or(Desk::BrightnessUp, Desk::Brightness),
            "brightness_down" => value.and_then(slots::level).map_or(Desk::BrightnessDown, Desk::Brightness),
            "brightness_set" => Desk::Brightness(level()?),
            "capture" => Desk::Capture,
            "time" => Desk::Time,
            "date" => Desk::Date,
            "battery" => Desk::Battery,
            "next_event" => Desk::NextEvent,
            // « Silence » sans durée : une heure.
            "silence" => Desk::Silence(match value {
                Some(value) => slots::duration(value).ok_or_else(|| AppError::new("Donnez une durée, par exemple « 1 heure »."))?,
                None => 3600,
            }),
            "silence_end" => Desk::SilenceEnd,
            other => return Err(AppError::new(format!("Commande inconnue : « {other} »."))),
        })
    }

    /// L’ordre de la phrase `words`, dont `action` est déjà reconnue : sa durée, son heure, son niveau ou son application
    /// sont lus dans les mots. `subject` : ce que « ça » désigne, pour un minuteur ou un rappel.
    pub fn from_words(action: &str, words: &str, subject: Option<&str>) -> AppResult<Desk> {
        let app = (action == "open").then(|| slots::app_name(words)).flatten();
        match action {
            "open" => Desk::from_action(action, None, app.as_deref()),
            "timer" | "reminder" => Desk::from_action(action, Some(words), subject),
            "cancel" => Desk::from_action(action, None, subject),
            "silence" => Ok(Desk::Silence(slots::duration(words).unwrap_or(3600))),
            _ => Desk::from_action(action, Some(words), None),
        }
    }

    /// Les trois mots qui redonnent l’ordre : ce qu’un agent repasse à `desk` pour défaire.
    pub(crate) fn spelled(&self) -> Value {
        let (action, value, target) = match self {
            Desk::VolumeUp => ("volume_up", None, None),
            Desk::VolumeDown => ("volume_down", None, None),
            Desk::Volume(level) => ("volume_set", Some(level.to_string()), None),
            Desk::Mute => ("mute", None, None),
            Desk::Unmute => ("unmute", None, None),
            Desk::Alarm { kind, when, subject } => (kind.action(), Some(when.spelled()), subject.clone()),
            Desk::Alarms => ("alarms", None, None),
            Desk::Cancel(which) => ("cancel", None, which.clone()),
            Desk::Pause => ("pause", None, None),
            Desk::Resume => ("resume", None, None),
            Desk::Next => ("next", None, None),
            Desk::Previous => ("previous", None, None),
            Desk::Open(name) => ("open", None, Some(name.clone())),
            Desk::Lock => ("lock", None, None),
            Desk::BrightnessUp => ("brightness_up", None, None),
            Desk::BrightnessDown => ("brightness_down", None, None),
            Desk::Brightness(level) => ("brightness_set", Some(level.to_string()), None),
            Desk::Capture => ("capture", None, None),
            Desk::Time => ("time", None, None),
            Desk::Date => ("date", None, None),
            Desk::Battery => ("battery", None, None),
            Desk::NextEvent => ("next_event", None, None),
            Desk::Silence(seconds) => ("silence", Some(format!("{seconds} s")), None),
            Desk::SilenceEnd => ("silence_end", None, None),
        };
        let mut spelled = json!({ "action": action });
        if let Some(value) = value {
            spelled["value"] = json!(value);
        }
        if let Some(target) = target {
            spelled["target"] = json!(target);
        }
        spelled
    }
}
