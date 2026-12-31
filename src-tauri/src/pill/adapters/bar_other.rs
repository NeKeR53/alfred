//! Ni Mac ni Windows : aucune barre à lire.

use std::time::Duration;

use super::screen::Screen;
use super::window::PillWindow;
use crate::pill::stage::{Asked, Bar, Buttons, Glance, Rect};

pub fn read(_screen: &Screen, _fresh: bool, _asked: Asked) -> Option<Bar> {
    None
}
pub fn place(_window: &PillWindow, _frame: Option<Rect>) {}
pub fn pointer() -> ((f64, f64), bool) {
    ((0.0, 0.0), false)
}
pub fn keep_in_front(_window: &PillWindow) {}
pub fn hover(_window: &PillWindow, _over: bool) {}
pub fn glance() -> Option<Glance> {
    None
}
pub fn buttons() -> Buttons {
    Err(String::new())
}
pub fn idle() -> Duration {
    Duration::ZERO
}
pub fn noticed() -> bool {
    false
}
#[cfg_attr(test, allow(dead_code))]
pub fn full_screen(_screen: &Screen) -> bool {
    false
}
#[cfg_attr(test, allow(dead_code))]
pub fn away() -> bool {
    false
}
