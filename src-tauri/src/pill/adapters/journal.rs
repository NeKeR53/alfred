//! Ce que la pastille écrit au journal du poste.

use crate::platform::journal_local;

pub(in crate::pill) fn view_failed(cause: &'static str, place: &str) {
    journal_local::view_failed(cause, place);
}

pub(in crate::pill) fn bar_place(line: &str) {
    journal_local::bar_place(line);
}
