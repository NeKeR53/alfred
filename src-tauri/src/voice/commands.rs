//! Les commandes de la voix : réglages, écoute, lecture et modèles, pour l’interface et les pages de l’espace.

use std::sync::Arc;

use serde_json::{json, Value};

use super::adapters::system_voice;
use super::api::Speaker;
use super::holder::{owner, set_owner, voice};
use super::listening::{listen_cancel, listen_start, listen_stop, DICTATION_BLOCKED};
use super::messages::voice_error;
use super::preload::preload;
use super::running::reset;
use super::settings::{backend_in_use, effective_config, load_config};
use super::speaking::{speak, stop_speaking};
use super::stored::{lock_db, SETTING};
use super::whisper::{download_whisper_level, remove_whisper_level, use_whisper_level, whisper_levels};
use super::{config, files, library, meeting_mic, reply, said, speech_model, VoiceConfig};
#[cfg(test)]
use super::fits_alfred_voice;
use crate::accounts::api::{Consents, Subject};
use crate::ai::api::{Capability, Engines, LocalModels};
use crate::kernel::app_db;
use crate::kernel::error::{arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Propriétaire de l’écoute ouverte depuis la page Agent.
const AGENT_OWNER: &str = "agent";

/// Active ou coupe la voix. Coupée, le moteur s’arrête et rend sa mémoire ; activée, il se recharge.
async fn set_enabled(state: &Arc<AppState>, enabled: bool) -> AppResult<Value> {
    let mut config = load_config(state)?;
    config.enabled = enabled;
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)?;
    reset(state).await;
    if enabled {
        preload(state.clone());
    }
    status(state)
}

/// Bloque ou permet la dictée et règle ce qui se lit, sans recharger le moteur. Bloquer la dictée ferme le micro
/// s’il est ouvert, sans rien transcrire.
async fn set_preferences(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let dictation: Option<bool> = crate::kernel::error::opt_arg(args, "dictation")?;
    let pause_send_ms: Option<u64> = crate::kernel::error::opt_arg(args, "pauseSendMs")?;
    let read_pill_typed: Option<bool> = crate::kernel::error::opt_arg(args, "readPillTyped")?;
    let mut config = load_config(state)?;
    if let Some(read_pill_typed) = read_pill_typed {
        config.read_pill_typed = read_pill_typed;
    }
    if let Some(pause) = pause_send_ms {
        config.pause_send_ms = pause.min(10_000);
    }
    if let Some(dictation) = dictation {
        config.dictation = dictation;
    }
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)?;
    if dictation == Some(false) && owner().is_some() {
        if let Some(engine) = voice().engine.lock().await.as_ref() {
            engine.cancel().await;
        }
        set_owner(state, None);
    }
    status(state)
}

/// État pour les Réglages et le bouton micro : la dictée est-elle réglée ?
fn status(state: &AppState) -> AppResult<Value> {
    let engines = state.port::<dyn Engines>();
    let config = effective_config(state)?;
    // Une dictée ou une voix par un service n’a pas de modèle local à installer.
    let remote_listen = engines.uses_service(state, Capability::Transcription);
    let remote_speak = engines.uses_service(state, Capability::Speech);
    let listen = config
        .check()
        .err()
        .filter(|_| !remote_listen)
        .map(|error| voice_error(error).message);
    let speak = config
        .check_speech()
        .err()
        .filter(|_| !remote_speak)
        .map(|error| voice_error(error).message);
    Ok(json!({
        "configured": config.configured() || remote_listen,
        "service": { "transcription": remote_listen, "speech": remote_speak },
        "listenError": listen,
        "speakError": speak,
        "listening": owner().is_some(),
        "readReplies": config.read_replies,
        "readPillTyped": config.read_pill_typed,
        "enabled": config.enabled,
        "dictation": config.dictation,
        "pauseSendMs": config.pause_send_ms,
        "qwenInstalled": config.qwen_talker.is_some(),
        "qwenDownload": speech_model::progress(),
    }))
}

/// Voix du système, pour les choisir dans les Réglages : `{ id, label, language }`.
async fn system_voices() -> AppResult<Value> {
    let listed = system_voice::installed()
        .await
        .map_err(|error| AppError::new(format!("Liste des voix indisponible : {error}")))?;
    Ok(voice_list(&listed))
}

