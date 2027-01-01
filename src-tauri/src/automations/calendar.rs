//! Le déclencheur « Selon l’agenda » (A-38) : ce qu’il demande, et l’instant prévu d’un rendez-vous.

use chrono::Duration;
use chrono::{DateTime, Utc};
use crate::kernel::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use super::agenda_event::Event;

/// Retard toléré d’un départ prévu après la fin du rendez-vous, en heures.
pub(super) const AFTER_END_HOURS: i64 = 12;

/// Délai le plus long avant ou après un rendez-vous : 30 jours.
pub const MAX_OFFSET_MINUTES: i32 = 30 * 24 * 60;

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

    pub(super) fn matches(&self, event: &Event) -> bool {
        self.event.as_deref().is_none_or(|id| id == event.id)
            && self.title.as_deref().is_none_or(|word| event.title.to_lowercase().contains(&word.trim().to_lowercase()))
            && (!self.with_guests || event.guests)
            && (self.all_day || !event.all_day || self.event.is_some())
    }

    /// Instant prévu d’un rendez-vous.
    pub(super) fn planned(&self, event: &Event) -> DateTime<Utc> {
        let anchor = match self.anchor {
            Anchor::Start => event.start,
            Anchor::End => event.end,
        };
        anchor + Duration::minutes(i64::from(self.minutes))
    }

    /// Jusqu’à quand ce départ vaut encore : la fin du rendez-vous, ou 12 h pour un départ d’après la fin.
    pub(super) fn deadline(&self, planned: DateTime<Utc>, event: &Event) -> DateTime<Utc> {
        let base = if planned >= event.end { planned + Duration::hours(AFTER_END_HOURS) } else { event.end };
        match self.late_minutes {
            Some(late) => base.min(planned + Duration::minutes(i64::from(late))),
            None => base,
        }
    }
}
