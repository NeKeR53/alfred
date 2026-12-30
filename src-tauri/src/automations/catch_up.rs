//! A-40 (`docs/automatisations.md`) : au réveil du poste, chaque automatisation planifiée (`cron`) manquée pendant la
//! veille part **une** fois, même après dix passages manqués.
//!
//! La boucle du planning donne à chaque tour l’heure et le temps d’éveil (`Watch::turn`). Des minutes sautées entre deux
//! tours : la dernière prévue est retenue en base (`missed_at`). Elle part après `STEADY` d’éveil sans coupure : un
//! réveil d’entretien de macOS (10 à 60 s, souvent sans réseau) ne lance rien.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as Span, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Timelike, Utc};
use rusqlite::params;
use serde_json::{json, Value};

use super::{existing, load_all, lock_db, to_local, Automation, Cron, Origin, Slot, Trigger, WAKE_EVERY};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Temps d’éveil sans coupure avant qu’un rattrapage parte.
const STEADY: Duration = Duration::from_secs(120);
/// Un écart de cet ordre entre l’horloge du mur et le temps d’éveil : le poste a dormi.
const SLEPT: Duration = Duration::from_secs(10);
/// Un passage normal prévu aussi près sert de rattrapage, en minutes.
const NEAR_MINUTES: i64 = 5;

/// Ce que la boucle garde d’un tour à l’autre. Rien au premier : une heure passée Alfred fermé est perdue.
#[derive(Default)]
pub struct Watch {
    last: Option<Turn>,
}

struct Turn {
    at: DateTime<Utc>,
    awake: Duration,
    /// Temps d’éveil à la dernière coupure de la boucle.
    steady_since: Duration,
    space: Option<String>,
}

fn whole_minute(at: DateTime<Utc>) -> DateTime<Utc> {
    at.with_second(0).and_then(|at| at.with_nanosecond(0)).unwrap_or(at)
}

fn local_in<Z: TimeZone>(zone: &Z, at: DateTime<Utc>) -> NaiveDateTime {
    zone.from_utc_datetime(&at.naive_utc()).naive_local()
}

/// Dernière minute prévue strictement entre la minute de `from` et celle de `to`. Les instants sont parcourus, puis lus à
/// l’heure de `zone` : une heure sautée au passage à l’heure d’été, ou une horloge reculée, ne crée rien.
pub(super) fn latest_missed<Z: TimeZone>(cron: &Cron, from: DateTime<Utc>, to: DateTime<Utc>, zone: &Z) -> Option<DateTime<Utc>> {
    let from = whole_minute(from);
    let mut at = whole_minute(to) - Span::minutes(1);
    while at > from {
        if cron.matches(local_in(zone, at)) {
            return Some(at);
        }
        at -= Span::minutes(1);
    }
    None
}

impl Watch {
    /// Un tour de la boucle : retient les heures sautées depuis le tour d’avant, puis fait partir ce qui attend si le
    /// poste est réveillé pour de bon. `awake` : `crate::kernel::awake::now()`. Rend les automatisations lancées.
    pub fn turn<Z: TimeZone>(&mut self, state: &Arc<AppState>, now: DateTime<Utc>, awake: Duration, zone: &Z) -> Vec<String>
    where
        Z::Offset: std::fmt::Display,
    {
        let key = state.try_space().map(|space| space.key());
        let before = self.last.take();
        let steady_since = match &before {
            Some(before) => {
                let wall = (now - before.at).to_std().unwrap_or_default();
                let cut = wall > WAKE_EVERY * 3 || wall.saturating_sub(awake.saturating_sub(before.awake)) > SLEPT;
                if cut { awake } else { before.steady_since }
            }
            None => awake,
        };
        self.last = Some(Turn { at: now, awake, steady_since, space: key.clone() });
        let Some(key) = key else { return Vec::new() };
        // Un autre espace était ouvert : ses heures passées sont perdues.
        if let Some(before) = before.filter(|before| before.space.as_ref() == Some(&key)) {
            if let Err(error) = hold(state, &key, before.at, now, zone) {
                log::warn!("heures manquées non retenues : {}", error.message);
            }
        }
        if awake.saturating_sub(steady_since) < STEADY {
            return Vec::new();
        }
        release(state, &key, now, zone).unwrap_or_else(|error| {
            log::warn!("rattrapage non lancé : {}", error.message);
            Vec::new()
        })
    }
}

