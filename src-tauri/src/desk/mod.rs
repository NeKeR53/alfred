//! Les commandes de l’ordinateur, sans agent (AP-175, `docs/agents-et-pastille.md`) : son, minuteurs et rappels, musique,
//! applications, écran, heure, batterie, agenda, silence.
//!
//! Une seule entrée : [`make`]. Elle ne retient jamais l’appelant plus de [`BUDGET`] : au-delà, le geste finit en
//! arrière-plan et son résultat, ou sa panne, se montre près de l’heure. Rien ne tourne quand rien n’attend.
//!
//! Les appels au système passent par le trait [`Machine`] (`adapters/native/`) : les essais en prennent un faux.

mod adapters;
pub mod api;
pub mod provide;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;


use crate::kernel::contracts::user::Attention;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::i18n::tr;
use crate::kernel::state::AppState;

pub mod alarms;
mod agenda;
mod apps;
mod clock;
mod fault;
mod media;
mod screen;
pub mod silence;
mod sound;
mod tool;

pub(crate) use api::slots;
pub use api::{Desk, Done, ACTIONS};
pub use fault::Fault;
pub use tool::{agent_tool, definition};

/// Ce qu’un geste peut retenir son appelant.
const BUDGET: Duration = Duration::from_millis(250);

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
    fn sound(&self) -> Result<Sound, Fault>;
    fn set_level(&self, level: u8) -> Result<(), Fault>;
    fn set_muted(&self, muted: bool) -> Result<(), Fault>;
    fn playback(&self, key: Playback) -> Result<(), Fault>;
    fn apps(&self) -> Result<Vec<App>, Fault>;
    fn open(&self, app: &App) -> Result<(), Fault>;
    fn lock(&self) -> Result<(), Fault>;
    fn brightness(&self) -> Result<u8, Fault>;
    fn set_brightness(&self, level: u8) -> Result<(), Fault>;
    /// L’autorisation de capturer, demandée au système si elle manque.
    fn may_capture(&self) -> Result<(), Fault>;
    /// Le dossier où le système range ses captures.
    fn capture_folder(&self) -> Result<PathBuf, Fault>;
    fn capture(&self, to: &std::path::Path) -> Result<(), Fault>;
    /// `None` : pas de batterie.
    fn battery(&self) -> Result<Option<Battery>, Fault>;
    /// Le prochain rendez-vous à venir. `None` : aucun dans les deux semaines.
    fn next_event(&self) -> Result<Option<Event>, Fault>;
    /// Le son d’un minuteur qui sonne.
    fn chime(&self);
}

#[cfg(not(test))]
fn machine() -> Arc<dyn Machine> {
    Arc::new(adapters::native::Native)
}

/// Les essais ne touchent jamais l’ordinateur.
#[cfg(test)]
fn machine() -> Arc<dyn Machine> {
    Arc::new(adapters::fake::Fake::default())
}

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
            crate::kernel::blocking::spawn(async move {
                match work.await {
                    Ok(Ok(done)) => state.port::<dyn Attention>().reply(&state, &done.said, done.aloud),
                    Ok(Err(error)) => state.port::<dyn Attention>().alert(&state, &crate::kernel::i18n::translate(&error.message), true),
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

#[cfg(test)]
mod tests;
