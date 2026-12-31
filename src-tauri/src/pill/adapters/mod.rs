//! La technique du domaine `pill` : base, disque, réseau, programmes. Aucune décision (`docs/domaines.md`).

#[cfg_attr(target_os = "macos", path = "bar_mac.rs")]
#[cfg_attr(windows, path = "bar_windows.rs")]
#[cfg_attr(not(any(target_os = "macos", windows)), path = "bar_other.rs")]
pub(in crate::pill) mod bar;
pub(in crate::pill) mod clipboard;
pub(in crate::pill) mod contents_store;
pub(in crate::pill) mod hotkeys;
pub(in crate::pill) mod journal;
pub(in crate::pill) mod launch_store;
pub(in crate::pill) mod links;
#[cfg(windows)]
pub(in crate::pill) mod promotion;
pub(in crate::pill) mod screen;
pub(in crate::pill) mod shown_files;
pub(in crate::pill) mod tasks;
pub(in crate::pill) mod tray;
pub(in crate::pill) mod veil;
#[cfg(windows)]
pub(in crate::pill) mod veil_windows;
pub(in crate::pill) mod view_protocol;
pub(in crate::pill) mod window;
