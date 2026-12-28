//! Minuteurs et rappels : gardés dans la base, ils survivent à un redémarrage, sonnent une fois et laissent une carte
//! qui dit leur sujet. La veille est celle des présentations programmées (`pill/launch.rs`).

use std::sync::Arc;

use chrono::{DateTime, Local, TimeZone};
use rusqlite::params;

use super::{clock, slots, Desk, Done, Machine};
use crate::error::{AppError, AppResult};
use crate::i18n::tr;
use crate::state::AppState;

/// En retard de plus que cela, il dit à quelle heure il devait sonner.
const LATE_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Timer,
    Reminder,
}

impl Kind {
    pub(super) fn action(self) -> &'static str {
        match self {
            Kind::Timer => "timer",
            Kind::Reminder => "reminder",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Alarm {
    pub id: String,
    pub at: i64,
    pub kind: Kind,
    pub subject: Option<String>,
}

pub fn migrate(db: &rusqlite::Connection) -> AppResult<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS desk_alarms (id TEXT PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT);")?;
    Ok(())
}

fn lock(state: &AppState) -> AppResult<crate::held::Guard<'_, rusqlite::Connection>> {
    state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

/// Dans l’ordre où ils sonneront.
pub(crate) fn all(state: &AppState) -> AppResult<Vec<Alarm>> {
    let db = lock(state)?;
    let mut rows = db.prepare("SELECT id, at, kind, subject FROM desk_alarms ORDER BY at, rowid")?;
    let found = rows
        .query_map([], |row| {
            let kind: String = row.get(2)?;
            Ok(Alarm { id: row.get(0)?, at: row.get(1)?, kind: if kind == "timer" { Kind::Timer } else { Kind::Reminder }, subject: row.get(3)? })
        })?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

pub(super) fn next_due(state: &AppState) -> Option<i64> {
    let db = lock(state).ok()?;
    db.query_row("SELECT MIN(at) FROM desk_alarms", [], |row| row.get::<_, Option<i64>>(0)).ok().flatten()
}

fn date_of(at: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(at).earliest().unwrap_or_else(Local::now)
}

/// L’heure, avec le jour si ce n’est pas aujourd’hui.
fn hour_of(at: i64, now: DateTime<Local>) -> String {
    let at = date_of(at);
    let hour = clock::hour_of(at);
    if at.date_naive() == now.date_naive() {
        hour
    } else {
        format!("{}, {hour}", clock::day_of(at))
    }
}

pub(super) fn set(state: &Arc<AppState>, kind: Kind, when: slots::When, subject: Option<String>) -> AppResult<Done> {
    let now = Local::now();
    let at = when.at(now).ok_or_else(|| AppError::new("Cette heure n’existe pas ce jour-là."))?;
    let subject = subject.map(|subject| subject.trim().to_string()).filter(|subject| !subject.is_empty());
    let id = format!("desk:{}", uuid::Uuid::new_v4().simple());
    lock(state)?.execute("INSERT INTO desk_alarms (id, at, kind, subject) VALUES (?1, ?2, ?3, ?4)", params![id, at, kind.action(), subject])?;
    crate::pill::launch::watch(state);
    let said = match (kind, when) {
        (Kind::Timer, slots::When::In(seconds)) => {
            let left = clock::lasting(seconds);
            crate::i18n::fr(format!("Minuteur de {left}"))
        }
        _ => {
            let hour = hour_of(at, now);
            crate::i18n::fr(format!("Rappel à {hour}"))
        }
    };
    Ok(Done::shown(tr(&said)).undone_by(Desk::Cancel(Some(id))))
}

fn label(alarm: &Alarm, now: DateTime<Local>) -> String {
    let when = match alarm.kind {
        Kind::Timer => clock::lasting(((alarm.at - now.timestamp_millis()).max(0) as u64).div_ceil(1000)),
        Kind::Reminder => hour_of(alarm.at, now),
    };
    match &alarm.subject {
        Some(subject) => format!("{when} ({subject})"),
        None => when,
    }
}

pub(super) fn told(state: &AppState) -> AppResult<Done> {
    let alarms = all(state)?;
    if alarms.is_empty() {
        return Ok(Done::answered(tr("Aucun minuteur ni rappel.")));
    }
    let now = Local::now();
    let listed = alarms.iter().map(|alarm| label(alarm, now)).collect::<Vec<_>>().join(", ");
    Ok(Done::answered(tr(&crate::i18n::fr(format!("En attente : {listed}")))))
}

/// Retire ce que désigne `which`. Un seul retiré se remet par `undo`.
pub(super) fn cancel(state: &Arc<AppState>, which: Option<&str>) -> AppResult<Done> {
    let alarms = all(state)?;
    if alarms.is_empty() {
        return Err(AppError::new("Aucun minuteur ni rappel à annuler."));
    }
    let now = Local::now();
    let listed = || alarms.iter().map(|alarm| label(alarm, now)).collect::<Vec<_>>().join(", ");
    let wanted: Vec<&Alarm> = match which.map(slots::plain).as_deref() {
        None | Some("") => alarms.iter().collect(),
        Some("tout" | "tous" | "all" | "alle" | "todo" | "todos" | "tutto" | "tutti") => {
            remove(state, &alarms.iter().collect::<Vec<_>>())?;
            return Ok(Done::shown(tr("Minuteurs et rappels annulés")));
        }
        Some(said) => alarms.iter().filter(|alarm| Some(alarm.id.as_str()) == which || alarm.subject.as_deref().is_some_and(|subject| slots::plain(subject).contains(said))).collect(),
    };
    let [alarm] = wanted[..] else {
        let listed = listed();
        return Err(AppError::new(if wanted.is_empty() {
            format!("Aucun minuteur ni rappel ne correspond. En attente : {listed}")
        } else {
            format!("Plusieurs attendent : {listed}. Dites lequel, ou « annule tout ».")
        }));
    };
    remove(state, &[alarm])?;
    let left = ((alarm.at - now.timestamp_millis()).max(0) as u64).div_ceil(1000);
    let when = match alarm.kind {
        Kind::Timer => slots::When::In(left),
        Kind::Reminder => slots::When::Stamp(alarm.at),
    };
    let undo = Desk::Alarm { kind: alarm.kind, when, subject: alarm.subject.clone() };
    let said = match alarm.kind {
        Kind::Timer => tr("Minuteur annulé"),
        Kind::Reminder => tr("Rappel annulé"),
    };
    Ok(Done::shown(said).undone_by(undo))
}

fn remove(state: &AppState, alarms: &[&Alarm]) -> AppResult<()> {
    let db = lock(state)?;
    for alarm in alarms {
        db.execute("DELETE FROM desk_alarms WHERE id = ?1", params![alarm.id])?;
    }
    Ok(())
}

/// Ce qui sonne à `now` : une fois chacun. Rend les phrases des cartes.
pub(super) fn ring_due(state: &Arc<AppState>, machine: &dyn Machine, now: i64) -> Vec<String> {
    let due: Vec<Alarm> = match all(state) {
        Ok(alarms) => alarms.into_iter().filter(|alarm| alarm.at <= now).collect(),
        Err(error) => {
            log::warn!("Minuteurs et rappels non lus : {}", error.message);
            return Vec::new();
        }
    };
    let mut rung = Vec::new();
    for alarm in due {
        // Le prend pour soi : il ne sonne qu’une fois.
        let claimed = lock(state).is_ok_and(|db| db.execute("DELETE FROM desk_alarms WHERE id = ?1", params![alarm.id]).is_ok_and(|gone| gone == 1));
        if !claimed {
            continue;
        }
        let title = match (alarm.kind, &alarm.subject) {
            (Kind::Timer, Some(subject)) => crate::i18n::fr(format!("Minuteur terminé : {subject}")),
            (Kind::Timer, None) => crate::i18n::fr(format!("Minuteur terminé")),
            (Kind::Reminder, Some(subject)) => crate::i18n::fr(format!("Rappel : {subject}")),
            (Kind::Reminder, None) => crate::i18n::fr(format!("C’est l’heure de votre rappel")),
        };
        let mut title = tr(&title);
        if now - alarm.at > LATE_MS {
            let hour = hour_of(alarm.at, date_of(now));
            title = tr(&crate::i18n::fr(format!("{title} (prévu à {hour})")));
        }
        crate::pill::tell::card(state, &title, false);
        rung.push(title);
    }
    if !rung.is_empty() {
        machine.chime();
    }
    rung
}
