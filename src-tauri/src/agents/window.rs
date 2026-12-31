//! Fenêtre Agent détachée : la page Agent seule, dans une deuxième fenêtre (`src/features/agent/agentsWindow.ts`).
//! Son libellé commence par celui des fenêtres de page : elle a leurs droits, et se ferme avec la fenêtre principale
//! ou au changement d’espace, comme elles.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::kernel::error::AppError;

pub const LABEL: &str = "page-agents";

/// Ouvre la fenêtre Agent détachée, ou la ramène au premier plan.
#[tauri::command]
pub async fn alfred_open_agents_window(app: AppHandle) -> Result<(), AppError> {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        let _ = window.set_focus();
        return Ok(());
    }
    let mut builder = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Agent — Alfred")
        .inner_size(1000.0, 760.0)
        .min_inner_size(480.0, 360.0)
        // Elle peut exécuter un script du cœur même cachée.
        .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
        // La coquille lit son rôle au démarrage, avant tout script de l’application.
        .initialization_script("window.__ALFRED_AGENTS_WINDOW__ = true;");
    builder = crate::platform::webview::like_main(&app, builder);
    let window = builder.build().map_err(|error| AppError::new(format!("La fenêtre Agent n’a pas pu s’ouvrir : {error}")))?;
    crate::platform::webview::harden(&window);
    Ok(())
}

/// Ramène la fenêtre principale au premier plan : une conversation y est ouverte depuis une fenêtre de page.
#[tauri::command]
pub async fn alfred_show_main_window(app: AppHandle) {
    app.state::<std::sync::Arc<crate::kernel::state::AppState>>().port::<dyn crate::kernel::contracts::app::MainWindow>().open(crate::kernel::contracts::app::Reason::DetachedWindow);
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
