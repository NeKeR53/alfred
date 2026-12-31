//! Fenêtre Agent détachée : la page Agent seule, dans une deuxième fenêtre (`src/features/agent/agentsWindow.ts`).
//! Son libellé commence par celui des fenêtres de page : elle a leurs droits, et se ferme avec la fenêtre principale
//! ou au changement d’espace, comme elles.

use super::adapters::agents_window::NotOpened;
use crate::kernel::contracts::app::{MainWindow, Reason};
use crate::kernel::error::AppError;
use crate::kernel::state::AppState;

pub use super::adapters::agents_window::*;

impl From<NotOpened> for AppError {
    fn from(NotOpened(error): NotOpened) -> Self {
        AppError::new(format!("La fenêtre Agent n’a pas pu s’ouvrir : {error}"))
    }
}

/// Ramène la fenêtre principale au premier plan.
pub(super) fn show_main(state: &AppState) {
    state.port::<dyn MainWindow>().open(Reason::DetachedWindow);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_agents_window_is_a_page_window_without_clashing_with_one() {
        assert!(super::LABEL.starts_with(crate::entry::page_windows::PREFIX));
        // Une page a toujours un module et un nom : son libellé a deux parties après le préfixe.
        assert_ne!(crate::entry::page_windows::label_for("agents/conversations"), super::LABEL);
    }
}
