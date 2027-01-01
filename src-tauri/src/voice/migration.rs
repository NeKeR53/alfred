//! La reprise de l’enregistrement d’avant la bibliothèque.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::adapters::disk;
use super::resample::read_wav;
use super::shelf::{file_of, free_name, locked, new_id, write_wav};
use super::stored::{save_config, stored_config};
use super::voice_sound::{process, RATE};
use super::{config, LibraryVoice, VoiceConfig};
use crate::kernel::error::AppError;
use crate::kernel::state::AppState;

/// Reprend l’enregistrement d’avant la bibliothèque, une fois : il devient « Ma voix », principale s’il servait. Son
/// fichier reste où il est ; absent ou illisible, rien ne change et rien n’est bloqué.
pub(super) fn migrate(state: &AppState, config: VoiceConfig) -> VoiceConfig {
    static UNREADABLE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
    let due = |config: &VoiceConfig| !config.library_migrated && (config.qwen_reference.is_some() || config.qwen_own_reference.is_some());
    if !due(&config) {
        return config;
    }
    let _guard = locked();
    // Un autre appel a pu le faire pendant l’attente.
    let Ok(mut config) = stored_config(state) else { return config };
    let Some(source) = config.qwen_reference.clone().or_else(|| config.qwen_own_reference.clone()).filter(|_| due(&config)) else {
        return config;
    };
    let source = config::expand_home(&source);
    let text = config.qwen_reference_text.trim().to_string();
    let mut unreadable = UNREADABLE.lock().unwrap_or_else(PoisonError::into_inner);
    let unreadable = unreadable.get_or_insert_default();
    if text.is_empty() || unreadable.contains(&source) {
        return config;
    }
    let id = new_id();
    let copied = read_wav(&source, RATE).map_err(AppError::new).and_then(|samples| {
        let kept = process(&samples);
        write_wav(&file_of(state, &id), &kept)?;
        Ok(kept.len() as f32 / RATE as f32)
    });
    let seconds = match copied {
        Ok(seconds) if seconds > 0.0 => seconds,
        other => {
            if let Err(error) = other {
                log::warn!("Voix d’avant non reprise : {}", error.message);
            }
            if disk::installed(&source) {
                unreadable.insert(source);
            }
            return config;
        }
    };
    let name = free_name(&config.voices, &crate::kernel::i18n::tr(crate::kernel::i18n::fr("Ma voix")), None);
    config.voices.push(LibraryVoice { id: id.clone(), name, text, seconds, created_at: crate::kernel::clock::now_millis() });
    if config.qwen_reference.is_some() {
        config.main_voice = Some(id);
    }
    config.library_migrated = true;
    if let Err(error) = save_config(state, &config) {
        log::warn!("Voix d’avant non enregistrée : {}", error.message);
    }
    config
}
