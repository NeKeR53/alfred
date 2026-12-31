//! Outils d’agent sur une réunion, en cours ou finie : la montrer, nommer et corriger les voix, dire qui est présent,
//! écrire le compte rendu. Chacun appelle la commande du cœur que la carte de la conversation et la pastille appellent.

use serde_json::{json, Value};

use super::tool_call::{core, tool, Shared};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::contracts::user::Part;

const ID: &str = "Identifiant de la réunion (`meetings`) ; omis, celle qui s’enregistre, sinon la plus récente.";
const WHO: &str = "La voix, comme on la dit : `last` (celui qui vient de parler), « Locuteur 2 », son nom, ou l’instant où elle parle (« 12:03 »).";

pub(super) fn tools() -> Vec<Value> {
    let id = || json!({ "type": "string", "description": ID });
    let mut list = vec![
        tool(
            "meeting_show",
            "Montre une réunion à l’utilisateur, en direct ou finie : `conversation`, une carte qui se met à jour ici ; `center`, en grand s’il vient de le demander, sinon une notification qu’il ouvre quand il veut ; `closed`, ferme l’affichage en grand (l’enregistrement continue). La transcription s’affiche sans toi : ne la recopie pas.",
            json!({
                "where": { "enum": ["conversation", "center", "closed"], "description": "`conversation` par défaut." },
                "view": { "enum": ["transcript", "summary"], "description": "Ce qui s’affiche en grand : la transcription (par défaut) ou le compte rendu." },
                "id": id(),
            }),
            &[],
        ),
        tool(
            "meeting_voices",
            "Les voix d’une réunion (nom, passages, voix pas encore nommées) et les voix qu’Alfred garde d’une réunion à l’autre.",
            json!({ "id": id() }),
            &[],
        ),
        tool(
            "meeting_name",
            "Dit de qui est une voix : tous ses passages prennent ce nom, même si elle n’est pas encore séparée des autres (« celui qui vient de parler, c’est Paul »). Un nom déjà donné à une autre voix les réunit. Avec `only` : un seul passage change, pour corriger une phrase.",
            json!({
                "name": { "type": "string", "description": "Nom de la personne, dit par l’utilisateur ou écrit dans la réunion ; jamais deviné." },
                "who": { "type": "string", "description": format!("{WHO} Omise : `last`.") },
                "only": { "type": "string", "description": "Instant du seul passage à corriger (« 12:03 »), à la place de `who`." },
                "remember": { "type": "boolean", "description": "Garder sa voix pour la reconnaître aux prochaines réunions. `true` seulement si l’utilisateur l’a dit clairement ; `false` s’il ne le veut pas. Sinon, omets-le : Alfred lui pose la question lui-même." },
                "id": id(),
            }),
            &["name"],
        ),
        tool(
            "meeting_join",
            "Réunit deux voix d’une réunion qui sont la même personne.",
            json!({
                "who": { "type": "string", "description": WHO },
                "with": { "type": "string", "description": "L’autre voix, dite de la même façon." },
                "id": id(),
            }),
            &["who", "with"],
        ),
        tool("meeting_undo", "Annule le dernier nom, la dernière réunion de deux voix ou la dernière correction.", json!({ "id": id() }), &[]),
        tool(
            "meeting_play",
            "Fait réécouter à l’utilisateur un court extrait d’une voix, pour la reconnaître : une voix de la réunion, ou une voix gardée par son nom.",
            json!({
                "who": { "type": "string", "description": format!("{WHO} Omise : `last`.") },
                "stop": { "type": "boolean", "description": "Coupe l’extrait qui joue." },
                "id": id(),
            }),
            &[],
        ),
        tool(
            "meeting_people",
            "Dit qui est présent, pour mieux séparer les voix : le nombre de personnes, ou les voix gardées qui participent (elles seules sont alors reconnues).",
            json!({
                "count": { "type": "integer", "minimum": 1, "maximum": 20, "description": "Nombre de personnes qui parlent." },
                "people": { "type": "array", "items": { "type": "string" }, "description": "Noms de voix gardées (`meeting_voices`) ; liste vide : toutes peuvent être reconnues." },
                "id": id(),
            }),
            &[],
        ),
        tool(
            "meeting_summary",
            "Écrit le compte rendu d’une réunion : il s’affiche avec elle et part dans ses exports. Lis d’abord la transcription en entier (`meeting_read`). Une décision ou une action qui n’a pas été dite ne s’écrit pas.",
            json!({
                "summary": { "type": "string", "description": "Résumé en quelques phrases." },
                "decisions": { "type": "array", "items": { "type": "string" } },
                "actions": { "type": "array", "items": { "type": "object", "properties": {
                    "task": { "type": "string" }, "owner": { "type": "string" }, "due": { "type": "string" },
                }, "required": ["task"] } },
                "id": id(),
            }),
            &["summary"],
        ),
        tool(
            "voice_rename",
            "Corrige le nom d’une voix gardée, dans toutes les réunions.",
            json!({ "name": { "type": "string", "description": "Nom actuel." }, "to": { "type": "string", "description": "Nouveau nom." } }),
            &["name", "to"],
        ),
        tool(
            "voice_forget",
            "Oublie une voix gardée, à la demande de l’utilisateur : son extrait et ses empreintes s’effacent, dans les réunions passées aussi. Ses dernières traces quittent le fichier de la base au prochain démarrage d’Alfred. Le nom écrit dans les réunions reste. Ne s’annule pas.",
            json!({ "name": { "type": "string", "description": "Nom de la voix gardée." } }),
            &["name"],
        ),
    ];
    // Leur marche les décrit : l’aide courte ne les nomme pas une à une.
    list.iter_mut().for_each(|tool| tool["guide"] = json!("reunion"));
    list
}

