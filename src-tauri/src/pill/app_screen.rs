//! L’application que la pastille habite, posée au démarrage.

use std::sync::OnceLock;

use super::Screen;

pub(super) static APP: OnceLock<Screen> = OnceLock::new();
