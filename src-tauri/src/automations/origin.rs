//! Ce qui a lancé un passage, tel qu’il se lit.

use chrono::{NaiveDate, NaiveDateTime, Timelike};

/// Ce qui a lancé un passage.
#[derive(Debug, Clone)]
pub enum Origin {
    Cron,
    Http,
    /// Le demandeur : `module/fonction` ou `module/page`.
    Script(String),
    /// L’état partagé qui a changé : « module/etat ».
    State(String),
    /// Le passage d’avant vient de finir.
    Continuous,
    /// L’heure dite d’un « une fois ».
    Once,
    /// Un rendez-vous de la source d’agenda.
    Calendar,
    /// Une heure de planning passée pendant la veille (A-40). `missed` : à l’heure locale.
    CatchUp { missed: NaiveDateTime, today: NaiveDate },
    Manual,
}

impl Origin {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Cron => crate::kernel::i18n::fr("planning").into(),
            Self::Http => crate::kernel::i18n::fr("appel HTTP").into(),
            Self::Script(by) => crate::kernel::i18n::fr(format!("script {by}")),
            Self::State(name) => crate::kernel::i18n::fr(format!("état {name}")),
            Self::Continuous => crate::kernel::i18n::fr("en continu").into(),
            Self::Once => crate::kernel::i18n::fr("heure dite").into(),
            Self::Calendar => crate::kernel::i18n::fr("agenda").into(),
            Self::CatchUp { missed, today } => catch_up_label(*missed, *today),
            Self::Manual => crate::kernel::i18n::fr("exécution manuelle").into(),
        }
    }
}

/// Le déclencheur d’un rattrapage, tel qu’il se lit : « rattrapage de 7 h 30 », avec le jour s’il n’est pas d’aujourd’hui.
pub(super) fn catch_up_label(missed: NaiveDateTime, today: NaiveDate) -> String {
    use chrono::Datelike;
    let (hour, minute) = (missed.hour(), format!("{:02}", missed.minute()));
    if missed.date() == today {
        crate::kernel::i18n::fr(format!("rattrapage de {hour} h {minute}"))
    } else {
        let (day, month) = (format!("{:02}", missed.day()), format!("{:02}", missed.month()));
        crate::kernel::i18n::fr(format!("rattrapage du {day}/{month} à {hour} h {minute}"))
    }
}