/// La réunion demandée : `id`, sinon celle qui s’enregistre, sinon la plus récente.
pub(super) async fn wanted(state: &Shared, args: &Value) -> AppResult<String> {
    if let Some(id) = opt_arg::<String>(args, "id")? {
        return Ok(id);
    }
    if let Some(id) = core(state, "meetings.recording", json!({})).await?.as_str() {
        return Ok(id.to_string());
    }
    let listed = core(state, "meetings.list", json!({})).await?;
    listed[0]["id"].as_str().map(str::to_string).ok_or_else(|| AppError::new("Aucune réunion enregistrée ni importée."))
}

pub(super) async fn call(state: &Shared, conversation: &str, name: &str, args: &Value) -> AppResult<Value> {
    match name {
        "meeting_show" => show(state, conversation, args).await,
        "meeting_voices" => voices(state, args).await,
        "meeting_name" => name_voice(state, args).await,
        "meeting_join" => {
            let fields = json!({ "id": wanted(state, args).await?, "who": arg::<String>(args, "who")?, "withWho": arg::<String>(args, "with")? });
            let joined = core(state, "meetings.voice.join", fields).await?;
            Ok(json!({ "voice": voice(&joined), "voices": people(&joined), "next": "Les deux voix n’en font plus qu’une. `alfred meeting_undo` l’annule." }))
        }
        "meeting_undo" => {
            let undone = core(state, "meetings.voice.undo", json!({ "id": wanted(state, args).await? })).await?;
            Ok(json!({ "undone": true, "voices": people(&undone) }))
        }
        "meeting_play" => play(state, args).await,
        "meeting_people" => present(state, args).await,
        "meeting_summary" => {
            let summary = json!({
                "summary": arg::<String>(args, "summary")?,
                "decisions": opt_arg::<Vec<String>>(args, "decisions")?.unwrap_or_default(),
                "actions": opt_arg::<Vec<Value>>(args, "actions")?.unwrap_or_default(),
            });
            let written = core(state, "meetings.summary.set", json!({ "id": wanted(state, args).await?, "summary": summary })).await?;
            Ok(json!({ "meeting": brief(&written), "next": "Le compte rendu est écrit. `alfred meeting_show --view summary` le montre ; ne le recopie pas." }))
        }
        "voice_rename" => {
            let known = known(state, &arg::<String>(args, "name")?).await?;
            core(state, "meetings.voices.rename", json!({ "voice": known, "name": arg::<String>(args, "to")? })).await?;
            Ok(json!({ "renamed": true }))
        }
        _ => {
            let name: String = arg(args, "name")?;
            core(state, "meetings.voices.forget", json!({ "voice": known(state, &name).await? })).await?;
            Ok(json!({ "forgotten": name, "next": "Sa voix est oubliée. Les noms déjà écrits dans les réunions restent." }))
        }
    }
}

