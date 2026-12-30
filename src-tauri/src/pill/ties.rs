//! Les contrats que la pastille garde de l’enregistrement, pour le code qui n’a pas l’état sous la main.

use std::sync::{Arc, OnceLock};

use crate::ai::api::Decisions;
use crate::meetings::api::Voices;

static LAYA: OnceLock<Arc<dyn Decisions>> = OnceLock::new();
static VOICES: OnceLock<Arc<dyn Voices>> = OnceLock::new();

pub(super) fn keep(decisions: Arc<dyn Decisions>, voices: Arc<dyn Voices>) {
    let _ = LAYA.set(decisions);
    let _ = VOICES.set(voices);
}

pub(super) fn laya() -> &'static Arc<dyn Decisions> {
    #[cfg(test)]
    untied();
    LAYA.get().expect("contrat d’IA non donné à la pastille")
}

pub(super) fn voices() -> &'static Arc<dyn Voices> {
    #[cfg(test)]
    untied();
    VOICES.get().expect("contrat des voix non donné à la pastille")
}

/// Un essai sans état : les domaines s’enregistrent seuls.
#[cfg(test)]
fn untied() {
    if LAYA.get().is_none() || VOICES.get().is_none() {
        let ports = crate::ports::Ports::default();
        crate::ai::provide::register(&ports);
        crate::meetings::provide::register(&ports);
        keep(ports.get(), ports.get());
    }
}