/// Retient, pour chaque planning actif, la dernière heure sautée ; une plus récente remplace l’ancienne.
fn hold<Z: TimeZone>(state: &AppState, key: &str, from: DateTime<Utc>, to: DateTime<Utc>, zone: &Z) -> AppResult<()> {
    if whole_minute(to) - whole_minute(from) <= Span::minutes(1) {
        return Ok(());
    }
    let db = lock_db(state)?;
    for automation in load_all(&db, key)?.into_iter().filter(Automation::is_active) {
        let Trigger::Cron { cron } = &automation.trigger else { continue };
        let Ok(cron) = Cron::parse(cron) else { continue };
        let Some(missed) = latest_missed(&cron, from, to, zone) else { continue };
        // Prévue avant sa création ou sa reprise : elle ne la concerne pas.
        let armed = automation.armed_at.as_deref().and_then(super::timed::parse_instant);
        if armed.is_some_and(|armed| missed < whole_minute(armed)) {
            continue;
        }
        db.execute(
            "UPDATE automations SET missed_at = ?3 WHERE space = ?1 AND id = ?2 AND (missed_at IS NULL OR missed_at < ?3)",
            params![key, automation.id, super::timed::iso(missed)],
        )?;
    }
    Ok(())
}

/// L’heure retenue n’a plus lieu de partir.
fn obsolete<Z: TimeZone>(automation: &Automation, missed: DateTime<Utc>, now: DateTime<Utc>, zone: &Z) -> bool {
    let Trigger::Cron { cron } = &automation.trigger else { return true };
    let Ok(cron) = Cron::parse(cron) else { return true };
    if !automation.is_active() {
        return true;
    }
    // Déjà tournée depuis, à la main comprise ; ou partie à la même heure locale, avant un retour à l’heure d’hiver.
    let ran = automation.last_run_at.as_deref().is_some_and(|last| {
        super::timed::parse_instant(last).is_some_and(|at| at >= missed)
            || automation.last_trigger.as_deref() == Some("planning") && to_local(last).map(super::minute_of) == Some(local_in(zone, missed))
    });
    let soon = (0..=NEAR_MINUTES).any(|ahead| cron.matches(local_in(zone, whole_minute(now) + Span::minutes(ahead))));
    ran || soon
}

/// Fait partir, une fois chacune, les heures retenues.
fn release<Z: TimeZone>(state: &Arc<AppState>, key: &str, now: DateTime<Utc>, zone: &Z) -> AppResult<Vec<String>>
where
    Z::Offset: std::fmt::Display,
{
    let held: Vec<(Automation, String)> = {
        let db = lock_db(state)?;
        let mut statement = db.prepare("SELECT id, missed_at FROM automations WHERE space = ?1 AND missed_at IS NOT NULL ORDER BY name, id")?;
        let rows = statement
            .query_map(params![key], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(|(id, held)| Ok((existing(&db, key, &id)?, held))).collect::<AppResult<_>>()?
    };
    let mut launched = Vec::new();
    for (automation, held) in held {
        let missed = super::timed::parse_instant(&held).filter(|missed| !obsolete(&automation, *missed, now, zone));
        let Some(missed) = missed else {
            lock_db(state)?.execute(
                "UPDATE automations SET missed_at = NULL WHERE space = ?1 AND id = ?2 AND missed_at = ?3",
                params![key, automation.id, held],
            )?;
            continue;
        };
        // Occupée : l’heure reste, sans refus au Journal.
        let Some(slot) = Slot::take(&state, key, &automation.id) else { continue };
        // Effacée avant de lancer, en une instruction : un arrêt brutal ne donne pas deux départs.
        let claimed = lock_db(state)?.execute(
            "UPDATE automations SET missed_at = NULL WHERE space = ?1 AND id = ?2 AND missed_at = ?3 AND enabled = 1",
            params![key, automation.id, held],
        )? == 1;
        if !claimed {
            continue;
        }
        launched.push(automation.id.clone());
        let origin = Origin::CatchUp { missed: local_in(zone, missed), today: today(zone, now) };
        let event: Value = json!({ "missed": zone.from_utc_datetime(&missed.naive_utc()).to_rfc3339_opts(SecondsFormat::Secs, false) });
        let (state, key) = (state.clone(), key.to_string());
        crate::kernel::blocking::spawn(async move {
            let _ = super::run_held(&state, &key, &automation, origin, Some(event), slot, None).await;
        });
    }
    Ok(launched)
}

fn today<Z: TimeZone>(zone: &Z, now: DateTime<Utc>) -> NaiveDate {
    local_in(zone, now).date()
}

/// Le déclencheur d’un rattrapage, tel qu’il se lit : « rattrapage de 7 h 30 », avec le jour s’il n’est pas d’aujourd’hui.
pub(super) fn label(missed: NaiveDateTime, today: NaiveDate) -> String {
    use chrono::Datelike;
    let (hour, minute) = (missed.hour(), format!("{:02}", missed.minute()));
    if missed.date() == today {
        crate::kernel::i18n::fr(format!("rattrapage de {hour} h {minute}"))
    } else {
        let (day, month) = (format!("{:02}", missed.day()), format!("{:02}", missed.month()));
        crate::kernel::i18n::fr(format!("rattrapage du {day}/{month} à {hour} h {minute}"))
    }
}

#[cfg(test)]
#[path = "catch_up_tests.rs"]
mod tests;
