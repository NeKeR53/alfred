//! Ce que la fenêtre de la pastille a à montrer, et si elle reste à l’écran.








use super::{home_life, pill};

/// La pastille a-t-elle encore quelque chose à montrer ?
pub(super) fn wants_window() -> bool {
    pill().windows().0
}

pub(super) fn wants_overlay() -> bool {
    pill().windows().1
}

/// La fenêtre reste à l’écran : elle a quelque chose à montrer, ou Alfred vit dans la barre (AP-126).
pub(super) fn stays() -> bool {
    wants_window() || home_life::spot().is_some()
}
