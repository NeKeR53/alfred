//! Ce qu’Alfred dit quand il s’ouvre mal. Une erreur rendue à Tauri pendant l’ouverture ferme Alfred sans un mot.

use std::sync::Arc;

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::error::AppError;
use crate::i18n::{tr, translate};
use crate::state::AppState;

/// L’état d’Alfred. Au démarrage, la fenêtre peut parler avant que la base soit ouverte (`meetings::scrub`) : sa commande
/// attend, au lieu d’échouer.
pub async fn state(app: &AppHandle) -> Arc<AppState> {
    loop {
        if let Some(state) = app.try_state::<Arc<AppState>>() {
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
        Some(at) => translate(&crate::i18n::fr(format!(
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
