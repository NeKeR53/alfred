//! Le moteur vocal unique de l’application, et qui tient son micro.

use std::sync::{Arc, Mutex as StdMutex, OnceLock};

use tokio::sync::Mutex;

use super::api::{Gathering, PILL_OWNER};
use super::engine::VoiceEngine;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;

/// Propriétaire du micro pendant un enregistrement de voix.
pub(super) const LIBRARY_OWNER: &str = "voice-library";

#[derive(Default)]
pub(super) struct Voice {
    /// Moteur construit à la première utilisation, refait quand les réglages changent.
    pub(super) engine: Mutex<Option<Arc<VoiceEngine>>>,
    /// Qui écoute : `agent`, ou la clé d’accord de la page (`page:module/page`).
    owner: StdMutex<Option<String>>,
}

pub(super) fn voice() -> &'static Voice {
    static VOICE: OnceLock<Voice> = OnceLock::new();
    VOICE.get_or_init(Voice::default)
}

pub(super) fn owner() -> Option<String> {
    voice()
        .owner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Qui tient le micro d’Alfred. Pendant une réunion, ce que l’utilisateur lui dit ne va pas dans la transcription.
pub(super) fn set_owner(state: &AppState, value: Option<String>) {
    let mut slot = voice().owner.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    state.port::<dyn Gathering>().dictation(value.is_some());
    *slot = value;
}

/// Prend le micro pour `who`, sauf s’il vient d’être pris : une autre écoute a pu s’ouvrir pendant la construction du
/// moteur.
pub(super) fn claim(state: &AppState, who: &str) -> AppResult<()> {
    let mut slot = voice()
        .owner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match slot.as_deref() {
        Some(current) if current != who => {
            Err(AppError::new(format!(
                "Le micro est déjà utilisé par {}.",
                describe(current)
            )))
        }
        _ => {
            state.port::<dyn Gathering>().dictation(true);
            *slot = Some(who.to_string());
            Ok(())
        }
    }
}

pub(super) fn describe(owner: &str) -> String {
    match owner.strip_prefix("page:") {
        Some(page) => crate::kernel::i18n::fr(format!("la page {page}")),
        None if owner == PILL_OWNER => crate::kernel::i18n::fr("la pastille").into(),
        None if owner == LIBRARY_OWNER => crate::kernel::i18n::fr("les Réglages de la voix").into(),
        None => crate::kernel::i18n::fr("la page Agent").into(),
    }
}

#[cfg(test)]
mod tests {
    /// Qui prend ou rend le micro le dit à la réunion en cours : `claim` le prend, `set_owner` le rend. `reset`
    /// l’oubliait : changer un réglage de voix pendant une dictée laissait l’utilisateur muet dans l’enregistrement.
    #[test]
    fn whoever_frees_the_microphone_tells_the_meeting() {
        let code = include_str!("holder.rs").split("#[cfg(test)]\nmod tests").next().unwrap();
        let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(code.matches("voice().owner.lock()").count(), 3, "`owner` lit, `set_owner` et `claim` écrivent : personne d’autre");
        assert_eq!(code.matches(".dictation(").count(), 2, "chaque écriture le dit à la réunion");
    }
}
