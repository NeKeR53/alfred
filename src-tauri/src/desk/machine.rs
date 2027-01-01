//! Ce que les commandes demandent à l’ordinateur, et ce qu’il répond.

use std::path::PathBuf;

use super::fault::Fault;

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

/// Les appels au système. Chacun est bloquant : [`super::make`] les sort du fil appelant.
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
