//! Le fond de la grande vue, dessiné par le système. Sa hauteur est dite par `veil.rs`.

use tauri::Manager;

use super::screen::Screen;
use crate::pill::panels::OVERLAY;
use crate::pill::veil::Veil;

pub(in crate::pill) fn let_through(screen: &Screen, through: bool) {
    let Some(window) = screen.0.get_webview_window(OVERLAY) else { return };
    if let Err(error) = window.set_ignore_cursor_events(through) {
        log::warn!("Clics de la grande vue inchangés : {error}");
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn alfred_veil(window: *mut std::ffi::c_void, blur: std::ffi::c_int, alpha: f64, white: f64);
    fn alfred_reduces_transparency() -> bool;
}

#[cfg(target_os = "macos")]
pub(in crate::pill) fn plain() -> bool {
    unsafe { alfred_reduces_transparency() }
}

#[cfg(target_os = "macos")]
pub(in crate::pill) fn paint(screen: &Screen, veil: Veil) {
    let Some(window) = screen.0.get_webview_window(OVERLAY) else { return };
    let held = window.clone();
    let _ = window.run_on_main_thread(move || {
        if let Some(handle) = held.ns_window().ok().filter(|handle| !handle.is_null()) {
            unsafe { alfred_veil(handle, veil.blur.round() as i32, veil.alpha.into(), veil.white.into()) };
        }
    });
}

#[cfg(windows)]
pub(in crate::pill) fn plain() -> bool {
    super::veil_windows::plain()
}

#[cfg(windows)]
pub(in crate::pill) fn paint(screen: &Screen, veil: Veil) {
    let Some(window) = screen.0.get_webview_window(OVERLAY) else { return };
    if let Ok(handle) = window.hwnd() {
        super::veil_windows::paint(handle.0 as _, veil);
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(in crate::pill) fn plain() -> bool {
    true
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(in crate::pill) fn paint(_screen: &Screen, _veil: Veil) {}
