//! Les commandes de l’ordinateur, sans agent (AP-175, `docs/agents-et-pastille.md`) : son, minuteurs et rappels, musique,
//! applications, écran, heure, batterie, agenda, silence.
//!
//! Une seule entrée : [`make`]. Elle ne retient jamais l’appelant plus de [`BUDGET`] : au-delà, le geste finit en
//! arrière-plan et son résultat, ou sa panne, se montre près de l’heure. Rien ne tourne quand rien n’attend.
//!
//! Les appels au système passent par le trait [`Machine`] (`native/`) : les essais en prennent un faux.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::i18n::tr;
use crate::state::AppState;

pub mod alarms;
mod agenda;
mod apps;
mod clock;
mod media;
mod native;
mod screen;
pub mod silence;
mod sound;
pub mod slots;
mod tool;

pub use tool::{agent_tool, definition};

/// Ce qu’un geste peut retenir son appelant.
const BUDGET: Duration = Duration::from_millis(250);

/// Un ordre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desk {
    VolumeUp,
    VolumeDown,
    Volume(u8),
    Mute,
    Unmute,
    /// Un minuteur, ou un rappel, et ce qu’il rappelle (« ça » : le contenu ou la phrase de l’appelant).
    Alarm { kind: alarms::Kind, when: slots::When, subject: Option<String> },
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

/// La sortie son du système.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound {
    pub level: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Ce que le système lance : un chemin `.app`, ou un identifiant du menu Démarrer.
    pub id: String,
    pub name: String,
    /// Ses autres noms : celui du fichier et ses traductions.
    pub names: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub level: u8,
    pub plugged: bool,
    pub charging: bool,
    /// Temps restant sur batterie, quand le système le sait.
    pub minutes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub title: String,
    pub at: i64,
    pub location: Option<String>,
}

/// Les appels au système. Chacun est bloquant : [`make`] les sort du fil appelant.
pub trait Machine: Send + Sync + 'static {
    fn sound(&self) -> AppResult<Sound>;
    fn set_level(&self, level: u8) -> AppResult<()>;
    fn set_muted(&self, muted: bool) -> AppResult<()>;
    fn playback(&self, key: Playback) -> AppResult<()>;
    fn apps(&self) -> AppResult<Vec<App>>;
    fn open(&self, app: &App) -> AppResult<()>;
    fn lock(&self) -> AppResult<()>;
    fn brightness(&self) -> AppResult<u8>;
    fn set_brightness(&self, level: u8) -> AppResult<()>;
    /// L’autorisation de capturer, demandée au système si elle manque.
    fn may_capture(&self) -> AppResult<()>;
    /// Le dossier où le système range ses captures.
    fn capture_folder(&self) -> AppResult<PathBuf>;
    fn capture(&self, to: &std::path::Path) -> AppResult<()>;
    /// `None` : pas de batterie.
    fn battery(&self) -> AppResult<Option<Battery>>;
    /// Le prochain rendez-vous à venir. `None` : aucun dans les deux semaines.
    fn next_event(&self) -> AppResult<Option<Event>>;
    /// Le son d’un minuteur qui sonne.
    fn chime(&self);
}

#[cfg(not(test))]
fn machine() -> Arc<dyn Machine> {
    Arc::new(native::Native)
}

/// Les essais ne touchent jamais l’ordinateur.
#[cfg(test)]
fn machine() -> Arc<dyn Machine> {
    Arc::new(fake::Fake::default())
}

/// Branché par la couche de décision (AP-174).
#[allow(dead_code)]
/// Fait `order`. Au-delà de [`BUDGET`], rend la main : la suite se montre près de l’heure.
pub async fn make(state: &Arc<AppState>, order: Desk) -> AppResult<Done> {
    make_within(state, machine(), order, BUDGET).await
}

async fn make_within(state: &Arc<AppState>, machine: Arc<dyn Machine>, order: Desk, budget: Duration) -> AppResult<Done> {
    let held = state.clone();
    let mut work = tokio::task::spawn_blocking(move || run(&held, machine.as_ref(), order));
    match tokio::time::timeout(budget, &mut work).await {
        Ok(done) => done.map_err(|error| AppError::new(format!("La commande s’est arrêtée : {error}")))?,
        Err(_) => {
            let state = state.clone();
            crate::blocking::spawn(async move {
                match work.await {
                    Ok(Ok(done)) => crate::pill::tell::card(&state, &done.said, false),
                    Ok(Err(error)) => crate::pill::tell::card(&state, &crate::i18n::translate(&error.message), true),
                    Err(error) => log::warn!("Commande de l’ordinateur arrêtée : {error}"),
                }
            });
            Ok(Done::shown(tr("C’est en cours.")))
        }
    }
}

fn run(state: &Arc<AppState>, machine: &dyn Machine, order: Desk) -> AppResult<Done> {
    match order {
        Desk::VolumeUp => sound::step(machine, true),
        Desk::VolumeDown => sound::step(machine, false),
        Desk::Volume(level) => sound::set(machine, level),
        Desk::Mute => sound::mute(machine, true),
        Desk::Unmute => sound::mute(machine, false),
        Desk::Alarm { kind, when, subject } => alarms::set(state, kind, when, subject),
        Desk::Alarms => alarms::told(state),
        Desk::Cancel(which) => alarms::cancel(state, which.as_deref()),
        Desk::Pause => media::press(machine, Playback::Pause),
        Desk::Resume => media::press(machine, Playback::Play),
        Desk::Next => media::press(machine, Playback::Next),
        Desk::Previous => media::press(machine, Playback::Previous),
        Desk::Open(name) => apps::open(machine, &name),
        Desk::Lock => screen::lock(machine),
        Desk::BrightnessUp => screen::step(machine, true),
        Desk::BrightnessDown => screen::step(machine, false),
        Desk::Brightness(level) => screen::set(machine, level),
        Desk::Capture => screen::capture(machine),
        Desk::Time => Ok(clock::time(chrono::Local::now())),
        Desk::Date => Ok(clock::date(chrono::Local::now())),
        Desk::Battery => clock::battery(machine),
        Desk::NextEvent => agenda::next(machine, chrono::Local::now()),
        Desk::Silence(seconds) => silence::start(state, seconds),
        Desk::SilenceEnd => silence::end(state),
    }
}

/// Le prochain moment où il y a quelque chose à faire (un minuteur, la fin d’un silence), s’il y en a un. La veille des
/// présentations (`pill/launch.rs`) sert aussi à eux : il n’y en a qu’une.
pub(crate) fn next_due(state: &AppState) -> Option<i64> {
    [alarms::next_due(state), silence::until()].into_iter().flatten().min()
}

/// Ce dont l’heure est venue, à `now`.
pub(crate) fn due(state: &Arc<AppState>, now: i64) {
    alarms::ring_due(state, machine().as_ref(), now);
    silence::end_due(state, now);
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
            "timer" => Desk::Alarm { kind: alarms::Kind::Timer, when: value.and_then(slots::delay).ok_or_else(|| AppError::new("Donnez une durée, par exemple « 10 minutes »."))?, subject },
            "reminder" => Desk::Alarm { kind: alarms::Kind::Reminder, when: value.and_then(slots::when).ok_or_else(|| AppError::new("Donnez une heure ou une durée, par exemple « 14 h » ou « dans 10 minutes »."))?, subject },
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

    #[allow(dead_code)]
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

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
