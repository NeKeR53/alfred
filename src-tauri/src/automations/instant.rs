//! Les heures écrites et lues par les déclencheurs datés.

use chrono::Duration;
use chrono::TimeZone;
use chrono::SecondsFormat;
use chrono::{DateTime, Local, NaiveDateTime, Utc};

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

pub(super) fn parsed(text: Option<String>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&text?).ok().map(|date| date.with_timezone(&Utc))
}
