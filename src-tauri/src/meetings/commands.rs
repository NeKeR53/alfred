//! Les commandes des réunions, pour la page et les modules.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use serde_json::{json, Value};
use crate::accounts::api::{Consents, Subject};
use crate::ai::api::{Capability, LocalModels};
use crate::functions::api::ModuleData;
use crate::kernel::contracts::user::{Activity as Signs, MeetingSign};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;
use crate::voice::api::Dictation;

use super::activity::activity;
use super::adapters::store;
use super::importing::import;
use super::known_voices::{voice_sample, audio_slice, known_voice_sample, rename_voice, forget_known_voice, voices};
use super::library::{get, list, delete};
use super::naming::name_speaker;
use super::listening::{start_recording, stop_recording};
use super::live::CHANGED;
use super::minutes::{check_summary, export_bytes, export, transcript_text};
use super::preferences::{Settings, save_settings, models};
use super::separating::{rediarize, Hint, set_hint};
use super::status::changed;
use super::stored::{db, still_there, valid_id, blocking};
use super::{capture, diarize, followup, kept_followup, live, naming, suite};

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if let Some(result) = diarize::handle(state, command, args).await {
        return Some(result);
    }
    if let Some(result) = naming::handle(state, command, args).await {
        return Some(result);
    }
    let args = args.clone();
    let result = match command {
        "meetings.list" => blocking(state, list).await,
        "meetings.get" => match arg::<String>(&args, "id") {
            Ok(id) => blocking(state, move |state| get(state, &id)).await,
            Err(error) => Err(error),
        },
        "meetings.transcript" => match arg::<String>(&args, "id") {
            Ok(id) => blocking(state, move |state| get(state, &id).map(|m| json!({ "text": transcript_text(&m), "title": m["title"] }))).await,
            Err(error) => Err(error),
        },
        "meetings.search" => match arg::<String>(&args, "text") {
            Ok(text) => {
                let limit = opt_arg::<usize>(&args, "limit").ok().flatten().unwrap_or(50).min(200);
                blocking(state, move |state| store::search(&*db(state)?, &text, limit).map(Value::from)).await
            }
            Err(error) => Err(error),
        },
        "meetings.settings.get" | "meetings.models" => blocking(state, models).await,
        // Le modèle de transcription choisi ici est celui de Modèles d’IA : un seul pour la dictée et les réunions.
        "meetings.settings.set" => match arg::<Settings>(&args, "settings") {
            Ok(settings) => {
                let model = settings.model.clone();
                let current = blocking(state, move |state| save_settings(state, &settings).and_then(|()| models(state))).await;
                match current {
                    Ok(current) if !model.is_empty() && current["settings"]["model"] != model.as_str() => {
                        match state.port::<dyn LocalModels>().choose_transcription(state, &model).await {
                            Ok(_) => blocking(state, models).await,
                            Err(error) => Err(error),
                        }
                    }
                    other => other,
                }
            }
            Err(error) => Err(error),
        },
        "meetings.model.download" => match arg::<String>(&args, "level") {
            Ok(level) => match state.port::<dyn LocalModels>().want(state, Capability::Transcription, Some(&level)) {
                Ok(()) => state.port::<dyn Dictation>().download(state, &level, Box::new(|state, level| Box::pin(async move {
                    // Le modèle téléchargé sert partout : dictée, réunions, fichiers.
                    if state.port::<dyn Dictation>().use_model(&state, level).await.is_ok() {
                        let _ = state.port::<dyn LocalModels>().want(&state, Capability::Transcription, None);
                    }
                    state.emit("ai:local", json!({ "capability": "transcription" }));
                    live::emit(&state, CHANGED, json!({ "models": true }));
                })))
                .and_then(|()| models(state)),
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        },
        "meetings.record.start" => match (opt_arg::<u32>(&args, "participants"), opt_arg::<Vec<String>>(&args, "people")) {
            (Ok(participants), Ok(people)) => {
                start_recording(state, opt_arg::<String>(&args, "title").ok().flatten(), participants, people.unwrap_or_default(), capture::open).await
            }
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.participants.set" => match (arg::<String>(&args, "id"), opt_arg::<u32>(&args, "count")) {
            (Ok(id), Ok(count)) => set_hint(state, id, Hint::Participants(count)).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.people.set" => match (arg::<String>(&args, "id"), opt_arg::<Vec<String>>(&args, "people")) {
            (Ok(id), Ok(people)) => set_hint(state, id, Hint::People(people.unwrap_or_default())).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.record.stop" => blocking(state, stop_recording).await,
        "meetings.recording" => Ok(json!(activity().recording.as_ref().map(|(id, _)| id.clone()))),
        "meetings.import" => match arg::<String>(&args, "path") {
            Ok(path) => import(state, PathBuf::from(path), opt_arg::<String>(&args, "title").ok().flatten()).await,
            Err(error) => Err(error),
        },
        "meetings.rename" => match (arg::<String>(&args, "id"), arg::<String>(&args, "title")) {
            (Ok(id), Ok(title)) if !title.trim().is_empty() => blocking(state, move |state| {
                valid_id(&id)?;
                still_there(store::rename(&*db(state)?, &id, title.trim())?)?;
                kept_followup::set_titled(&*db(state)?, &id)?;
                changed(state, &id);
                get(state, &id)
            })
            .await,
            (Err(error), _) | (_, Err(error)) => Err(error),
            _ => Err(AppError::new("Le titre ne peut pas être vide.")),
        },
        "meetings.delete" => match arg::<String>(&args, "id") {
            Ok(id) => blocking(state, move |state| delete(state, &id)).await,
            Err(error) => Err(error),
        },
        "meetings.followup" => match arg::<String>(&args, "id") {
            Ok(id) => followup::again(state, &id),
            Err(error) => Err(error),
        },
        // Les choix de la carte : les cochées partent, les autres sont écartées ; fermer les écarte toutes.
        "meetings.followup.accept" => match (arg::<String>(&args, "id"), opt_arg::<Vec<String>>(&args, "proposals")) {
            (Ok(id), Ok(checked)) => suite::accept(state, id, checked.unwrap_or_default()).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        // « Envoyer à <personne> », depuis le compte rendu de la carte.
        "meetings.followup.mail" => match arg::<String>(&args, "id") {
            Ok(id) => suite::mail(state, id).await,
            Err(error) => Err(error),
        },
        "meetings.diarize" => match arg::<String>(&args, "id") {
            Ok(id) => rediarize(state, &id),
            Err(error) => Err(error),
        },
        "meetings.speaker.rename" => match (arg::<String>(&args, "id"), arg::<i64>(&args, "speaker"), arg::<String>(&args, "name")) {
            (Ok(id), Ok(speaker), Ok(name)) => {
                // Une empreinte de voix est une donnée biométrique : jamais gardée sans un oui.
                let remember = opt_arg::<bool>(&args, "remember").ok().flatten().unwrap_or(false);
                blocking(state, move |state| name_speaker(state, &id, speaker, &name, remember)).await
            }
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
        },
        "meetings.voices.list" => blocking(state, voices).await,
        "meetings.voice.sample" => match (arg::<String>(&args, "id"), arg::<i64>(&args, "speaker")) {
            (Ok(id), Ok(speaker)) => blocking(state, move |state| voice_sample(state, &id, speaker)).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.audio" => match (arg::<String>(&args, "id"), arg::<u64>(&args, "startMs"), arg::<u64>(&args, "endMs")) {
            (Ok(id), Ok(start), Ok(end)) => blocking(state, move |state| audio_slice(state, &id, start, end)).await,
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
        },
        "meetings.voices.forget" => match arg::<String>(&args, "voice") {
            Ok(voice) => blocking(state, move |state| forget_known_voice(state, &voice)).await,
            Err(error) => Err(error),
        },
        "meetings.voices.sample" => match arg::<String>(&args, "voice") {
            Ok(voice) => blocking(state, move |state| known_voice_sample(state, &voice)).await,
            Err(error) => Err(error),
        },
        "meetings.voices.rename" => match (arg::<String>(&args, "voice"), arg::<String>(&args, "name")) {
            (Ok(voice), Ok(name)) => blocking(state, move |state| rename_voice(state, &voice, &name)).await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.summary.set" => match (arg::<String>(&args, "id"), arg::<Value>(&args, "summary")) {
            (Ok(id), Ok(summary)) => blocking(state, move |state| {
                valid_id(&id)?;
                check_summary(&summary)?;
                still_there(store::set_summary(&*db(state)?, &id, &summary)?)?;
                changed(state, &id);
                get(state, &id)
            })
            .await,
            (Err(error), _) | (_, Err(error)) => Err(error),
        },
        "meetings.export" => match (arg::<String>(&args, "id"), arg::<String>(&args, "format"), arg::<String>(&args, "path")) {
            (Ok(id), Ok(format), Ok(path)) => blocking(state, move |state| export(state, &id, &format, Path::new(&path))).await,
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
        },
        // SDK : les réunions pour une page ou une fonction de module, avec l’accord de l’utilisateur. Lire, puis
        // enregistrer et modifier, sont deux accords distincts.
        command if command.starts_with("frame.meetings.") => frame(state, &command["frame.meetings.".len()..], args).await,
        _ => return None,
    };
    Some(result)
}

/// Méthodes du SDK (`meetings.*`) qui ne font que lire.
pub(super) const READS: [&str; 10] = ["list", "get", "search", "watch", "models", "voices", "audio", "voiceSample", "knownVoiceSample", "recording"];

/// Méthodes qui enregistrent ou modifient.
pub(super) const WRITES: [&str; 20] = [
    "followup", "start", "stop", "import", "importPaths", "rename", "remove", "diarize", "setParticipants", "setPeople", "nameSpeaker", "forgetVoice", "renameVoice", "setSummary", "export",
    "saveSettings", "downloadModel", "downloadDiarization", "transcript", "settings",
];

/// Une méthode du SDK : l’accord, puis la commande du cœur. Seuls les champs prévus passent (le cadre les a déjà
/// filtrés) ; un fichier se désigne par son identifiant dans les fichiers du module, jamais par un chemin.
pub(super) async fn frame(state: &Arc<AppState>, method: &str, args: Value) -> AppResult<Value> {
    let subject: Subject = arg(&args, "subject")?;
    let method = method.to_string();
    let consents = state.port::<dyn Consents>();
    if READS.contains(&method.as_str()) {
        consents.ensure(state, &subject, "meetings:read", crate::kernel::i18n::fr("vos réunions")).await?;
    } else if WRITES.contains(&method.as_str()) {
        consents.ensure(state, &subject, "meetings:read", crate::kernel::i18n::fr("vos réunions")).await?;
        consents.ensure(state, &subject, "meetings:write", crate::kernel::i18n::fr("enregistrer et modifier vos réunions")).await?;
    } else {
        return Err(AppError::new(format!("Méthode inconnue : meetings.{method}")));
    }
    let call = |command: &str, fields: Value| {
        let state = state.clone();
        let command = command.to_string();
        async move { Box::pin(handle(&state, &command, &fields)).await.unwrap_or_else(|| Err(AppError::new("Commande inconnue."))) }
    };
    let pick = |names: &[&str]| {
        let mut fields = serde_json::Map::new();
        for name in names {
            if let Some(value) = args.get(*name) {
                fields.insert((*name).to_string(), value.clone());
            }
        }
        Value::Object(fields)
    };
    match method.as_str() {
        "list" => call("meetings.list", json!({})).await,
        "get" => {
            let id: String = arg(&args, "id")?;
            blocking(state, move |state| {
                let mut meeting = get(state, &id)?;
                meeting["transcript"] = json!(transcript_text(&meeting));
                Ok(meeting)
            })
            .await
        }
        "search" => {
            let text: String = arg(&args, "text")?;
            let limit = opt_arg::<usize>(&args, "limit")?.unwrap_or(20).min(200);
            blocking(state, move |state| store::search(&*db(state)?, &text, limit).map(Value::from)).await
        }
        "watch" => {
            let after = opt_arg::<u64>(&args, "after")?.unwrap_or(0);
            let wait = opt_arg::<f64>(&args, "wait")?.unwrap_or(0.0).clamp(0.0, live::MAX_WAIT.as_secs_f64());
            Ok(live::watch(after, Duration::from_secs_f64(wait)).await)
        }
        "models" | "settings" => call("meetings.models", json!({})).await,
        "voices" => call("meetings.voices.list", json!({})).await,
        "audio" => call("meetings.audio", pick(&["id", "startMs", "endMs"])).await,
        "voiceSample" => call("meetings.voice.sample", pick(&["id", "speaker"])).await,
        "knownVoiceSample" => call("meetings.voices.sample", pick(&["voice"])).await,
        "recording" => call("meetings.recording", json!({})).await,
        "transcript" => call("meetings.transcript", pick(&["id"])).await,
        "start" => {
            let started = call("meetings.record.start", pick(&["title", "participants", "people"])).await?;
            // Lancé depuis une page : « Ouvrir » de l’activité de la pastille y mène (AP-10).
            if let (true, Some(id)) = (subject.kind == "page", started["id"].as_str()) {
                state.port::<dyn Signs>().meeting(state, id, MeetingSign::Page(&subject.reference));
            }
            Ok(started)
        }
        "stop" => call("meetings.record.stop", json!({})).await,
        "import" => {
            let file: String = arg(&args, "file")?;
            let space = state.space()?;
            let files = state.port::<dyn ModuleData>();
            let path = files.file_path(&space, &subject.module, &file)?;
            let title = files.file(&space, &subject.module, &file)
                .ok()
                .map(|info| Path::new(&info.name).file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or(info.name));
            let title: Option<String> = opt_arg::<String>(&args, "title")?.or(title);
            import(state, path, title).await
        }
        // Fichiers choisis par l’utilisateur dans le sélecteur que montre la coquille (`meetings.pick`) : le cadre
        // ne nomme jamais un chemin, et les fonctions n’ont pas cette méthode (`script_sdk`).
        "importPaths" => {
            let paths: Vec<String> = arg(&args, "paths")?;
            let mut created = Vec::new();
            for path in paths {
                created.push(import(state, PathBuf::from(path), None).await?);
            }
            Ok(Value::Array(created))
        }
        "rename" | "nameSpeaker" | "setSummary" => {
            let (command, fields) = match method.as_str() {
                "rename" => ("meetings.rename", pick(&["id", "title"])),
                "nameSpeaker" => ("meetings.speaker.rename", pick(&["id", "speaker", "name", "remember"])),
                _ => ("meetings.summary.set", pick(&["id", "summary"])),
            };
            // La réunion rendue a la même forme que `get` : avec sa transcription en texte.
            let mut meeting = call(command, fields).await?;
            meeting["transcript"] = json!(transcript_text(&meeting));
            Ok(meeting)
        }
        "remove" => call("meetings.delete", pick(&["id"])).await,
        "followup" => call("meetings.followup", pick(&["id"])).await,
        "diarize" => call("meetings.diarize", pick(&["id"])).await,
        "setParticipants" => call("meetings.participants.set", pick(&["id", "count"])).await,
        "setPeople" => call("meetings.people.set", pick(&["id", "people"])).await,
        "forgetVoice" => call("meetings.voices.forget", pick(&["voice"])).await,
        "renameVoice" => call("meetings.voices.rename", pick(&["voice", "name"])).await,
        "saveSettings" => call("meetings.settings.set", pick(&["settings"])).await,
        "downloadModel" => call("meetings.model.download", pick(&["level"])).await,
        "downloadDiarization" => call("meetings.diarization.download", json!({})).await,
        // Export : un fichier du module, que la page ouvre ou enregistre ailleurs (`files.open`, `files.export`).
        _ => {
            let id: String = arg(&args, "id")?;
            let format: String = arg(&args, "format")?;
            let module = subject.module.clone();
            blocking(state, move |state| {
                let (name, mime, bytes) = export_bytes(state, &id, &format)?;
                let space = state.space()?;
                Ok(json!(state.port::<dyn ModuleData>().save(&space, &module, &name, Some(mime), &bytes)?))
            })
            .await
        }
    }
}
