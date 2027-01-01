//! Un rendez-vous et une lecture d’agenda, tels que la source les rend et que la base les garde.

use std::collections::BTreeMap;
use chrono::{DateTime, Local, NaiveDate, Utc};
use serde_json::Value;
use std::collections::HashSet;
use super::instant::{instant_in, parse_instant};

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
    pub(super) fn read(raw: &Value) -> Result<Self, String> {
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
pub(super) struct Seen {
    pub(super) events: Vec<Event>,
    pub(super) from: DateTime<Utc>,
    pub(super) to: DateTime<Utc>,
    pub(super) at: DateTime<Utc>,
}

pub(super) fn stored_events(text: &str) -> Vec<Event> {
    serde_json::from_str::<Vec<Value>>(text).unwrap_or_default().iter().filter_map(|raw| Event::read(raw).ok()).collect()
}

pub(super) fn raw_events(events: &[Event]) -> String {
    Value::Array(events.iter().map(|event| event.raw.clone()).collect()).to_string()
}

#[derive(Debug, Default, Clone)]
pub(super) struct SourceRow {
    pub(super) seen: Option<Seen>,
    pub(super) tried: Option<DateTime<Utc>>,
    pub(super) failing_since: Option<DateTime<Utc>>,
    pub(super) error: Option<String>,
    pub(super) told: bool,
    /// Module secret lu par la source : ses données ne vont qu’à un modèle secret (A-24).
    pub(super) secret: Option<String>,
}

pub(super) type Departed = HashSet<(String, String)>;
