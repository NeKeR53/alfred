//! Un faux ordinateur, pour les essais : il note ce qu’on lui demande et ne touche à rien.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::desk::{App, Battery, Event, Machine, Playback, Sound};
use crate::kernel::error::{AppError, AppResult};

pub(crate) struct Fake {
    pub asked: Mutex<Vec<String>>,
    pub sound: Mutex<Sound>,
    pub brightness: Mutex<u8>,
    pub apps: Vec<App>,
    pub battery: Option<Battery>,
    pub event: Option<Event>,
    /// Le dossier des captures ; sans lui, la capture échoue.
    pub captures: Option<PathBuf>,
    /// Une autorisation refusée.
    pub refused: bool,
    /// Un système lent.
    pub slow: std::time::Duration,
}

impl Default for Fake {
    fn default() -> Self {
        let app = |name: &str, names: &[&str]| App { id: format!("/Faux/{name}.app"), name: name.into(), names: names.iter().map(|name| (*name).to_string()).collect() };
        Self {
            asked: Mutex::default(),
            sound: Mutex::new(Sound { level: 50, muted: false }),
            brightness: Mutex::new(60),
            apps: vec![app("Safari", &[]), app("Google Chrome", &[]), app("Calculette", &["Calculator"]), app("Microsoft Word", &[]), app("Microsoft Excel", &[])],
            battery: Some(Battery { level: 66, plugged: false, charging: false, minutes: Some(114) }),
            event: None,
            captures: None,
            refused: false,
            slow: std::time::Duration::ZERO,
        }
    }
}

impl Fake {
    fn note(&self, what: String) -> AppResult<()> {
        std::thread::sleep(self.slow);
        self.asked.lock().unwrap().push(what);
        if self.refused {
            return Err(AppError::new("Autorisez le calendrier pour Alfred dans Réglages Système, puis redites-le."));
        }
        Ok(())
    }

    pub(crate) fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Machine for Fake {
    fn sound(&self) -> AppResult<Sound> {
        Ok(*self.sound.lock().unwrap())
    }
    fn set_level(&self, level: u8) -> AppResult<()> {
        self.note(format!("level {level}"))?;
        self.sound.lock().unwrap().level = level;
        Ok(())
    }
    fn set_muted(&self, muted: bool) -> AppResult<()> {
        self.note(format!("muted {muted}"))?;
        self.sound.lock().unwrap().muted = muted;
        Ok(())
    }
    fn playback(&self, key: Playback) -> AppResult<()> {
        self.note(format!("{key:?}"))
    }
    fn apps(&self) -> AppResult<Vec<App>> {
        Ok(self.apps.clone())
    }
    fn open(&self, app: &App) -> AppResult<()> {
        self.note(format!("open {}", app.name))
    }
    fn lock(&self) -> AppResult<()> {
        self.note("lock".into())
    }
    fn brightness(&self) -> AppResult<u8> {
        Ok(*self.brightness.lock().unwrap())
    }
    fn set_brightness(&self, level: u8) -> AppResult<()> {
        self.note(format!("brightness {level}"))?;
        *self.brightness.lock().unwrap() = level;
        Ok(())
    }
    fn may_capture(&self) -> AppResult<()> {
        self.note("may_capture".into())
    }
    fn capture_folder(&self) -> AppResult<PathBuf> {
        self.captures.clone().ok_or_else(|| AppError::new("La capture d’écran n’a pas été écrite."))
    }
    fn capture(&self, to: &Path) -> AppResult<()> {
        self.note("capture".into())?;
        std::fs::write(to, b"faux").map_err(|error| AppError::new(format!("La capture d’écran a échoué : {error}")))
    }
    fn battery(&self) -> AppResult<Option<Battery>> {
        Ok(self.battery)
    }
    fn next_event(&self) -> AppResult<Option<Event>> {
        self.note("next_event".into())?;
        Ok(self.event.clone())
    }
    fn chime(&self) {
        self.asked.lock().unwrap().push("chime".into());
    }
}
