//! Le calcul des horaires : planning cron à cinq champs, en heure locale.

use chrono::{DateTime, Local, NaiveDateTime, Timelike};
use crate::kernel::error::{AppError, AppResult};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    pub(super) minutes: u64,
    pub(super) hours: u32,
    pub(super) days: u32,
    pub(super) months: u16,
    pub(super) weekdays: u8,
    /// Le champ jour du mois, ou celui du jour de la semaine, est restreint (pas `*`) : règle de cron, quand les deux
    /// le sont, l’un ou l’autre suffit.
    pub(super) days_restricted: bool,
    pub(super) weekdays_restricted: bool,
}

pub(super) fn cron_error(expression: &str, detail: &str) -> AppError {
    AppError::new(format!(
        "Planning invalide : « {expression} » ({detail}). Format attendu : cinq champs « minute heure jour mois jour-de-semaine », par exemple « 0 8 * * 1-5 » (8 h, du lundi au vendredi)."
    ))
}

/// Un champ : `*`, `n`, `a-b`, `*/pas`, `a-b/pas`, `a/pas`, et leurs listes séparées par des virgules.
pub(super) fn cron_field(text: &str, min: u32, max: u32, expression: &str, name: &str) -> AppResult<(u64, bool)> {
    let mut bits = 0u64;
    let restricted = text != "*";
    let number = |value: &str| -> AppResult<u32> {
        value
            .parse::<u32>()
            .ok()
            .filter(|value| (min..=max).contains(value))
            .ok_or_else(|| cron_error(expression, &crate::kernel::i18n::fr(format!("{name} « {value} » hors de {min} à {max}"))))
    };
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => {
                let step = step.parse::<u32>().ok().filter(|step| *step > 0);
                (range, step.ok_or_else(|| cron_error(expression, &crate::kernel::i18n::fr(format!("pas invalide pour {name}"))))?)
            }
            None => (part, 1),
        };
        let (start, end) = if range == "*" {
            (min, max)
        } else if let Some((start, end)) = range.split_once('-') {
            (number(start)?, number(end)?)
        } else {
            let start = number(range)?;
            // « 5/15 » : de 5 jusqu’au bout, de 15 en 15.
            (start, if part.contains('/') { max } else { start })
        };
        if start > end {
            return Err(cron_error(expression, &crate::kernel::i18n::fr(format!("plage inversée pour {name}"))));
        }
        let mut value = start;
        while value <= end {
            bits |= 1 << value;
            value += step;
        }
    }
    Ok((bits, restricted))
}

impl Cron {
    pub fn parse(expression: &str) -> AppResult<Self> {
        let trimmed = expression.trim();
        let expanded = match trimmed {
            "@hourly" => "0 * * * *",
            "@daily" | "@midnight" => "0 0 * * *",
            "@weekly" => "0 0 * * 0",
            "@monthly" => "0 0 1 * *",
            "@yearly" | "@annually" => "0 0 1 1 *",
            other => other,
        };
        let fields: Vec<&str> = expanded.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(cron_error(expression, &crate::kernel::i18n::fr(format!("{} champs au lieu de 5", fields.len()))));
        }
        let (minutes, _) = cron_field(fields[0], 0, 59, expression, crate::kernel::i18n::fr("la minute"))?;
        let (hours, _) = cron_field(fields[1], 0, 23, expression, crate::kernel::i18n::fr("l’heure"))?;
        let (days, days_restricted) = cron_field(fields[2], 1, 31, expression, crate::kernel::i18n::fr("le jour du mois"))?;
        let (months, _) = cron_field(fields[3], 1, 12, expression, crate::kernel::i18n::fr("le mois"))?;
        // 0 et 7 valent tous deux dimanche.
        let (weekdays, weekdays_restricted) = cron_field(fields[4], 0, 7, expression, crate::kernel::i18n::fr("le jour de la semaine"))?;
        let weekdays = (weekdays | (weekdays >> 7)) & 0x7f;
        Ok(Self {
            minutes,
            hours: hours as u32,
            days: days as u32,
            months: months as u16,
            weekdays: weekdays as u8,
            days_restricted,
            weekdays_restricted,
        })
    }

    pub(super) fn day_matches(&self, at: NaiveDateTime) -> bool {
        use chrono::Datelike;
        let day = self.days & (1 << at.day()) != 0;
        let weekday = self.weekdays & (1 << at.weekday().num_days_from_sunday()) != 0;
        match (self.days_restricted, self.weekdays_restricted) {
            (true, true) => day || weekday,
            _ => day && weekday,
        }
    }

    /// La minute `at` (heure locale) est-elle prévue par le planning ?
    pub fn matches(&self, at: NaiveDateTime) -> bool {
        use chrono::Datelike;
        self.minutes & (1 << at.minute()) != 0
            && self.hours & (1 << at.hour()) != 0
            && self.months & (1 << at.month()) != 0
            && self.day_matches(at)
    }

    /// Première minute prévue strictement après `after`, dans les quatre ans qui suivent.
    pub fn next_after(&self, after: NaiveDateTime) -> Option<NaiveDateTime> {
        let mut at = minute_of(after) + chrono::Duration::minutes(1);
        let limit = at + chrono::Duration::days(366 * 4);
        while at < limit {
            use chrono::Datelike;
            if self.months & (1 << at.month()) == 0 || !self.day_matches(at) {
                // Jour exclu : on passe au lendemain, à minuit.
                at = at.date().succ_opt()?.and_hms_opt(0, 0, 0)?;
                continue;
            }
            if self.hours & (1 << at.hour()) == 0 {
                at = at.date().and_hms_opt(at.hour(), 0, 0)? + chrono::Duration::hours(1);
                continue;
            }
            if self.minutes & (1 << at.minute()) != 0 {
                return Some(at);
            }
            at += chrono::Duration::minutes(1);
        }
        None
    }
}

/// La minute qui contient `at`.
pub(super) fn minute_of(at: NaiveDateTime) -> NaiveDateTime {
    at.with_second(0).and_then(|at| at.with_nanosecond(0)).unwrap_or(at)
}

pub(super) fn to_local(iso: &str) -> Option<NaiveDateTime> {
    DateTime::parse_from_rfc3339(iso).ok().map(|date| date.with_timezone(&Local).naive_local())
}

/// Réveil de la boucle du planning : un passage part au plus 15 secondes après sa minute.
pub(super) const WAKE_EVERY: Duration = Duration::from_secs(15);
