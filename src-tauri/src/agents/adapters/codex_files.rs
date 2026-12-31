//! Ce que Codex a sur le disque et dans son environnement, lu seulement.

use std::path::PathBuf;

/// Dossier des réglages de Codex : `CODEX_HOME`, sinon `.codex` dans le dossier personnel.
pub(in crate::agents) fn codex_home(home: Option<PathBuf>) -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| home.map(|home| home.join(".codex")))
}

/// `config.toml` de l’utilisateur ; `None` : absent ou illisible.
pub(in crate::agents) fn user_config() -> Option<toml::Value> {
    let home = codex_home(crate::kernel::layout::home_dir())?;
    toml::from_str(&std::fs::read_to_string(home.join("config.toml")).ok()?).ok()
}
