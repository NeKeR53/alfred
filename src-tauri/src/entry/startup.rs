//! Ce qu’Alfred dit quand il s’ouvre mal. Une erreur rendue à Tauri pendant l’ouverture ferme Alfred sans un mot.

use std::sync::Arc;

use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::kernel::error::AppError;
use crate::kernel::i18n::{tr, translate};
use crate::kernel::state::AppState;

/// Posé quand Alfred est ouvert en entier : base, serveur local et tâches de fond (`lib.rs`, `open`).
pub struct Opened;

/// L’état d’Alfred, une fois ouvert en entier. Au démarrage, la fenêtre peut parler avant (`meetings::scrub`) : sa
/// commande attend, au lieu d’échouer. La base ouverte ne suffit pas : `app.info` donne le port du serveur, et son
/// échec montrait l’accueil à la place de l’espace.
pub async fn state<R: Runtime>(app: &AppHandle<R>) -> Arc<AppState> {
    loop {
        if let Some(state) = app.try_state::<Opened>().and_then(|_| app.try_state::<Arc<AppState>>()) {
            return state.inner().clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Alfred ne peut pas s’ouvrir (disque plein, dossier sans droits) : il dit pourquoi, puis se ferme proprement.
/// Appelée sur le fil principal : la boîte de dialogue du système attend.
pub fn give_up(app: &AppHandle, error: &AppError) -> ! {
    log::error!("Alfred n’a pas pu s’ouvrir : {error}");
    for (_, window) in app.webview_windows() {
        let _ = window.hide();
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Alfred")
        .set_description(format!("{}\n\n{}", tr("Alfred n’a pas pu s’ouvrir."), translate(&error.message)))
        .show();
    std::process::exit(1)
}

/// La base du poste était abîmée : sa dernière copie, ou une base neuve, l’a remplacée ; l’ancienne est gardée.
/// L’ouverture n’attend pas.
pub fn tell_damaged_database(app: &AppHandle, state: &Arc<AppState>) {
    let Some(damaged) = &state.damaged_db else { return };
    let text = match damaged.restored {
        Some(at) => translate(&crate::kernel::i18n::fr(format!(
            "La base d’Alfred sur cet ordinateur (réglages, accords, conversations) était abîmée et ne s’ouvrait plus. Alfred a repris sa copie du {}. Votre espace de travail n’est pas touché. L’ancienne base est gardée ici :",
            at.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M")
        ))),
        None => tr("La base d’Alfred sur cet ordinateur (réglages, accords, conversations) était abîmée et ne s’ouvrait plus. Alfred repart d’une base neuve. Votre espace de travail n’est pas touché. L’ancienne base est gardée ici :"),
    };
    app.dialog()
        .message(format!("{text}\n\n{}", damaged.kept.display()))
        .title("Alfred")
        .kind(MessageDialogKind::Warning)
        .show(|_| ());
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Une commande partie entre la base et le serveur local échouait, et l’accueil remplaçait l’espace.
    #[tokio::test]
    async fn an_early_command_waits_until_alfred_is_fully_open() {
        let dir = tempfile::tempdir().unwrap();
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let command = tokio::spawn(async move { state(&handle).await });

        app.manage(AppState::new(dir.path()).unwrap());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!command.is_finished(), "la base seule ne suffit pas");

        app.manage(Opened);
        tokio::time::timeout(Duration::from_secs(5), command).await.unwrap().unwrap();
    }
}
