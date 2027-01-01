//! Quelle voix dit une phrase : la demandée, la principale, et celle qu’une phrase déjà dite garde (AP-169).

use std::sync::{Mutex, PoisonError};

use super::adapters::{disk, qwen_engine};
use super::api::{named, Wanted, ALFRED, USUAL};
use super::failed_voices::{failed, told_with};
use super::settings::{backend_in_use, load_config};
use super::shelf::file_of;
use super::voicing::{VoiceRef, Voicing};
use super::{config, speech_model, LibraryVoice};
use crate::kernel::state::AppState;

pub const COMPUTER: &str = "computer";

pub const KOKORO: &str = "kokoro";

pub fn wanted(state: &AppState, said: &str) -> Wanted {
    let said = said.trim();
    if said.is_empty() {
        return Wanted::default();
    }
    let Ok(config) = load_config(state) else { return Wanted::default() };
    let Some(id) = named(&config.voices, said) else {
        let names = names_line(&config.voices);
        let hint = if names.is_empty() {
            format!("Aucune voix « {said} » : la bibliothèque est vide (Réglages › Voix › Alfred parle). Alfred parle avec sa voix.")
        } else {
            format!("Aucune voix « {said} » : Alfred parle avec sa voix. Voix disponibles : {names}.")
        };
        return Wanted { id: None, name: None, hint: Some(hint) };
    };
    let backend = backend_in_use(state, &config);
    let main = config.main_voice.clone().filter(|_| backend == config::TTS_QWEN).unwrap_or_else(|| ALFRED.into());
    let found = config.voices.iter().find(|voice| voice.id == id);
    let name = (id != main).then(|| found.map_or_else(|| "Alfred".to_string(), |voice| voice.name.clone()));
    // Ce qui l’empêche de se dire : l’agent l’apprend tout de suite, une autre voix ne la remplace pas en silence.
    let hint = found.and_then(|voice| {
        let name = &voice.name;
        if !config.enabled || !config.read_replies {
            Some(format!("La voix d’Alfred est coupée (Réglages › Voix) : le récit avec « {name} » se lira sans être dit."))
        } else if speech_model::paths().is_none() || !qwen_engine::available() {
            Some(format!("La voix « {name} » ne peut pas servir : le modèle de la voix d’Alfred n’est pas téléchargé (Réglages › Voix › Alfred parle). La voix habituelle parlera. Dis-le à l’utilisateur."))
        } else if !disk::readable_sound(&file_of(state, &voice.id)) {
            Some(format!("La voix « {name} » ne peut pas servir : son enregistrement est absent ou illisible. Une autre voix parlera. Dis-le à l’utilisateur : il peut la refaire dans Réglages › Voix › Alfred parle."))
        } else if failed(&voice.id) {
            Some(format!("La voix « {name} » n’a pas pu servir la dernière fois : une autre voix a parlé. Dis-le à l’utilisateur : il peut la refaire dans Réglages › Voix › Alfred parle."))
        } else {
            None
        }
    });
    Wanted { id: Some(id), name, hint }
}

fn names_line(voices: &[LibraryVoice]) -> String {
    voices.iter().map(|voice| format!("« {} »", voice.name)).collect::<Vec<_>>().join(", ")
}

/// La ligne des consignes d’un agent : les voix qu’il peut prendre. Rien si la bibliothèque est vide.
pub fn session_line(state: &AppState) -> Option<String> {
    let config = load_config(state).ok()?;
    (!config.voices.is_empty()).then(|| {
        format!(
            "Voix : {}. « raconte avec ma voix » : `voice` avec ce nom, pour ce récit seulement.",
            names_line(&config.voices)
        )
    })
}

/// Comment dire une phrase : `wanted`, la voix demandée ; sinon la voix principale.
pub fn voicing(state: &AppState, wanted: Option<&str>) -> Voicing {
    let Ok(config) = load_config(state) else { return Voicing::Usual };
    let cloned = |id: &str| {
        let voice = config.voices.iter().find(|voice| voice.id == id)?;
        let reference = file_of(state, &voice.id);
        disk::installed(&reference).then(|| Voicing::Clone(VoiceRef { reference, text: voice.text.clone(), made: voice.created_at }))
    };
    let main = || {
        let qwen = config.main_voice.is_some() && backend_in_use(state, &config) == config::TTS_QWEN;
        config.main_voice.as_deref().filter(|_| qwen).and_then(&cloned).unwrap_or_default()
    };
    match wanted {
        Some(USUAL) => Voicing::Usual,
        Some(ALFRED) => Voicing::Alfred,
        Some(COMPUTER) => Voicing::Computer,
        Some(KOKORO) => Voicing::Kokoro,
        Some(id) => cloned(id).unwrap_or_else(|| {
            log::warn!("Voix demandée absente de la bibliothèque : la principale parle.");
            told_with(id, false);
            main()
        }),
        None => main(),
    }
}

/// Les phrases dites avec une voix demandée : la réécoute la garde. (conversation, phrase, voix).
static SPOKEN: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());

pub fn remember(conversation: &str, phrase: &str, voice: &str) {
    let mut spoken = SPOKEN.lock().unwrap_or_else(PoisonError::into_inner);
    spoken.retain(|(known, said, _)| !(known == conversation && said == phrase));
    spoken.push((conversation.into(), phrase.into(), voice.into()));
    if spoken.len() > 200 {
        spoken.remove(0);
    }
}

/// La voix de la phrase `text` de cette conversation (« Mails : … » la porte aussi).
pub fn remembered(conversation: &str, text: &str) -> Option<String> {
    let spoken = SPOKEN.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |said: &str| !said.is_empty() && text.strip_suffix(said).is_some_and(|before| before.is_empty() || before.ends_with(": "));
    spoken.iter().rev().find(|(known, said, _)| known == conversation && same(said)).map(|(.., voice)| voice.clone())
}
