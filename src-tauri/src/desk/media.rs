//! La musique, dans l’application qui joue, quelle qu’elle soit.

use super::{Desk, Done};
use super::machine::{Machine, Playback};
use crate::kernel::error::AppResult;
use crate::kernel::i18n::tr;

pub(super) fn press(machine: &dyn Machine, key: Playback) -> AppResult<Done> {
    machine.playback(key)?;
    Ok(match key {
        Playback::Pause => Done::shown(tr("Musique en pause")).undone_by(Desk::Resume),
        Playback::Play => Done::shown(tr("La musique reprend")).undone_by(Desk::Pause),
        Playback::Next => Done::shown(tr("Morceau suivant")).undone_by(Desk::Previous),
        Playback::Previous => Done::shown(tr("Morceau précédent")).undone_by(Desk::Next),
    })
}
