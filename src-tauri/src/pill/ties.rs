//! Les contrats que la pastille atteint sans avoir l’état sous la main.

use std::sync::{Arc, OnceLock};

use crate::ai::api::Decisions;
use crate::desk::api::Silence;
use crate::meetings::api::Voices;
use crate::voice::api::{Hush, Microphone, Silencing, Voices as Library};

static LAYA: OnceLock<Arc<dyn Decisions>> = OnceLock::new();
static VOICES: OnceLock<Arc<dyn Voices>> = OnceLock::new();

pub(super) fn keep(decisions: Arc<dyn Decisions>, voices: Arc<dyn Voices>) {
    let _ = LAYA.set(decisions);
    let _ = VOICES.set(voices);
}

pub(super) fn laya() -> &'static Arc<dyn Decisions> {
    #[cfg(test)]
    untied::keep_once();
    LAYA.get().expect("contrat d’IA non donné à la pastille")
}

pub(super) fn voices() -> &'static Arc<dyn Voices> {
    #[cfg(test)]
    untied::keep_once();
    VOICES.get().expect("contrat des voix non donné à la pastille")
}

/// Un contrat d’Alfred ouvert. La voix s’enregistre après la pastille : il se demande à chaque fois.
fn port<T: ?Sized + Send + Sync + 'static>() -> Option<Arc<T>> {
    #[cfg(test)]
    return Some(untied::ports().get());
    #[cfg(not(test))]
    crate::kernel::state::AppState::running().map(|state| state.port::<T>())
}

pub(super) fn speaking() -> bool {
    port::<dyn Silencing>().is_some_and(|voice| voice.speaking())
}

pub(super) fn muted() -> Option<Hush> {
    port::<dyn Silencing>().and_then(|voice| voice.muted())
}

pub(super) fn hush_now() {
    if let Some(voice) = port::<dyn Silencing>() {
        voice.hush_now();
    }
}

pub(super) async fn hush() {
    if let Some(voice) = port::<dyn Silencing>() {
        voice.hush().await;
    }
}

/// Coupe la voix d’Alfred.
pub(super) async fn stop_voice() {
    if let Some(voice) = port::<dyn Silencing>() {
        voice.stop().await;
    }
}

pub(super) async fn in_call() -> bool {
    match port::<dyn Microphone>() {
        Some(microphone) => microphone.in_call().await,
        None => false,
    }
}

pub(super) fn voice_failed(id: &str) -> bool {
    port::<dyn Library>().is_some_and(|voices| voices.failed(id))
}

/// Un silence est-il demandé (« chut pendant une heure ») ?
pub(super) fn silenced() -> bool {
    port::<dyn Silence>().is_some_and(|silence| silence.silenced())
}

pub(super) fn turn_phrase(conversation: &str, since: i64, reply: &str, question: Option<&str>, origin: crate::voice::api::Origin) -> Option<String> {
    port::<dyn crate::voice::api::Speech>()?.turn_phrase(conversation, since, reply, question, origin)
}

/// Un essai sans état : les domaines s’enregistrent seuls.
#[cfg(test)]
mod untied {
    use std::sync::OnceLock;

    use crate::kernel::ports::Ports;

    pub(super) fn ports() -> &'static Ports {
        static PORTS: OnceLock<Ports> = OnceLock::new();
        PORTS.get_or_init(|| {
            let ports = Ports::default();
            crate::ai::provide::register(&ports);
            crate::desk::provide::register(&ports);
            crate::meetings::provide::register(&ports);
            crate::voice::provide::register(&ports);
            ports
        })
    }

    pub(super) fn keep_once() {
        super::keep(ports().get(), ports().get());
    }
}