async fn show(state: &Shared, conversation: &str, args: &Value) -> AppResult<Value> {
    let place = opt_arg::<String>(args, "where")?;
    let view = opt_arg::<Part>(args, "view")?;
    if place.as_deref() == Some("closed") {
        state.port::<dyn crate::kernel::contracts::user::Showing>().close_meeting(state);
        return Ok(json!({ "shown": "closed" }));
    }
    let meeting = core(state, "meetings.get", json!({ "id": wanted(state, args).await? })).await?;
    let id = meeting["id"].as_str().unwrap_or_default();
    if place.as_deref() == Some("center") {
        // En grand s’il vient de le demander (AP-150) ; sinon elle s’annonce. Déjà en grand, elle change seulement de partie.
        let opened = state.port::<dyn crate::kernel::contracts::user::Showing>().show_meeting(state, conversation, id, meeting["title"].as_str().unwrap_or_default(), view);
        let next = if opened { "La réunion est affichée en grand et se met à jour seule." } else { "Annoncé : l’utilisateur a une notification et ouvre la réunion en grand quand il veut. Ne dis pas qu’elle est ouverte." };
        return Ok(json!({ "shown": "center", "announced": !opened, "opened": opened, "meeting": brief(&meeting), "next": format!("{next} Une phrase, puis termine ton tour.") }));
    }
    // La conversation reconnaît `meetingCard` dans la sortie de la commande, et montre la carte vivante.
    Ok(json!({
        "shown": "conversation",
        "meetingCard": id,
        "title": meeting["title"],
        "status": meeting["status"],
        "next": "La carte est dans la conversation et se met à jour seule. Dis-le en une phrase et termine ton tour ; ne recopie pas la transcription.",
    }))
}

/// Les voix d’une réunion, comme un agent les nomme.
fn people(read: &Value) -> Vec<Value> {
    let passages = read["passages"].as_array();
    let said = |speaker: &Value| passages.map_or(0, |all| all.iter().filter(|passage| passage[2] == *speaker).count());
    let speakers = read["speakers"].as_array().into_iter().flatten();
    speakers.map(|voice| json!({ "name": voice["name"], "named": voice["named"], "passages": said(&voice["speaker"]) })).collect()
}

/// Le nom de la voix que le geste vient de changer.
fn voice(read: &Value) -> Value {
    let speakers = read["speakers"].as_array().into_iter().flatten();
    speakers.filter(|voice| voice["speaker"] == read["speaker"]).map(|voice| voice["name"].clone()).next().unwrap_or(Value::Null)
}

async fn voices(state: &Shared, args: &Value) -> AppResult<Value> {
    let id = wanted(state, args).await?;
    let read = core(state, "meetings.speakers", json!({ "id": id })).await?;
    let kept = core(state, "meetings.voices.list", json!({})).await?;
    let kept: Vec<&Value> = kept.as_array().into_iter().flatten().map(|voice| &voice["name"]).collect();
    let unknown = read["passages"].as_array().map_or(0, |all| all.iter().filter(|passage| passage[2].is_null()).count());
    Ok(json!({ "id": id, "voices": people(&read), "notSeparatedYet": unknown, "kept": kept }))
}

