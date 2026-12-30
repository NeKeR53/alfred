//! Les deux déclencheurs datés (`docs/automatisations.md`) : « Une seule fois » (A-37) et « Selon l’agenda » (A-38).
//!
//! La boucle du planning les mène (`advance`), avec l’heure qu’on lui donne. Rien n’attend sur elle : la lecture d’une
//! source d’agenda part en tâche de fond, et les départs de cette source suivent son arrivée.
//!
//! - **Une fois** : le départ est écrit (`done_at`) en une seule instruction avant de lancer.
//! - **Agenda** : une source (un script gardé d’un agent) est lue une fois pour toutes ses automatisations. Chaque départ
//!   est d’abord une ligne de `automation_departures` (automatisation, rendez-vous, instant prévu), puis « parti » avant
//!   de lancer : ni double départ, ni départ rejoué. Une automatisation occupée garde la ligne pour après son passage.
//! - **Une erreur n’est jamais une absence** : une lecture en échec garde la dernière lecture réussie.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{existing, load_all, lock_db, log_line, Automation, Origin, Slot, Trigger};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Une source est relue à cet intervalle.
const READ_EVERY: i64 = 5;
/// Avant un départ, la lecture a moins que cet âge, en secondes.
const FRESH_SECONDS: i64 = 60;
/// Une panne de source se voit après cette durée, en minutes.
const FAILING_SHOWN: i64 = 30;
/// Retard toléré d’un départ prévu après la fin du rendez-vous, en heures.
const AFTER_END_HOURS: i64 = 12;
/// Une ligne de départ est gardée ce temps après la fin de son rendez-vous, en jours.
const KEPT_DAYS: i64 = 7;
/// Fenêtre large, en jours : un rendez-vous disparu s’y cherche avant de passer pour annulé.
const WIDE_DAYS: i64 = 366;
/// Délai le plus long avant ou après un rendez-vous : 30 jours.
pub const MAX_OFFSET_MINUTES: i32 = 30 * 24 * 60;

