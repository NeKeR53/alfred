//! Ni Mac ni Windows : ces commandes n’y existent pas.

use std::path::{Path, PathBuf};

use crate::desk::{App, Battery, Event, Fault, Machine, Playback, Sound};

pub(crate) struct Native;

fn no<T>() -> Result<T, Fault> {
    Err(Fault::Unsupported)
}

impl Machine for Native {
    fn sound(&self) -> Result<Sound, Fault> {
        no()
    }
    fn set_level(&self, _: u8) -> Result<(), Fault> {
        no()
    }
    fn set_muted(&self, _: bool) -> Result<(), Fault> {
        no()
    }
    fn playback(&self, _: Playback) -> Result<(), Fault> {
        no()
    }
    fn apps(&self) -> Result<Vec<App>, Fault> {
        no()
    }
    fn open(&self, _: &App) -> Result<(), Fault> {
        no()
    }
    fn lock(&self) -> Result<(), Fault> {
        no()
    }
    fn brightness(&self) -> Result<u8, Fault> {
        no()
    }
    fn set_brightness(&self, _: u8) -> Result<(), Fault> {
        no()
    }
    fn may_capture(&self) -> Result<(), Fault> {
        no()
    }
    fn capture_folder(&self) -> Result<PathBuf, Fault> {
        no()
    }
    fn capture(&self, _: &Path) -> Result<(), Fault> {
        no()
    }
    fn battery(&self) -> Result<Option<Battery>, Fault> {
        no()
    }
    fn next_event(&self) -> Result<Option<Event>, Fault> {
        no()
    }
    fn chime(&self) {}
}