#[cfg(target_os = "macos")]
fn voice_list(listed: &[u8]) -> Value {
    Value::Array(String::from_utf8_lossy(listed).lines().filter_map(parse_say_voice).collect())
}

/// Windows rend un objet seul quand il n’a qu’une voix.
#[cfg(windows)]
fn voice_list(listed: &[u8]) -> Value {
    let value: Value = serde_json::from_slice(listed).unwrap_or(Value::Array(vec![]));
    if value.is_object() {
        Value::Array(vec![value])
    } else {
        value
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn voice_list(_: &[u8]) -> Value {
    Value::Array(vec![])
}

/// Une ligne de `say -v '?'` : « Grandpa (Français (France)) fr_FR    # Bonjour… ».
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_say_voice(line: &str) -> Option<Value> {
    let (head, _) = line.split_once('#')?;
    let head = head.trim_end();
    let (name, language) = head.rsplit_once(char::is_whitespace)?;
    let name = name.trim();
    let valid = language.len() >= 5 && language.as_bytes()[2] == b'_';
    (valid && !name.is_empty())
        .then(|| json!({ "id": name, "label": name, "language": language.replace('_', "-") }))
}

/// Une page de l’espace : le micro demande l’accord de l’utilisateur, une fois.
async fn page_owner(state: &Arc<AppState>, args: &Value, microphone: bool) -> AppResult<String> {
    let subject: Subject = arg(args, "subject")?;
    if subject.kind == "function" {
        return Err(AppError::new(
            "Une fonction ne peut pas utiliser le micro : seule une page le peut.",
        ));
    }
    if microphone {
        // Dictée bloquée : refusée avant même de demander l’accord du micro.
        if !effective_config(state)?.dictation {
            return Err(AppError::new(DICTATION_BLOCKED));
        }
        state.port::<dyn Consents>().ensure(state, &subject, "voice:microphone", crate::kernel::i18n::fr("le micro")).await?;
    }
    Ok(subject.key())
}

pub async fn handle(
    state: &Arc<AppState>,
    command: &str,
    args: &Value,
) -> Option<AppResult<Value>> {
    let result = match command {
        "voice.settings.get" => {
            load_config(state).and_then(|mut config| {
                config.tts_backend = backend_in_use(state, &config);
                Ok(serde_json::to_value(config)?)
            })
        }
        "voice.settings.set" => match arg::<VoiceConfig>(args, "config") {
            Ok(config) => {
                let saved = (|| {
                    // La voix d’Alfred choisie le reste jusqu’à son téléchargement, même sans carte graphique : la
                    // lecture rend la voix qui sert, donc « qwen » ici est un choix.
                    let wanted = (config.tts_backend == config::TTS_QWEN).then_some(config::TTS_QWEN);
                    state.port::<dyn LocalModels>().want(state, Capability::Speech, wanted)?;
                    library::keeping_library(state, config.expanded())
                })();
                reset(state).await;
                preload(state.clone());
                saved.and_then(|_| status(state))
            }
            Err(error) => Err(error),
        },
        command if command.starts_with("voice.library.") => {
            library::handle(state, &command["voice.library.".len()..], args).await
        }
        "voice.enabled.set" => match arg::<bool>(args, "enabled") {
            Ok(enabled) => set_enabled(state, enabled).await,
            Err(error) => Err(error),
        },
        "voice.preferences.set" => set_preferences(state, args).await,
        "voice.meetingMic.state" | "voice.meetingMic.set" => meeting_mic::command(state, command, args).await,
        "voice.status" => status(state),
        "voice.muted" => Ok(json!({ "reason": reply::muted() })),
        "voice.qwen.install" => speech_model::download(state.clone(), |state| async move {
            reset(&state).await;
            preload(state);
        })
        .and_then(|()| status(state)),
        "voice.whisper.levels" => whisper_levels(state),
        "voice.whisper.use" => match arg::<String>(args, "level") {
            Ok(level) => use_whisper_level(state, &level).await,
            Err(error) => Err(error),
        },
        "voice.whisper.remove" => match arg::<String>(args, "level") {
            Ok(level) => remove_whisper_level(state, &level).await,
            Err(error) => Err(error),
        },
        "voice.whisper.download" => match arg::<String>(args, "level") {
            Ok(level) => download_whisper_level(state, &level),
            Err(error) => Err(error),
        },
        "voice.voices" => system_voices().await,
        "voice.listen.start" => listen_start(state, AGENT_OWNER).await,
        "voice.listen.stop" => listen_stop(state, AGENT_OWNER).await,
        "voice.listen.cancel" => listen_cancel(state, AGENT_OWNER).await,
        // L’essai d’une voix, lancé par l’utilisateur dans les Réglages : il se fait toujours entendre.
        "voice.speak" => match arg::<String>(args, "text") {
            Ok(text) => speak(state, &text, &Speaker::default()).await,
            Err(error) => Err(error),
        },
        "voice.speak.stop" => stop_speaking().await,
        // Alfred est arrêté : rien de ce qu’il allait dire ne se dit (AP-80).
        "voice.hush" => {
            reply::hush().await;
            Ok(Value::Null)
        }
        // Fin d’un tour : ce qui se dit, ou rien (AP-134, `reply.rs`).
        "voice.reply.speak" => reply::speak_turn(state, args).await,
        "voice.reply.replay" => reply::replay(state, args).await,
        // Les phrases dites d’une conversation (AP-153), hors des fils d’exécution.
        "voice.reply.said" => {
            let (state, conversation) = (state.clone(), arg::<String>(args, "conversation"));
            tokio::task::spawn_blocking(move || Ok(Value::Array(said::list(&state, &conversation?)?)))
                .await
                .unwrap_or_else(|error| Err(AppError::new(error.to_string())))
        }
        "frame.voice.listen.start" => match page_owner(state, args, true).await {
            Ok(who) => listen_start(state, &who).await,
            Err(error) => Err(error),
        },
        "frame.voice.listen.stop" => match page_owner(state, args, false).await {
            Ok(who) => listen_stop(state, &who).await,
            Err(error) => Err(error),
        },
        "frame.voice.listen.cancel" => match page_owner(state, args, false).await {
            Ok(who) => listen_cancel(state, &who).await,
            Err(error) => Err(error),
        },
        // Parler n’expose rien : une page ou une fonction lit sans accord. Elle se tait comme Alfred (AP-72).
        "frame.voice.speak" if reply::silenced(state, true).await => Ok(json!({ "interrupted": true })),
        "frame.voice.speak" => match arg::<String>(args, "text") {
            Ok(text) => reply::until_a_call(speak(state, &text, &Speaker::of_module(state, &args["subject"])))
                .await
                .unwrap_or_else(|| Ok(json!({ "interrupted": true }))),
            Err(error) => Err(error),
        },
        "frame.voice.speak.stop" => stop_speaking().await,
        "voice.transcribe" => files::of_path(state, args).await,
        "frame.voice.transcribe" => files::of_module(state, args).await,
        "frame.voice.transcribe.cancel" => files::cancel_of_module(args),
        _ => return None,
    };
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn say_voices_are_parsed() {
        let voice = parse_say_voice(
            "Grandpa (Français (France)) fr_FR    # Bonjour, je m’appelle Grandpa.",
        )
        .unwrap();
        assert_eq!(voice["id"], "Grandpa (Français (France))");
        assert_eq!(voice["language"], "fr-FR");
        assert_eq!(
            parse_say_voice("Jacques             fr_FR    # Bonjour").unwrap()["id"].clone(),
            json!("Jacques")
        );
        assert!(parse_say_voice("ligne sans dièse").is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn settings_round_trip_and_status_explain_what_is_missing() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let status = handle(&state, "voice.status", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status["configured"], false);
        assert!(status["listenError"]
            .as_str()
            .unwrap()
            .contains("modèle de dictée"));
        // Par défaut, la voix d’Alfred ; tant qu’elle n’est pas téléchargée, Réglages le dit. Sans carte graphique, la
        // voix du système : rien ne manque.
        let installed = speech_model::paths().is_some();
        assert_eq!(status["qwenInstalled"], installed);
        if !installed && !fits_alfred_voice() {
            assert!(status["speakError"].is_null(), "{status}");
        } else if !installed {
            let reason = status["speakError"].as_str().unwrap();
            assert!(reason.contains("pas installée") || reason.contains("n'existe pas"), "{reason}");
        }

        let config = VoiceConfig {
            language: "en".into(),
            read_replies: false,
            ..VoiceConfig::default()
        };
        handle(&state, "voice.settings.set", &json!({ "config": config }))
            .await
            .unwrap()
            .unwrap();
        let stored = handle(&state, "voice.settings.get", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored["language"], "en");
        assert_eq!(stored["readReplies"], false);
    }

    /// La voix choisie dans Réglages › Voix reste choisie, téléchargée ou non, avec ou sans carte graphique.
    #[tokio::test]
    async fn the_voice_chosen_in_the_settings_stays_chosen() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let wanted = || crate::ai::ai_local::read_wanted(&state, crate::ai::ai_providers::Capability::Speech);
        for (backend, wish) in [(config::TTS_QWEN, Some("qwen")), (config::TTS_SYSTEM, None)] {
            let config = json!({ "ttsBackend": backend });
            handle(&state, "voice.settings.set", &json!({ "config": config })).await.unwrap().unwrap();
            let stored = handle(&state, "voice.settings.get", &json!({})).await.unwrap().unwrap();
            assert_eq!(stored["ttsBackend"], backend);
            assert_eq!(wanted().as_deref(), wish);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_disabled_voice_neither_speaks_nor_listens() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let status = handle(&state, "voice.enabled.set", &json!({ "enabled": false }))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status["enabled"], false);
        let error = handle(&state, "voice.speak", &json!({ "text": "Bonjour." }))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(
            error.message,
            "La voix est désactivée (Réglages › Voix)."
        );
        let error = handle(&state, "voice.listen.start", &json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(
            error.message,
            "La voix est désactivée (Réglages › Voix)."
        );
        let stored = handle(&state, "voice.settings.get", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored["enabled"], false);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn blocked_dictation_keeps_the_microphone_closed() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let status = handle(
            &state,
            "voice.preferences.set",
            &json!({ "dictation": false }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(status["dictation"], false);
        assert_eq!(
            status["enabled"], true,
            "la voix reste active pour la lecture"
        );
        let error = handle(&state, "voice.listen.start", &json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, DICTATION_BLOCKED);
        let subject = json!({ "kind": "page", "module": "notes", "reference": "notes/dicter" });
        let error = handle(
            &state,
            "frame.voice.listen.start",
            &json!({ "subject": subject }),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error.message, DICTATION_BLOCKED);
        let stored = handle(&state, "voice.settings.get", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored["dictation"], false);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_function_cannot_open_the_microphone() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let subject = json!({ "kind": "function", "module": "notes", "reference": "notes/dicter" });
        let error = handle(
            &state,
            "frame.voice.listen.start",
            &json!({ "subject": subject }),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert!(error.message.contains("seule une page"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn whisper_levels_are_listed_with_their_size_and_the_advice() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let levels = handle(&state, "voice.whisper.levels", &json!({}))
            .await
            .unwrap()
            .unwrap();
        let ids: Vec<&str> = levels["levels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|level| level["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids[0], "parakeet-ultra");
        assert!(ids.ends_with(&["tiny", "base", "small", "medium", "large-v3-turbo", "large-v3"]));
        assert_eq!(levels["levels"][0]["file"], "parakeet-ultra-Q8_0.gguf");
        assert!(levels["levels"][0]["bytes"].as_u64().unwrap() > 700_000_000);
        assert_eq!(levels["recommended"], "parakeet-ultra");
        assert_eq!(levels["current"], Value::Null);
        assert_eq!(levels["custom"], Value::Null);
        let error = handle(&state, "voice.whisper.download", &json!({ "level": "large-v2" }))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, "Modèle de dictée inconnu : large-v2.");
        let error = handle(&state, "voice.whisper.remove", &json!({ "level": "large-v2" }))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, "Modèle de dictée inconnu : large-v2.");
        // Un fichier ggml indiqué à la main reste possible, sans niveau.
        let config = VoiceConfig {
            whisper_model: "/m/ggml.bin".into(),
            ..VoiceConfig::default()
        };
        handle(&state, "voice.settings.set", &json!({ "config": config }))
            .await
            .unwrap()
            .unwrap();
        let levels = handle(&state, "voice.whisper.levels", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(levels["custom"], "/m/ggml.bin");
        assert_eq!(levels["current"], Value::Null);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stopping_without_listening_is_explained() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let error = handle(&state, "voice.listen.stop", &json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, "Aucune écoute n’est en cours.");
    }
}
