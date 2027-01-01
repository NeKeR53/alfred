//! Les réglages de la voix tels qu’ils sont rangés, et son dossier.

use super::VoiceConfig;
use crate::kernel::app_db;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;

/// Réglage de l’application qui garde la configuration vocale.
pub(super) const SETTING: &str = "voice";

#[track_caller]

pub(super) fn lock_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, crate::kernel::Base>> {
    state
        .app_db()
}

/// Dossier des fichiers de la voix : environnement Python de Qwen, échantillon.
pub(super) fn voice_dir(state: &AppState) -> std::path::PathBuf {
    state.data_dir.join("voice")
}

/// Range les réglages de la voix tels quels (sans relancer le moteur).
pub fn save_config(state: &AppState, config: &VoiceConfig) -> AppResult<()> {
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)
}

/// Les réglages tels qu’ils sont rangés.
pub(super) fn stored_config(state: &AppState) -> AppResult<VoiceConfig> {
    Ok(app_db::get_typed(&*lock_db(state)?, SETTING)?.unwrap_or_default())
}
