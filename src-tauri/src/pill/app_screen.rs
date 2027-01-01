//! L’application que la pastille habite, posée au démarrage.

use std::sync::OnceLock;

use super::adapters::screen::Screen;

pub(super) static APP: OnceLock<Screen> = OnceLock::new();
