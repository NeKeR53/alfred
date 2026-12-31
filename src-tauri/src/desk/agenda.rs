//! Le prochain rendez-vous du calendrier du système, en lecture seule.

use chrono::{DateTime, Local, TimeZone};

use super::{clock, Done};
use super::machine::Machine;
use crate::kernel::error::AppResult;
use crate::kernel::i18n::tr;

pub(super) fn next(machine: &dyn Machine, now: DateTime<Local>) -> AppResult<Done> {
    let Some(event) = machine.next_event()? else { return Ok(Done::answered(tr("Aucun rendez-vous dans les deux semaines."))) };
    let at = Local.timestamp_millis_opt(event.at).earliest().unwrap_or(now);
    let hour = clock::hour_of(at);
    let when = if at.date_naive() == now.date_naive() { hour } else { format!("{}, {hour}", clock::day_of(at)) };
    // Le titre, l’heure et le lieu : rien à traduire.
    let mut said = format!("{}, {when}", event.title);
    if let Some(place) = event.location.filter(|place| !place.trim().is_empty()) {
        said = format!("{said}, {place}");
    }
    Ok(Done::answered(said))
}