// ---------------------------------------------------------------------------------------------------------------
// Définition
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum On {
    /// Un délai avant ou après le début ou la fin d’un rendez-vous.
    #[default]
    Time,
    /// Un rendez-vous ajouté, déplacé, modifié ou annulé.
    Change,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Anchor {
    #[default]
    Start,
    End,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Calendar {
    /// Script gardé d’un agent : « courrier/scripts/agenda.ts ».
    pub source: String,
    #[serde(default)]
    pub on: On,
    /// Négatif : avant ; positif : après.
    #[serde(default)]
    pub minutes: i32,
    #[serde(default)]
    pub anchor: Anchor,
    /// Un rendez-vous précis, par son `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// Le titre contient ce texte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub with_guests: bool,
    /// Les journées entières sont écartées sauf demande.
    #[serde(default, skip_serializing_if = "is_false")]
    pub all_day: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_minutes: Option<u32>,
}

impl Calendar {
    pub fn check(&self) -> AppResult<()> {
        if crate::agents::api::parse(&self.source).is_none() {
            return Err(AppError::new(
                "Source d’agenda : un script gardé d’un agent (« <agent>/scripts/agenda.ts » ou « scripts/agenda.ts »), qui rend { events: [...] }.",
            ));
        }
        if self.minutes.unsigned_abs() > MAX_OFFSET_MINUTES as u32 {
            return Err(AppError::new("« minutes » va de -43200 à 43200 (30 jours)."));
        }
        Ok(())
    }

    fn matches(&self, event: &Event) -> bool {
        self.event.as_deref().is_none_or(|id| id == event.id)
            && self.title.as_deref().is_none_or(|word| event.title.to_lowercase().contains(&word.trim().to_lowercase()))
            && (!self.with_guests || event.guests)
            && (self.all_day || !event.all_day || self.event.is_some())
    }

    /// Instant prévu d’un rendez-vous.
    fn planned(&self, event: &Event) -> DateTime<Utc> {
        let anchor = match self.anchor {
            Anchor::Start => event.start,
            Anchor::End => event.end,
        };
        anchor + Duration::minutes(i64::from(self.minutes))
    }

    /// Jusqu’à quand ce départ vaut encore : la fin du rendez-vous, ou 12 h pour un départ d’après la fin.
    fn deadline(&self, planned: DateTime<Utc>, event: &Event) -> DateTime<Utc> {
        let base = if planned >= event.end { planned + Duration::hours(AFTER_END_HOURS) } else { event.end };
        match self.late_minutes {
            Some(late) => base.min(planned + Duration::minutes(i64::from(late))),
            None => base,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Heures
// ---------------------------------------------------------------------------------------------------------------

/// Une heure locale du fuseau `zone`. Deux fois la même (retour à l’heure d’hiver) : la première. Sautée (passage à
/// l’heure d’été) : une heure plus tard.
pub fn instant_in<Z: TimeZone>(zone: &Z, local: NaiveDateTime) -> Option<DateTime<Utc>> {
    zone.from_local_datetime(&local)
        .earliest()
        .or_else(|| zone.from_local_datetime(&(local + Duration::hours(1))).earliest())
        .map(|date| date.with_timezone(&Utc))
}

/// Une heure écrite : avec un décalage (« …+01:00 », « …Z »), ou locale (« 2027-01-05T09:50 »).
pub fn parse_instant(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Some(date.with_timezone(&Utc));
    }
    for format in ["%Y-%m-%dT%H:%M%:z", "%Y-%m-%dT%H:%M:%S%z", "%Y-%m-%dT%H:%M%z"] {
        if let Ok(date) = DateTime::parse_from_str(text, format) {
            return Some(date.with_timezone(&Utc));
        }
    }
    let local = ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S%.f"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())?;
    instant_in(&Local, local)
}

pub fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn parsed(text: Option<String>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&text?).ok().map(|date| date.with_timezone(&Utc))
}

// ---------------------------------------------------------------------------------------------------------------
// Rendez-vous
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    pub cancelled: bool,
    pub guests: bool,
    /// Tel que la source l’a rendu : ce que reçoit `$event`.
    pub raw: Value,
}

impl Event {
    fn read(raw: &Value) -> Result<Self, String> {
        let text = |name: &str| raw.get(name).and_then(Value::as_str).map(str::to_string);
        let id = text("id").filter(|id| !id.is_empty()).ok_or("un rendez-vous n’a pas d’« id » (texte)")?;
        let moment = |name: &str| -> Result<Option<DateTime<Utc>>, String> {
            let Some(written) = text(name) else { return Ok(None) };
            // Une date seule : une journée entière, à minuit local.
            if let Ok(day) = NaiveDate::parse_from_str(&written, "%Y-%m-%d") {
                return Ok(day.and_hms_opt(0, 0, 0).and_then(|at| instant_in(&Local, at)));
            }
            parse_instant(&written).map(Some).ok_or_else(|| format!("« {name} » illisible dans le rendez-vous « {id} » : « {written} »"))
        };
        let start = moment("start")?.ok_or_else(|| format!("le rendez-vous « {id} » n’a pas de « start »"))?;
        let end = moment("end")?.filter(|end| *end >= start).unwrap_or(start);
        let flag = |name: &str| raw.get(name).and_then(Value::as_bool).unwrap_or(false);
        let guests = match raw.get("guests") {
            Some(Value::Array(guests)) => !guests.is_empty(),
            Some(Value::Number(count)) => count.as_u64().is_some_and(|count| count > 0),
            Some(Value::Bool(any)) => *any,
            _ => false,
        };
        let all_day = flag("allDay") || text("start").is_some_and(|start| start.len() == 10);
        Ok(Self { title: text("title").unwrap_or_default(), start, end, all_day, cancelled: flag("cancelled"), guests, raw: raw.clone(), id })
    }
}

/// La réponse d’une source : `{ events: [...] }`. Un même `id` deux fois : le dernier.
pub fn read_events(output: &Value) -> Result<Vec<Event>, String> {
    let list = output.get("events").and_then(Value::as_array).ok_or("la source rend { events: [...] }")?;
    let mut events = BTreeMap::new();
    for raw in list {
        let event = Event::read(raw)?;
        events.insert(event.id.clone(), event);
    }
    let mut events: Vec<Event> = events.into_values().collect();
    events.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    Ok(events)
}

/// Une lecture réussie : les rendez-vous et la fenêtre qu’elle couvre.
#[derive(Debug, Clone)]
struct Seen {
    events: Vec<Event>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    at: DateTime<Utc>,
}

fn stored_events(text: &str) -> Vec<Event> {
    serde_json::from_str::<Vec<Value>>(text).unwrap_or_default().iter().filter_map(|raw| Event::read(raw).ok()).collect()
}

fn raw_events(events: &[Event]) -> String {
    Value::Array(events.iter().map(|event| event.raw.clone()).collect()).to_string()
}

#[derive(Debug, Default, Clone)]
struct SourceRow {
    seen: Option<Seen>,
    tried: Option<DateTime<Utc>>,
    failing_since: Option<DateTime<Utc>>,
    error: Option<String>,
    told: bool,
    /// Module secret lu par la source : ses données ne vont qu’à un modèle secret (A-24).
    secret: Option<String>,
}

fn source_row(db: &Connection, space: &str, source: &str) -> AppResult<SourceRow> {
    Ok(db
        .query_row(
            "SELECT events, from_at, to_at, read_at, tried_at, failing_since, error, told, secret FROM calendar_reads WHERE space = ?1 AND source = ?2",
            params![space, source],
            |row| {
                let events: Option<String> = row.get(0)?;
                let seen = match (events, parsed(row.get(1)?), parsed(row.get(2)?), parsed(row.get(3)?)) {
                    (Some(events), Some(from), Some(to), Some(at)) => Some(Seen { events: stored_events(&events), from, to, at }),
                    _ => None,
                };
                Ok(SourceRow {
                    seen,
                    tried: parsed(row.get(4)?),
                    failing_since: parsed(row.get(5)?),
                    error: row.get(6)?,
                    told: row.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
                    secret: row.get(8)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

/// Tables et colonnes des déclencheurs datés, dans la base d’Alfred.
pub fn tables(db: &Connection) -> AppResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS automation_departures (
            space TEXT NOT NULL, automation TEXT NOT NULL, event TEXT NOT NULL, planned TEXT NOT NULL, ends TEXT NOT NULL,
            state TEXT NOT NULL, payload TEXT, PRIMARY KEY (space, automation, event, planned));
         CREATE TABLE IF NOT EXISTS calendar_reads (
            space TEXT NOT NULL, source TEXT NOT NULL, events TEXT, from_at TEXT, to_at TEXT, read_at TEXT, tried_at TEXT,
            failing_since TEXT, error TEXT, told INTEGER, secret TEXT, PRIMARY KEY (space, source));
         CREATE TABLE IF NOT EXISTS calendar_marks (
            space TEXT NOT NULL, automation TEXT NOT NULL, events TEXT NOT NULL, from_at TEXT NOT NULL, to_at TEXT NOT NULL,
            read_at TEXT NOT NULL, PRIMARY KEY (space, automation));",
    )?;
    Ok(())
}

/// L’automatisation part (ou repart) sous ce déclencheur : rien de ce qui attendait ne reste (A-40 compris). `armed` : l’instant à
/// partir duquel un départ d’agenda la concerne. `fresh` : son déclencheur a changé, elle n’est plus « faite » et son
/// repère d’agenda repart.
pub fn arm(db: &Connection, space: &str, id: &str, armed: DateTime<Utc>, fresh: bool) -> AppResult<()> {
    db.execute("UPDATE automations SET armed_at = ?3, missed_at = NULL WHERE space = ?1 AND id = ?2", params![space, id, iso(armed)])?;
    db.execute("DELETE FROM automation_departures WHERE space = ?1 AND automation = ?2 AND state = 'due'", params![space, id])?;
    if fresh {
        db.execute("UPDATE automations SET done_at = NULL, done_status = NULL, target = NULL WHERE space = ?1 AND id = ?2", params![space, id])?;
        db.execute("DELETE FROM calendar_marks WHERE space = ?1 AND automation = ?2", params![space, id])?;
        // La source est relue au prochain réveil de la boucle.
        db.execute("UPDATE calendar_reads SET tried_at = NULL WHERE space = ?1", params![space])?;
    }
    Ok(())
}

/// L’automatisation est supprimée : ses départs et son repère avec elle.
pub fn forget(db: &Connection, space: &str, id: &str) -> AppResult<()> {
    db.execute("DELETE FROM automation_departures WHERE space = ?1 AND automation = ?2", params![space, id])?;
    db.execute("DELETE FROM calendar_marks WHERE space = ?1 AND automation = ?2", params![space, id])?;
    Ok(())
}

/// Réveil de l’ordinateur : chaque source est relue sans attendre son intervalle.
pub fn wake(state: &AppState) {
    let Some(space) = state.try_space() else { return };
    if let Ok(db) = lock_db(state) {
        let _ = db.execute("UPDATE calendar_reads SET tried_at = NULL WHERE space = ?1", params![space.key()]);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// La boucle
// ---------------------------------------------------------------------------------------------------------------

/// Sources en cours de lecture : deux lectures d’une même source ne se croisent jamais.
fn reading() -> &'static Mutex<HashSet<(String, String)>> {
    static READING: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    READING.get_or_init(Default::default)
}

/// Un réveil de la boucle : les « une fois » dont l’heure est atteinte partent ; chaque source d’agenda utile est lue
/// au besoin, puis ses départs suivent. Rend les automatisations « une fois » lancées.
pub fn advance(state: &Arc<AppState>, space: &Space, all: &[Automation], now: DateTime<Utc>) -> Vec<String> {
    let key = space.key();
    let launched = once(state, &key, all, now);
    let mut sources: BTreeMap<&str, Vec<&Automation>> = BTreeMap::new();
    for automation in all.iter().filter(|automation| automation.is_active()) {
        if let Trigger::Calendar(calendar) = &automation.trigger {
            sources.entry(calendar.source.as_str()).or_default().push(automation);
        }
    }
    if let Ok(db) = lock_db(state) {
        let old = iso(now - Duration::days(KEPT_DAYS));
        let _ = db.execute("DELETE FROM automation_departures WHERE space = ?1 AND ends < ?2 AND state != 'due'", params![key, old]);
    }
    for (source, users) in sources {
        if reading().lock().is_ok_and(|reading| reading.contains(&(key.clone(), source.to_string()))) {
            continue;
        }
        let Ok(row) = lock_db(state).and_then(|db| source_row(&db, &key, source)) else { continue };
        let age = row.tried.map(|tried| now - tried);
        let stale = age.is_none_or(|age| age >= Duration::minutes(READ_EVERY) || age < Duration::zero());
        // Avant un départ, la lecture a moins d’une minute : un rendez-vous déplacé à la dernière minute est respecté.
        let due = age.is_some_and(|age| age >= Duration::seconds(FRESH_SECONDS)) && departing(state, &key, &users, &row, now);
        if stale || due {
            read(state, space, source, window(&users, now), now);
        } else {
            evaluate(state, space, source, now);
        }
    }
    launched
}

fn once(state: &Arc<AppState>, key: &str, all: &[Automation], now: DateTime<Utc>) -> Vec<String> {
    let mut launched = Vec::new();
    for automation in all.iter().filter(|automation| automation.is_active()) {
        let Trigger::Once { at, late_minutes } = &automation.trigger else { continue };
        let Some(at) = parsed(Some(at.clone())) else { continue };
        if now < at {
            continue;
        }
        let late = late_minutes.is_some_and(|late| now - at > Duration::minutes(i64::from(late)));
        // Occupée (« Exécuter maintenant ») : au réveil suivant.
        let slot = if late {
            None
        } else {
            match Slot::take(&state, key, &automation.id) {
                Some(slot) => Some(slot),
                None => continue,
            }
        };
        // Le départ s’écrit avant de lancer, en une instruction : ni deux départs, ni un départ après un redémarrage.
        let claimed = lock_db(state).and_then(|db| {
            let status = if late { "dropped" } else { "running" };
            Ok(db.execute(
                "UPDATE automations SET done_at = ?3, done_status = ?4 WHERE space = ?1 AND id = ?2 AND done_at IS NULL AND enabled = 1",
                params![key, automation.id, iso(now), status],
            )? == 1)
        });
        if !claimed.unwrap_or(false) {
            continue;
        }
        let Some(slot) = slot else {
            let minutes = late_minutes.unwrap_or_default();
            journal(state, &automation.id, &crate::kernel::i18n::fr(format!("Abandonnée : prévue le {}, plus de {minutes} min de retard.", shown(at))));
            state.emit("automations:changed", Value::Null);
            continue;
        };
        launched.push(automation.id.clone());
        let (state, key, automation) = (state.clone(), key.to_string(), automation.clone());
        crate::kernel::blocking::spawn(async move {
            let result = super::run_held(&state, &key, &automation, Origin::Once, None, slot, None).await;
            finish_once(&state, &key, &automation.id, result.is_ok());
        });
    }
    launched
}

/// L’issue d’un « une fois » : celle du passage qui vient de finir.
fn finish_once(state: &AppState, key: &str, id: &str, ok: bool) {
    let written = lock_db(state).and_then(|db| {
        let stopped = existing(&db, key, id)?.last_status.as_deref() == Some("stopped");
        let status = if stopped { "stopped" } else if ok { "ok" } else { "error" };
        db.execute("UPDATE automations SET done_status = ?3 WHERE space = ?1 AND id = ?2 AND done_status = 'running'", params![key, id, status])?;
        Ok(())
    });
    if let Err(error) = written {
        log::warn!("issue de l’automatisation {id} non enregistrée : {}", error.message);
    }
    state.emit("automations:changed", Value::Null);
}

/// L’heure dite, à l’heure locale.
fn shown(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%d/%m %H:%M").to_string()
}

fn journal(state: &AppState, id: &str, summary: &str) {
    log_line(state, "automation", id, true, None, summary, None);
}

/// La fenêtre lue : de J−1 à J+8, élargie par les délais les plus longs, et jusqu’au rendez-vous précis qu’on suit
/// (pas encore vu : un an).
fn window(users: &[&Automation], now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let (mut before, mut after) = (Duration::days(1), Duration::days(8));
    for automation in users {
        let Trigger::Calendar(calendar) = &automation.trigger else { continue };
        let offset = Duration::minutes(i64::from(calendar.minutes));
        after = after.max(-offset + Duration::days(1));
        before = before.max(offset + Duration::hours(AFTER_END_HOURS));
        if calendar.event.is_some() {
            after = after.max(match target(automation) {
                Some(last) => last.start - now + Duration::days(1),
                None => Duration::days(WIDE_DAYS),
            });
        }
    }
    (now - before, now + after)
}

/// Le rendez-vous précis d’une automatisation, tel qu’il a été lu la dernière fois.
fn target(automation: &Automation) -> Option<Event> {
    automation.target.as_deref().and_then(|raw| Event::read(&serde_json::from_str(raw).ok()?).ok())
}

/// Un rendez-vous connu, à venir, manque à cette lecture : annulé, ou déplacé hors de la fenêtre.
fn misses(before: Option<&Seen>, events: &[Event], (from, to): (DateTime<Utc>, DateTime<Utc>), now: DateTime<Utc>) -> bool {
    let present: HashSet<&str> = events.iter().map(|event| event.id.as_str()).collect();
    before.is_some_and(|before| {
        before.events.iter().any(|event| !event.cancelled && event.end > now && event.start >= from && event.start < to && !present.contains(event.id.as_str()))
    })
}

type Departed = HashSet<(String, String)>;

fn departed(db: &Connection, space: &str, id: &str) -> AppResult<Departed> {
    let mut statement = db.prepare("SELECT event, planned FROM automation_departures WHERE space = ?1 AND automation = ?2")?;
    let rows = statement.query_map(params![space, id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Rendez-vous dont le départ est atteint et pas encore écrit.
fn reached<'a>(automation: &Automation, calendar: &'a Calendar, events: &'a [Event], done: &'a Departed, now: DateTime<Utc>) -> impl Iterator<Item = (&'a Event, DateTime<Utc>)> + 'a {
    let armed = parsed(automation.armed_at.clone());
    events.iter().filter_map(move |event| {
        if event.cancelled || !calendar.matches(event) {
            return None;
        }
        let planned = calendar.planned(event);
        // Prévu avant sa création ou sa reprise : seulement pour un rendez-vous pas encore commencé.
        let before_armed = armed.is_some_and(|armed| planned < armed && event.start <= armed);
        (planned <= now && !before_armed && !done.contains(&(event.id.clone(), iso(planned)))).then_some((event, planned))
    })
}

fn departing(state: &AppState, key: &str, users: &[&Automation], row: &SourceRow, now: DateTime<Utc>) -> bool {
    let Some(seen) = &row.seen else { return false };
    let Ok(db) = lock_db(state) else { return false };
    users.iter().any(|automation| {
        let Trigger::Calendar(calendar) = &automation.trigger else { return false };
        if calendar.on != On::Time {
            return false;
        }
        let Ok(done) = departed(&db, key, &automation.id) else { return false };
        let waits = reached(automation, calendar, &seen.events, &done, now).any(|(event, planned)| now <= calendar.deadline(planned, event));
        waits
    })
}

/// Lit la source en tâche de fond, puis fait partir ce qui doit l’être.
fn read(state: &Arc<AppState>, space: &Space, source: &str, window: (DateTime<Utc>, DateTime<Utc>), now: DateTime<Utc>) {
    let key = space.key();
    let claim = (key.clone(), source.to_string());
    if !reading().lock().is_ok_and(|mut reading| reading.insert(claim.clone())) {
        return;
    }
    let (state, space, source) = (state.clone(), space.clone(), source.to_string());
    crate::kernel::blocking::spawn(async move {
        let _claim = Claim(claim);
        let (from, mut to) = window;
        // Ses lignes de Journal sont retenues, et écrites seulement si la lecture échoue : elle part 288 fois par jour.
        let pass = crate::kernel::listening_pass::ListeningPass::open(&format!("agenda-{key}-{source}"));
        let scope = super::space_scope(&space, &format!("agenda-{}", super::slug(&source)));
        let before = crate::kernel::blocking::run(|| lock_db(&state).and_then(|db| source_row(&db, &key, &source))).ok().and_then(|row| row.seen);
        let wide = now + Duration::days(WIDE_DAYS);
        let runs = state.port::<dyn crate::agents::api::Runs>();
        let (events, modules) = loop {
            let input = json!({ "from": iso(from), "to": iso(to) });
            let run = crate::kernel::listening_pass::within(Some(pass.clone()), runs.run_script(&state, &space, &source, scope.clone(), input));
            let (outcome, modules) = Box::pin(run).await;
            let events = outcome.map_err(|error| error.message).and_then(|output| read_events(&output));
            // Disparu : une seconde lecture, large, dit s’il est annulé ou déplacé loin. En échec, elle ne dit rien.
            if to < wide && events.as_ref().is_ok_and(|events| misses(before.as_ref(), events, (from, to), now)) {
                to = wide;
                continue;
            }
            break (events, modules);
        };
        let secrecy = state.port::<dyn crate::ai::api::Secrecy>();
        let secret = crate::kernel::blocking::run(|| modules.into_iter().find(|module| secrecy.module_secret(&state, module)));
        let failed = events.is_err();
        let changed = crate::kernel::blocking::run(|| {
            let db = lock_db(&state)?;
            if failed {
                pass.write(&db);
            }
            record_read(&db, &key, &source, events, (from, to), now, secret)
        });
        match changed {
            Ok(true) => state.emit("automations:changed", Value::Null),
            Ok(false) => {}
            Err(error) => log::warn!("lecture de l’agenda {source} non enregistrée : {}", error.message),
        }
        // L’espace a changé pendant la lecture : ses automatisations ne partent pas.
        if state.try_space().is_some_and(|open| open.key() == key) {
            evaluate(&state, &space, &source, now);
        }
    });
}

struct Claim((String, String));

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut reading) = reading().lock() {
            reading.remove(&self.0);
        }
    }
}

/// Range l’issue d’une lecture ; vrai si l’écran doit se relire.
fn record_read(
    db: &Connection,
    space: &str,
    source: &str,
    events: Result<Vec<Event>, String>,
    (from, to): (DateTime<Utc>, DateTime<Utc>),
    now: DateTime<Utc>,
    secret: Option<String>,
) -> AppResult<bool> {
    let before = source_row(db, space, source)?;
    db.execute("INSERT OR IGNORE INTO calendar_reads (space, source) VALUES (?1, ?2)", params![space, source])?;
    match events {
        Ok(events) => {
            db.execute(
                "UPDATE calendar_reads SET events = ?3, from_at = ?4, to_at = ?5, read_at = ?6, tried_at = ?6, failing_since = NULL, error = NULL, told = 0, secret = ?7 WHERE space = ?1 AND source = ?2",
                params![space, source, raw_events(&events), iso(from), iso(to), iso(now), secret],
            )?;
            Ok(before.error.is_some() || before.seen.is_none_or(|seen| seen.events != events))
        }
        Err(error) => {
            db.execute(
                "UPDATE calendar_reads SET tried_at = ?3, failing_since = COALESCE(failing_since, ?3), error = ?4 WHERE space = ?1 AND source = ?2",
                params![space, source, iso(now), error],
            )?;
            Ok(false)
        }
    }
}

/// Une panne de plus de 30 minutes : dite une fois au Journal et sur chaque automatisation de la source.
fn tell_failure(state: &AppState, key: &str, source: &str, users: &[Automation], row: &SourceRow, now: DateTime<Utc>) {
    let Some(since) = row.failing_since else { return };
    if row.told || now - since < Duration::minutes(FAILING_SHOWN) {
        return;
    }
    let Ok(db) = lock_db(state) else { return };
    let claimed = db.execute("UPDATE calendar_reads SET told = 1 WHERE space = ?1 AND source = ?2 AND told IS NOT 1", params![key, source]);
    if claimed.ok() != Some(1) {
        return;
    }
    for automation in users {
        let _ = db.execute("UPDATE automations SET unseen_failure = '1' WHERE space = ?1 AND id = ?2", params![key, automation.id]);
    }
    drop(db);
    let error = row.error.clone().unwrap_or_default();
    for automation in users {
        let summary = crate::kernel::i18n::fr(format!("Agenda illisible depuis {} : {error}", shown(since)));
        log_line(state, "automation", &automation.id, false, None, &summary, None);
    }
    state.emit("automations:changed", Value::Null);
}

/// Les automatisations actives d’une source, sur sa dernière lecture réussie : écrit les départs atteints, puis lance.
fn evaluate(state: &Arc<AppState>, space: &Space, source: &str, now: DateTime<Utc>) {
    let key = space.key();
    let Ok((users, row)) = lock_db(state).and_then(|db| {
        let users: Vec<Automation> = load_all(&db, &key)?
            .into_iter()
            .filter(|automation| automation.is_active() && matches!(&automation.trigger, Trigger::Calendar(calendar) if calendar.source == source))
            .collect();
        Ok((users, source_row(&db, &key, source)?))
    }) else {
        return;
    };
    tell_failure(state, &key, source, &users, &row, now);
    let Some(seen) = &row.seen else { return };
    for automation in users {
        let Trigger::Calendar(calendar) = &automation.trigger else { continue };
        let written = match calendar.on {
            On::Time => due_times(state, &key, &automation, calendar, seen, now),
            On::Change => due_changes(state, &key, &automation, calendar, seen),
        };
        if let Err(error) = written {
            log::warn!("départs de l’automatisation {} non écrits : {}", automation.id, error.message);
        }
        drain(state, &key, &automation.id);
        if let Some(event) = &calendar.event {
            if let Err(error) = settle(state, &key, &automation, calendar, event, seen, now) {
                log::warn!("automatisation {} : {}", automation.id, error.message);
            }
        }
    }
}

fn insert(db: &Connection, space: &str, id: &str, event: &str, planned: DateTime<Utc>, ends: DateTime<Utc>, state: &str, payload: &Value) -> AppResult<bool> {
    Ok(db.execute(
        "INSERT OR IGNORE INTO automation_departures (space, automation, event, planned, ends, state, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![space, id, event, iso(planned), iso(ends), state, payload.to_string()],
    )? == 1)
}

fn due_times(state: &AppState, key: &str, automation: &Automation, calendar: &Calendar, seen: &Seen, now: DateTime<Utc>) -> AppResult<()> {
    let mut dropped = Vec::new();
    {
        let db = lock_db(state)?;
        let done = departed(&db, key, &automation.id)?;
        for (event, planned) in reached(automation, calendar, &seen.events, &done, now) {
            // Le retard se juge quand le départ est vu pour la première fois : l’attente d’un passage n’en est pas un.
            let late = now > calendar.deadline(planned, event);
            let status = if late { "dropped" } else { "due" };
            if insert(&db, key, &automation.id, &event.id, planned, event.end, status, &event.raw)? && late {
                dropped.push((event.title.clone(), planned));
            }
        }
    }
    for (title, planned) in dropped {
        journal(state, &automation.id, &crate::kernel::i18n::fr(format!("Abandonnée pour « {title} » : prévue le {}, trop tard pour partir.", shown(planned))));
    }
    Ok(())
}

/// Un changement entre le repère et la lecture : `added`, `moved`, `updated`, `cancelled`, avec l’avant et l’après.
fn changes<'a>(mark: &'a Seen, seen: &'a Seen) -> Vec<(&'static str, Option<&'a Event>, &'a Event)> {
    let known: BTreeMap<&str, &Event> = mark.events.iter().map(|event| (event.id.as_str(), event)).collect();
    let present: HashSet<&str> = seen.events.iter().map(|event| event.id.as_str()).collect();
    let covered = |event: &Event, window: &Seen| event.start >= window.from && event.start < window.to;
    let mut found = Vec::new();
    for event in &seen.events {
        match known.get(event.id.as_str()) {
            // Entré dans la fenêtre parce que le temps passe : ce n’est pas un ajout.
            None if !event.cancelled && covered(event, mark) => found.push(("added", None, event)),
            None => {}
            Some(before) if event.cancelled && !before.cancelled => found.push(("cancelled", Some(*before), event)),
            Some(before) if before.cancelled && !event.cancelled => found.push(("added", Some(*before), event)),
            Some(_) if event.cancelled => {}
            Some(before) if before.start != event.start || before.end != event.end => found.push(("moved", Some(*before), event)),
            Some(before) if differs(&before.raw, &event.raw) => found.push(("updated", Some(*before), event)),
            Some(_) => {}
        }
    }
    for event in &mark.events {
        if !event.cancelled && !present.contains(event.id.as_str()) && covered(event, seen) {
            found.push(("cancelled", Some(event), event));
        }
    }
    found
}

/// Les champs qu’on lit d’un rendez-vous ; un détail propre à la source (heure de synchronisation) n’est pas un
/// changement.
fn differs(before: &Value, after: &Value) -> bool {
    ["title", "allDay", "guests", "place", "link"].iter().any(|field| before.get(field) != after.get(field))
}

fn due_changes(state: &AppState, key: &str, automation: &Automation, calendar: &Calendar, seen: &Seen) -> AppResult<()> {
    let mut db = lock_db(state)?;
    let mark = db
        .query_row(
            "SELECT events, from_at, to_at, read_at FROM calendar_marks WHERE space = ?1 AND automation = ?2",
            params![key, automation.id],
            |row| {
                let events: String = row.get(0)?;
                Ok((events, parsed(row.get(1)?), parsed(row.get(2)?), parsed(row.get(3)?)))
            },
        )
        .optional()?
        .and_then(|(events, from, to, at)| Some(Seen { events: stored_events(&events), from: from?, to: to?, at: at? }));
    if mark.as_ref().is_some_and(|mark| mark.at >= seen.at) {
        return Ok(());
    }
    // Le repère avance avec les départs qu’il donne, d’un seul tenant.
    let transaction = db.transaction()?;
    if let Some(mark) = &mark {
        for (change, before, event) in changes(mark, seen) {
            if !calendar.matches(event) && !before.is_some_and(|before| calendar.matches(before)) {
                continue;
            }
            let payload = json!({ "change": change, "before": before.map(|before| before.raw.clone()), "event": event.raw });
            insert(&transaction, key, &automation.id, &event.id, seen.at, event.end.max(seen.at), "due", &payload)?;
        }
    }
    transaction.execute(
        "INSERT OR REPLACE INTO calendar_marks (space, automation, events, from_at, to_at, read_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![key, automation.id, raw_events(&seen.events), iso(seen.from), iso(seen.to), iso(seen.at)],
    )?;
    transaction.commit()?;
    Ok(())
}

/// Lance le plus ancien départ en attente d’une automatisation libre ; à la fin de son passage, le suivant.
fn drain(state: &Arc<AppState>, key: &str, id: &str) {
    loop {
        let next = lock_db(state).and_then(|db| {
            let automation = existing(&db, key, id)?;
            let next = db
                .query_row(
                    "SELECT event, planned, payload FROM automation_departures WHERE space = ?1 AND automation = ?2 AND state = 'due' ORDER BY planned, event LIMIT 1",
                    params![key, id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?)),
                )
                .optional()?;
            let Some(next) = next.filter(|_| automation.is_active()) else { return Ok(None) };
            let Trigger::Calendar(calendar) = &automation.trigger else { return Ok(None) };
            let source = source_row(&db, key, &calendar.source)?;
            // Annulé ou déplacé pendant son attente : il ne part pas (déplacé, il a un autre instant prévu).
            let stale = calendar.on == On::Time
                && !source.seen.as_ref().is_some_and(|seen| {
                    seen.events.iter().any(|event| event.id == next.0 && !event.cancelled && iso(calendar.planned(event)) == next.1)
                });
            Ok(Some((automation, next, source.secret, stale)))
        });
        let Ok(Some((automation, (event, planned, payload), secret, stale))) = next else { return };
        if stale {
            let skipped = lock_db(state).and_then(|db| {
                Ok(db.execute(
                    "UPDATE automation_departures SET state = 'stale' WHERE space = ?1 AND automation = ?2 AND event = ?3 AND planned = ?4",
                    params![key, id, event, planned],
                )?)
            });
            if skipped.is_err() {
                return;
            }
            continue;
        }
        let Some(slot) = Slot::take(&state, key, id) else { return };
        // « Parti » s’écrit avant de lancer.
        let claimed = lock_db(state).and_then(|db| {
            Ok(db.execute(
                "UPDATE automation_departures SET state = 'started' WHERE space = ?1 AND automation = ?2 AND event = ?3 AND planned = ?4 AND state = 'due'",
                params![key, id, event, planned],
            )? == 1)
        });
        if !claimed.unwrap_or(false) {
            return;
        }
        let payload = payload.and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let (state, key) = (state.clone(), key.to_string());
        crate::kernel::blocking::spawn(async move {
            let _ = super::run_held(&state, &key, &automation, Origin::Calendar, payload, slot, secret).await;
            drain(&state, &key, &automation.id);
        });
        return;
    }
}

/// Un rendez-vous précis : l’automatisation est « faite » quand son départ a eu lieu et qu’il est fini, ou qu’il est
/// annulé.
fn settle(state: &Arc<AppState>, key: &str, automation: &Automation, calendar: &Calendar, event: &str, seen: &Seen, now: DateTime<Utc>) -> AppResult<()> {
    let db = lock_db(state)?;
    let found = seen.events.iter().find(|known| known.id == event);
    if let Some(found) = found {
        db.execute("UPDATE automations SET target = ?3 WHERE space = ?1 AND id = ?2", params![key, automation.id, found.raw.to_string()])?;
    }
    let cancelled = match found {
        Some(found) => found.cancelled,
        // Absent d’une lecture réussie qui couvre son heure ; jamais vu : absent de l’année à venir.
        None => target(automation).map_or(seen.to - seen.at >= Duration::days(WIDE_DAYS - 1), |last| last.start >= seen.from && last.start < seen.to),
    };
    let pending: i64 = db.query_row(
        "SELECT COUNT(*) FROM automation_departures WHERE space = ?1 AND automation = ?2 AND state = 'due'",
        params![key, automation.id],
        |row| row.get(0),
    )?;
    let over = found.is_some_and(|found| found.end < now && (calendar.on == On::Change || calendar.planned(found) <= now));
    // Une annulation que l’automatisation suit (`change`) part d’abord.
    if pending > 0 || is_busy(key, &automation.id) || !(cancelled || over) {
        return Ok(());
    }
    let status = if cancelled {
        "cancelled"
    } else {
        match automation.last_status.as_deref() {
            Some("error") => "error",
            Some("stopped") => "stopped",
            Some(_) => "ok",
            None => "dropped",
        }
    };
    let done = db.execute(
        "UPDATE automations SET done_at = ?3, done_status = ?4 WHERE space = ?1 AND id = ?2 AND done_at IS NULL",
        params![key, automation.id, iso(now), status],
    )?;
    drop(db);
    if done == 1 {
        if cancelled {
            let known = found.is_some() || automation.target.is_some();
            let summary = if known {
                crate::kernel::i18n::fr("Rendez-vous annulé : rien ne partira.")
            } else {
                crate::kernel::i18n::fr("Rendez-vous introuvable dans l’année à venir : rien ne partira.")
            };
            journal(state, &automation.id, summary);
        }
        state.emit("automations:changed", Value::Null);
    }
    Ok(())
}

fn is_busy(key: &str, id: &str) -> bool {
    super::is_running(key, id)
}

// ---------------------------------------------------------------------------------------------------------------
// Ce qu’on montre
// ---------------------------------------------------------------------------------------------------------------

/// Ce qu’une ligne d’automatisation datée dit de la suite, lu dans la base : jamais une lecture de la source.
#[derive(Debug, Default)]
pub struct Ahead {
    pub next: Option<DateTime<Utc>>,
    /// Le rendez-vous visé : `{ title, start }`.
    pub event: Option<Value>,
    /// Panne de la source de plus de 30 minutes.
    pub source_error: Option<String>,
}

pub fn ahead(db: &Connection, space: &str, automation: &Automation, now: DateTime<Utc>) -> Ahead {
    let mut ahead = Ahead::default();
    match &automation.trigger {
        Trigger::Once { at, .. } => ahead.next = parsed(Some(at.clone())).filter(|_| automation.is_active()),
        Trigger::Calendar(calendar) => {
            let Ok(row) = source_row(db, space, &calendar.source) else { return ahead };
            // `told` : la boucle l’a dite, après 30 minutes de panne.
            if row.told {
                ahead.source_error = row.error.clone();
            }
            let Some(seen) = row.seen.filter(|_| automation.is_active() && calendar.on == On::Time) else { return ahead };
            let next = seen
                .events
                .iter()
                .filter(|event| !event.cancelled && calendar.matches(event))
                .map(|event| (calendar.planned(event), event))
                .filter(|(planned, _)| *planned > now)
                .min_by_key(|(planned, _)| *planned);
            if let Some((planned, event)) = next {
                ahead.next = Some(planned);
                ahead.event = Some(json!({ "title": event.title, "start": iso(event.start) }));
            }
        }
        _ => {}
    }
    ahead
}

#[cfg(test)]
#[path = "timed_tests.rs"]
pub(super) mod tests;
