//! Le réveil de la boucle qui calcule les vecteurs en attente (`module_semantic.rs`).

use std::sync::OnceLock;

pub(super) fn wake() -> &'static tokio::sync::Notify {
    static WAKE: OnceLock<tokio::sync::Notify> = OnceLock::new();
    WAKE.get_or_init(tokio::sync::Notify::new)
}

pub fn kick() {
    wake().notify_one();
}
