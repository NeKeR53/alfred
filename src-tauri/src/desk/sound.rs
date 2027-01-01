//! Le son du système.

use super::{Desk, Done};
use super::machine::{Machine, Sound};
use crate::kernel::error::AppResult;
use crate::kernel::i18n::tr;

/// Ce que change « monte » ou « baisse », en points.
pub(super) const STEP: u8 = 10;

fn told(level: u8) -> String {
    tr(&crate::kernel::i18n::fr(format!("Son à {level} %")))
}

pub(super) fn step(machine: &dyn Machine, up: bool) -> AppResult<Done> {
    let before = machine.sound()?;
    let level = if up { before.level.saturating_add(STEP).min(100) } else { before.level.saturating_sub(STEP) };
    change(machine, before, level, up)
}

pub(super) fn set(machine: &dyn Machine, level: u8) -> AppResult<Done> {
    let before = machine.sound()?;
    change(machine, before, level.min(100), level > 0)
}

/// `audible` : un son coupé revient avec le niveau demandé.
fn change(machine: &dyn Machine, before: Sound, level: u8, audible: bool) -> AppResult<Done> {
    machine.set_level(level)?;
    if before.muted && audible {
        machine.set_muted(false)?;
    }
    let undo = if before.muted && audible { Desk::Mute } else { Desk::Volume(before.level) };
    Ok(Done::shown(told(level)).undone_by(undo))
}

pub(super) fn mute(machine: &dyn Machine, muted: bool) -> AppResult<Done> {
    let before = machine.sound()?;
    machine.set_muted(muted)?;
    let said = if muted { tr("Son coupé") } else { tr("Son remis") };
    let done = Done::shown(said);
    Ok(if before.muted == muted { done } else { done.undone_by(if muted { Desk::Unmute } else { Desk::Mute }) })
}
