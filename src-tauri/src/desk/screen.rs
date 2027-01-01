//! L’écran : verrouillage, luminosité, capture.

use super::adapters::files;
use super::sound::STEP;
use super::{Desk, Done};
use super::machine::Machine;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::i18n::tr;

pub(super) fn lock(machine: &dyn Machine) -> AppResult<Done> {
    machine.lock()?;
    Ok(Done::shown(tr("Écran verrouillé")))
}

pub(super) fn step(machine: &dyn Machine, up: bool) -> AppResult<Done> {
    let before = machine.brightness()?;
    change(machine, before, if up { before.saturating_add(STEP).min(100) } else { before.saturating_sub(STEP) })
}

pub(super) fn set(machine: &dyn Machine, level: u8) -> AppResult<Done> {
    let before = machine.brightness()?;
    change(machine, before, level.min(100))
}

fn change(machine: &dyn Machine, before: u8, level: u8) -> AppResult<Done> {
    machine.set_brightness(level)?;
    Ok(Done::shown(tr(&crate::kernel::i18n::fr(format!("Luminosité à {level} %")))).undone_by(Desk::Brightness(before)))
}

/// La capture va où le système range les siennes ; son chemin est rendu.
pub(super) fn capture(machine: &dyn Machine) -> AppResult<Done> {
    machine.may_capture()?;
    let folder = machine.capture_folder()?;
    let now = chrono::Local::now();
    let (day, hour) = (now.format("%Y-%m-%d").to_string(), now.format("%H.%M.%S").to_string());
    let name = tr(&crate::kernel::i18n::fr(format!("Capture d’écran {day} à {hour}")));
    let mut path = folder.join(format!("{name}.png"));
    // Deux captures dans la même seconde.
    let mut rank = 2;
    while files::taken(&path) {
        path = folder.join(format!("{name} ({rank}).png"));
        rank += 1;
    }
    machine.capture(&path)?;
    if !files::written(&path) {
        return Err(AppError::new("La capture d’écran n’a pas été écrite."));
    }
    let path = path.display().to_string();
    Ok(Done::shown(tr(&crate::kernel::i18n::fr(format!("Capture rangée : {path}")))))
}
