//! Ni Mac ni Windows : ces commandes n’y existent pas.

use std::path::{Path, PathBuf};

use super::super::{App, Battery, Event, Machine, Playback, Sound};
use crate::kernel::error::{AppError, AppResult};

pub(crate) struct Native;

fn no<T>() -> AppResult<T> {
    Err(AppError::new("Cette commande n’existe que sur Mac et Windows."))
}

impl Machine for Native {
    fn sound(&self) -> AppResult<Sound> {
        no()
    }
    fn set_level(&self, _: u8) -> AppResult<()> {
        no()
    }
    fn set_muted(&self, _: bool) -> AppResult<()> {
        no()
    }
    fn playback(&self, _: Playback) -> AppResult<()> {
        no()
    }
    fn apps(&self) -> AppResult<Vec<App>> {
        no()
    }
    fn open(&self, _: &App) -> AppResult<()> {
        no()
    }
    fn lock(&self) -> AppResult<()> {
        no()
    }
    fn brightness(&self) -> AppResult<u8> {
        no()
    }
    fn set_brightness(&self, _: u8) -> AppResult<()> {
        no()
    }
    fn may_capture(&self) -> AppResult<()> {
        no()
    }
    fn capture_folder(&self) -> AppResult<PathBuf> {
        no()
    }
    fn capture(&self, _: &Path) -> AppResult<()> {
        no()
    }
    fn battery(&self) -> AppResult<Option<Battery>> {
        no()
    }
    fn next_event(&self) -> AppResult<Option<Event>> {
        no()
    }
    fn chime(&self) {}
}
