//! La fenêtre Agent détachée et les commandes de fenêtre qui la concernent.

use std::sync::Arc;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::kernel::error::AppError;
use crate::kernel::state::AppState;

pub const LABEL: &str = "page-agents";

/// La fenêtre ne s’est pas ouverte : ce que le système en dit.
pub(in crate::agents) struct NotOpened(pub String);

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
    let window = builder.build().map_err(|error| NotOpened(error.to_string()))?;
    crate::platform::webview::harden(&window);
    Ok(())
}

/// Ramène la fenêtre principale au premier plan : une conversation y est ouverte depuis une fenêtre de page.
#[tauri::command]
pub async fn alfred_show_main_window(app: AppHandle) {
    crate::agents::window::show_main(&app.state::<Arc<AppState>>());
}
