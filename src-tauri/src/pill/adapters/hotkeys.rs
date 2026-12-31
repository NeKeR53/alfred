//! Les raccourcis globaux, pris au système par le plugin `global-shortcut`. Une erreur est celle du plugin.

use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use super::screen::Screen;

/// Des touches que le système sait prendre.
#[derive(Debug, Clone, Copy)]
pub(in crate::pill) struct Hotkey(Shortcut);

impl Hotkey {
    /// Le même numéro qu’à l’appui, donné par le plugin.
    pub fn id(self) -> u32 {
        self.0.id()
    }
}

pub(in crate::pill) fn parse(keys: &str) -> Result<Hotkey, String> {
    keys.parse::<Shortcut>().map(Hotkey).map_err(|error| error.to_string())
}

pub(in crate::pill) fn register(screen: &Screen, keys: Hotkey) -> Result<(), String> {
    screen.0.global_shortcut().register(keys.0).map_err(|error| error.to_string())
}

pub(in crate::pill) fn unregister(screen: &Screen, keys: Hotkey) {
    let _ = screen.0.global_shortcut().unregister(keys.0);
}
