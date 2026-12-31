//! La barre des menus du Mac (`mac_bar.m`).

use std::ffi::c_void;
use std::time::Duration;


use super::screen::Screen;
use super::window::PillWindow;
use crate::pill::stage::{Asked, Bar, Buttons, Glance, Rect, Side};

#[repr(C)]
#[derive(Default)]
struct AlfredBar {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    bar: f64,
    icon: f64,
    free: f64,
}

unsafe extern "C" {
    fn alfred_read_bar(item: *mut c_void, out: *mut AlfredBar) -> bool;
    fn alfred_hover_panel(window: *mut c_void, over: bool);
    fn alfred_place_window(window: *mut c_void, x: f64, y: f64, width: f64, height: f64, shown: bool);
    fn alfred_pointer(x: *mut f64, y: *mut f64) -> bool;
    fn alfred_idle() -> f64;
    fn alfred_away() -> bool;
    fn alfred_bar_hides_itself() -> bool;
}

/// `_fresh` : rien n’est gardé d’une lecture à l’autre.
pub fn read(screen: &Screen, _fresh: bool, _asked: Asked) -> Option<Bar> {
    let found = super::tray::with_status_item(screen, |item| {
        let mut found = AlfredBar::default();
        // SAFETY : sur le fil principal ; `item` est l’icône vivante ou nul, `found` a la forme attendue.
        unsafe { alfred_read_bar(item, &mut found) }.then_some(found)
    })?;
    Some(Bar {
        screen: Rect { x: found.x, y: found.y, width: found.width, height: found.height },
        scale: 1.0,
        side: Side::Top,
        thickness: found.bar,
        icon: (found.icon > -1e8).then_some(found.icon),
        free: found.free,
        refused: false,
        home: None,
    })
}

/// La barre des menus est cachée : une application est en plein écran. Si l’utilisateur la masque toujours, elle ne dit
/// rien : aucune nouvelle n’attend alors un plein écran sans fin.
#[cfg_attr(test, allow(dead_code))]
pub fn full_screen(screen: &Screen) -> bool {
    // SAFETY : lecture d’un réglage du système, de n’importe quel fil.
    let hides_itself = unsafe { alfred_bar_hides_itself() };
    !hides_itself && read(screen, false, Asked { home: None, icon: || None }).is_some_and(|bar| bar.thickness <= 0.0)
}

/// Depuis quand ni souris ni clavier n’ont bougé.
pub fn idle() -> Duration {
    // SAFETY : lecture sans effet, de n’importe quel fil.
    Duration::try_from_secs_f64(unsafe { alfred_idle() }).unwrap_or_default()
}

/// Session verrouillée ou écran éteint.
#[cfg_attr(test, allow(dead_code))]
pub fn away() -> bool {
    // SAFETY : lecture sans effet, de n’importe quel fil.
    unsafe { alfred_away() }
}

/// Pose et montre la fenêtre ; `None` : la cache.
pub fn place(window: &PillWindow, frame: Option<Rect>) {
    let placed = window.0.clone();
    let _ = window.0.run_on_main_thread(move || {
        let Ok(handle) = placed.ns_window() else { return };
        let at = frame.unwrap_or_default();
        if !handle.is_null() {
            // SAFETY : fenêtre AppKit vivante (tenue par `placed`), sur le fil principal.
            unsafe { alfred_place_window(handle, at.x, at.y, at.width, at.height, frame.is_some()) };
        }
    });
}

/// Le pointeur, et s’il tient un bouton.
pub fn pointer() -> ((f64, f64), bool) {
    let (mut x, mut y) = (0.0, 0.0);
    // SAFETY : ces lectures d’AppKit se font de n’importe quel fil.
    let pressed = unsafe { alfred_pointer(&mut x, &mut y) };
    ((x, y), pressed)
}

/// La souris arrive sur ce que la pastille montre, ou le quitte : WebKit doit suivre le survol sans le clavier.
pub fn hover(window: &PillWindow, over: bool) {
    let held = window.0.clone();
    let _ = window.0.run_on_main_thread(move || {
        if let Ok(handle) = held.ns_window() {
            if !handle.is_null() {
                // SAFETY : fenêtre AppKit vivante (tenue par `held`), sur le fil principal.
                unsafe { alfred_hover_panel(handle, over) };
            }
        }
    });
}

/// Le niveau du panneau suffit : il est au-dessus de la barre des menus.
pub fn keep_in_front(_window: &PillWindow) {}

/// Sur le Mac, la pastille est au centre de son icône, à côté des notifications : elle n’attend pas.
pub fn noticed() -> bool {
    false
}

/// La barre des menus n’a pas de place à lui : Alfred y vit par son icône (AP-126).
pub fn glance() -> Option<Glance> {
    None
}

pub fn buttons() -> Buttons {
    Err(String::new())
}
