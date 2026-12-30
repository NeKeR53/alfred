//! Notifications du système pour `shell.notify`. Tant qu’une fenêtre d’Alfred est au premier plan, la notification
//! reste dans Alfred (surimpression et centre de notifications) : l’utilisateur la voit déjà. Quand Alfred est en
//! arrière-plan, elle part aussi au centre de notifications du système, après la permission de celui-ci.

use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_notification::{NotificationExt, PermissionState};

use crate::kernel::error::{AppError, AppResult};
use crate::platform::system_notifications::clip;

/// Envoie la notification au système si aucune fenêtre d’Alfred n’a le focus ; dit si elle est partie.
#[tauri::command]
pub async fn alfred_notify_system(app: AppHandle, title: String, body: Option<String>) -> Result<bool, AppError> {
    // « Silence pendant une heure » (AP-175) : la notification reste dans Alfred.
    if any_window_focused(&app) || crate::desk::silence::active() {
        return Ok(false);
    }
    show(&app, &title, body.as_deref())
}

fn any_window_focused<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.webview_windows().values().any(|window| window.is_focused().unwrap_or(false))
}

fn show<R: Runtime>(app: &AppHandle<R>, title: &str, body: Option<&str>) -> AppResult<bool> {
    let notifications = app.notification();
    let failed = |error: tauri_plugin_notification::Error| {
        AppError::new(format!("La notification du système n’a pas pu partir : {error}"))
    };
    let mut permission = notifications.permission_state().map_err(failed)?;
    if matches!(permission, PermissionState::Prompt | PermissionState::PromptWithRationale) {
        permission = notifications.request_permission().map_err(failed)?;
    }
    if permission != PermissionState::Granted {
        // Refusée dans les réglages du système : la notification reste dans Alfred.
        return Ok(false);
    }
    // Le système ne met rien en forme : les signes partent (AP-183).
    let (title, body) = (crate::kernel::inline_text::plain(title), body.map(crate::kernel::inline_text::plain));
    let title = clip(&title, 120);
    let mut builder = notifications.builder().title(if title.is_empty() { "Alfred" } else { &title });
    if let Some(body) = body.as_deref().filter(|body| !body.trim().is_empty()) {
        builder = builder.body(clip(body, 400));
    }
    builder.show().map_err(failed)?;
    Ok(true)
}
