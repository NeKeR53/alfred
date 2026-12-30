//! L’heure sous les formes que le cœur garde et compare.

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Local, NaiveDateTime, TimeZone, Utc};

/// Un jeton est tenu pour périmé ce nombre de secondes avant son échéance.
pub const EXPIRY_MARGIN: u64 = 30;

/// Secondes depuis 1970.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_secs()).unwrap_or_default()
}

/// Millisecondes depuis 1970.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as u64).unwrap_or_default()
}

/// [`now_ms`], signé comme les colonnes de SQLite.
pub fn now_millis() -> i64 {
    Utc::now().timestamp_millis()
}

/// Heure locale dite en ISO 8601 UTC ; `None` pour une heure que le passage à l’heure d’été saute.
pub fn to_iso(local: NaiveDateTime) -> Option<String> {
    Local
        .from_local_datetime(&local)
        .earliest()
        .map(|date| date.with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string())
}