async fn name_voice(state: &Shared, args: &Value) -> AppResult<Value> {
    let id = wanted(state, args).await?;
    let name: String = arg(args, "name")?;
    if let Some(at) = opt_arg::<String>(args, "only")? {
        let corrected = core(state, "meetings.passage.name", json!({ "id": id, "at": at, "name": name })).await?;
        return Ok(json!({ "voice": name, "voices": people(&corrected), "next": "Seul ce passage a changé. `alfred meeting_undo` l’annule." }));
    }
    let remember = opt_arg::<bool>(args, "remember")?;
    let who = opt_arg::<String>(args, "who")?.unwrap_or_else(|| "last".into());
    let named = core(state, "meetings.voice.name", json!({ "id": id, "who": who, "name": name, "remember": remember })).await?;
    let next = if named["waiting"] == true {
        "Le nom est noté : il se posera sur ses passages dès que sa voix sera séparée des autres (moins d’une minute). Dis-le en une phrase et termine ton tour."
    } else if named["merged"] == true {
        "Cette voix rejoint celle qui portait déjà ce nom : c’est la même personne. `alfred meeting_undo` l’annule."
    } else {
        "Tous ses passages ont pris ce nom. `alfred meeting_undo` l’annule."
    };
    Ok(json!({ "voice": name, "kept": remember == Some(true) && named["waiting"] != true, "voices": people(&named), "next": next }))
}

async fn play(state: &Shared, args: &Value) -> AppResult<Value> {
    if opt_arg::<bool>(args, "stop")? == Some(true) {
        return core(state, "meetings.voice.play", json!({ "play": false })).await;
    }
    let who = opt_arg::<String>(args, "who")?.unwrap_or_else(|| "last".into());
    let mut fields = json!({ "who": who });
    // Sans réunion, une voix gardée se réécoute quand même.
    match wanted(state, args).await {
        Ok(id) => fields["id"] = json!(id),
        Err(error) if who == "last" => return Err(error),
        Err(_) => {}
    }
    let started = core(state, "meetings.voice.play", fields).await?;
    Ok(json!({ "playing": true, "durationMs": started["durationMs"], "text": started["text"] }))
}

async fn present(state: &Shared, args: &Value) -> AppResult<Value> {
    let id = wanted(state, args).await?;
    let (count, people) = (opt_arg::<u32>(args, "count")?, opt_arg::<Vec<String>>(args, "people")?);
    if count.is_none() && people.is_none() {
        return Err(AppError::new("Donne `count` (le nombre de personnes) ou `people` (les noms des voix gardées)."));
    }
    let mut meeting = Value::Null;
    if let Some(names) = people {
        let mut voices = Vec::new();
        for name in &names {
            voices.push(known(state, name).await?);
        }
        meeting = core(state, "meetings.people.set", json!({ "id": id, "people": voices })).await?;
    }
    if let Some(count) = count {
        meeting = core(state, "meetings.participants.set", json!({ "id": id, "count": count })).await?;
    }
    Ok(json!({ "meeting": brief(&meeting), "next": "C’est noté : les voix se séparent de nouveau avec cette information." }))
}

/// L’identifiant d’une voix gardée, par son nom.
async fn known(state: &Shared, name: &str) -> AppResult<String> {
    let list = core(state, "meetings.voices.list", json!({})).await?;
    let voices: Vec<(&str, &str)> = list.as_array().into_iter().flatten().filter_map(|voice| Some((voice["id"].as_str()?, voice["name"].as_str()?))).collect();
    let same = |known: &str| known.to_lowercase() == name.trim().to_lowercase();
    voices.iter().find(|(id, known)| *id == name || same(known)).map(|(id, _)| id.to_string()).ok_or_else(|| {
        let names: Vec<&str> = voices.iter().map(|(_, known)| *known).collect();
        AppError::new(format!("Aucune voix gardée ne s’appelle « {name} » ({}).", if names.is_empty() { "aucune voix gardée".into() } else { names.join(", ") }))
    })
}

/// Ce qu’un agent lit d’une réunion, sans ses passages ni ses voix.
pub(super) fn brief(meeting: &Value) -> Value {
    let mut shown = serde_json::Map::new();
    for key in ["id", "title", "status", "createdAt", "durationMs", "source", "progress", "notice", "error"] {
        if let Some(value) = meeting.get(key).filter(|value| !value.is_null()) {
            shown.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(shown)
}
