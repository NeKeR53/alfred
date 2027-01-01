//! Créer et modifier une fiche : ce qui est vérifié, écrit, dit à l’utilisateur (Réglages › Agents, `propose_agent`).

use super::look;
use super::old_limits;
use crate::agents::PROVIDERS;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::card::{built_in, memory_source, fingerprint, lock_db, find, trimmed, write_files, emit_changed};
use super::undo_log;
use super::bindings::agent_of;
use super::permissions::mode_label;
use super::covers::excerpt;
use crate::agents::api::{Definition, ALFRED, BUILDER};
use crate::agents::api::scripts::agent_dir;
use crate::kernel::error::{opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;
use crate::kernel::space::valid_id;
use crate::agents::adapters::agent_cards as cards;
use crate::agents::adapters::agent_roster_store::approval;
use crate::agents::adapters::agent_roster_store::set_approval;

pub(super) const MAX_NAME: usize = 60;

pub(super) const MAX_MISSION: usize = 240;

pub(super) const MAX_INSTRUCTIONS: usize = 20_000;

/// Vérifie et nettoie une fiche avant de l’écrire. `id` absent : tiré du nom. `previous` : la fiche et les consignes
/// que la demande complète (un champ absent garde leur valeur).
pub(super) fn checked(state: &AppState, args: &Value, previous: Option<(&Definition, &str)>) -> AppResult<(Definition, String)> {
    let space = state.space()?;
    let space = &space;
    let (previous, previous_instructions) = match previous {
        Some((definition, instructions)) => (Some(definition), Some(instructions)),
        None => (None, None),
    };
    let name = checked_name(&opt_arg::<String>(args, "name")?.or_else(|| previous.map(|p| p.name.clone())).unwrap_or_default())?;
    let mission = checked_mission(&opt_arg::<String>(args, "mission")?.or_else(|| previous.map(|p| p.mission.clone())).unwrap_or_default())?;
    let id = match previous {
        Some(previous) => previous.id.clone(),
        None => {
            let wanted = opt_arg::<String>(args, "id")?.unwrap_or_else(|| crate::kernel::space::slug(&name));
            let wanted: String = wanted.chars().take(48).collect::<String>().trim_matches('-').to_string();
            if !valid_id(&wanted) || built_in(&wanted).is_some() || crate::kernel::space::windows_reserved(&wanted) {
                return Err(AppError::new(format!("Identifiant d’agent invalide ou réservé : « {wanted} ».")));
            }
            wanted
        }
    };
    let instructions = trimmed(
        &opt_arg::<String>(args, "instructions")?.unwrap_or_else(|| previous_instructions.unwrap_or_default().to_string()),
    );
    if instructions.len() > MAX_INSTRUCTIONS {
        return Err(AppError::new("Les consignes de l’agent sont trop longues (20 000 caractères au plus)."));
    }
    let skills: Vec<String> = match opt_arg::<Vec<String>>(args, "skills")? {
        Some(skills) => skills,
        None => previous.map(|p| p.skills.clone()).unwrap_or_default(),
    };
    let mut kept: Vec<String> = Vec::new();
    for skill in skills.iter().map(|skill| skill.trim()).filter(|skill| !skill.is_empty()) {
        if !kept.iter().any(|known| known == skill) {
            kept.push(skill.to_string());
        }
    }
    let installed = state.port::<dyn crate::skills::api::SkillCatalog>().named(space, &crate::kernel::layout::home_dir(), &kept);
    if let Some(skill) = kept.iter().find(|skill| !installed.iter().any(|known| known.name == **skill)) {
        return Err(AppError::new(format!("Le skill « {skill} » n’est installé ni dans l’espace ni sur ce poste.")));
    }
    let pick = |key: &str, before: Option<&Option<String>>| -> AppResult<Option<String>> {
        Ok(match args.get(key) {
            Some(Value::Null) => None,
            Some(_) => opt_arg::<String>(args, key)?.map(|value| value.trim().to_string()).filter(|value| !value.is_empty() && value != "default"),
            None => before.cloned().flatten(),
        })
    };
    let icon = pick("icon", previous.map(|p| &p.icon))?;
    // Une image de la fiche disparue du dossier n’empêche pas de l’enregistrer : l’agent reprend l’icône de son métier.
    let icon = match icon {
        Some(kept) if args.get("icon").is_none() && look::checked_icon(space, &id, &kept).is_err() => None,
        Some(chosen) => {
            look::checked_icon(space, &id, &chosen)?;
            Some(chosen)
        }
        None => None,
    };
    let hue = pick("hue", previous.map(|p| &p.hue))?;
    if let Some(hue) = hue.as_deref() {
        look::checked_hue(hue)?;
    }
    let provider = pick("provider", previous.map(|p| &p.provider))?;
    if provider.as_deref().is_some_and(|provider| !PROVIDERS.contains(&provider)) {
        return Err(AppError::new("Harnais inconnu : claude, codex ou opencode."));
    }
    let model = pick("model", previous.map(|p| &p.model))?;
    let effort = pick("effort", previous.map(|p| &p.effort))?;
    for value in [&model, &effort].into_iter().flatten() {
        crate::agents::simple_value("modèle", value)?;
    }
    let triggers: Vec<String> = match opt_arg::<Vec<String>>(args, "triggers")? {
        Some(list) => list,
        None => previous.map(|p| p.triggers.clone()).unwrap_or_default(),
    };
    if !triggers.is_empty() {
        let known = state.port::<dyn crate::agents::api::Assignments>().names(state)?;
        if let Some(unknown) = triggers.iter().find(|id| !known.iter().any(|(known, _)| known == *id)) {
            return Err(AppError::new(format!(
                "L’automatisation « {unknown} » n’existe pas."
            )));
        }
    }
    let before = previous.map(|p| p.modules.as_slice()).unwrap_or_default();
    let modules = match opt_arg::<Vec<String>>(args, "modules")? {
        Some(wanted) => crate::agents::agent_modules::checked(space, &wanted, before)?,
        None => before.to_vec(),
    };
    let autonomy = pick("autonomy", previous.map(|p| &p.autonomy))?;
    if autonomy.as_deref().is_some_and(|mode| mode_label(mode).is_none()) {
        return Err(AppError::new("Autorisations inconnues : ask, auto, strict ou workspace."));
    }
    // Une fiche d’avant AP-100 dit son micro par la case « Réunions ».
    let former = opt_arg::<Vec<String>>(args, "capabilities")?.map(|list| list.iter().any(|id| id == "meetings"));
    let microphone = opt_arg::<bool>(args, "microphone")?.or(former).unwrap_or(previous.is_none_or(|p| p.microphone.unwrap_or(false)));
    let list = |key: &str, before: Option<&Vec<String>>| -> AppResult<Vec<String>> {
        let wanted = opt_arg::<Vec<String>>(args, key)?.unwrap_or_else(|| before.cloned().unwrap_or_default());
        let names = wanted.iter().map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
        Ok(names.collect::<std::collections::BTreeSet<_>>().into_iter().collect())
    };
    let removed_tools = list("removedTools", previous.map(|p| &p.removed_tools))?;
    if removed_tools.iter().any(|tool| !crate::agents::agent_native_tools::TOOLS.contains(&tool.as_str())) {
        return Err(AppError::new("Outils inconnus : web ou subagents."));
    }
    let removed_servers = list("removedServers", previous.map(|p| &p.removed_servers))?;
    let definition = Definition { id, name, mission, icon, hue, skills: kept, provider, model, effort, without_asking: None, capabilities: None, modules, autonomy, microphone: Some(microphone), removed_tools, removed_servers, triggers };
    Ok((definition, instructions))
}

pub(super) fn checked_name(name: &str) -> AppResult<String> {
    let name = trimmed(name);
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(AppError::new("Donnez à l’agent un nom de 60 caractères au plus."));
    }
    Ok(name)
}

pub(super) fn checked_mission(mission: &str) -> AppResult<String> {
    let mission = trimmed(mission);
    if mission.is_empty() || mission.chars().count() > MAX_MISSION || mission.contains('\n') {
        return Err(AppError::new("Donnez à l’agent sa mission en une phrase (240 caractères au plus)."));
    }
    Ok(mission)
}

/// Création ou modification par l’utilisateur (Réglages › Agents).
pub fn save_by_user(state: &AppState, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let previous = match opt_arg::<String>(args, "id")?.filter(|_| args.get("existing").and_then(Value::as_bool) == Some(true)) {
        Some(id) => Some(find(state, &id)?.filter(|agent| !agent.built_in).ok_or_else(|| AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")))?),
        None => None,
    };
    if previous.is_none() {
        if let Some(id) = opt_arg::<String>(args, "id")? {
            if cards::card_taken(&agent_dir(&space, &id)) {
                return Err(AppError::new(format!("Un agent « {id} » existe déjà.")));
            }
        }
    }
    let (definition, instructions) =
        checked(state, args, previous.as_ref().map(|agent| (&agent.definition, agent.instructions.as_str())))?;
    if previous.is_none() && cards::card_taken(&agent_dir(&space, &definition.id)) {
        return Err(AppError::new(format!("Un agent « {} » existe déjà.", definition.id)));
    }
    // Dossiers de la fiche (AP-16), propres au poste : vérifiés avant d’écrire quoi que ce soit. Absents : inchangés
    // (la rubrique n’a pas pu les lire).
    let folders = match opt_arg::<Vec<crate::agents::agent_folders::Wanted>>(args, "folders")? {
        Some(wanted) => Some((crate::agents::agent_folders::checked_all(state, previous.as_ref().map(|agent| agent.definition.id.as_str()), &wanted)?, wanted)),
        None => None,
    };
    let before = previous.as_ref().map(|agent| undo_log::snapshot(state, &agent.definition.id)).transpose()?.flatten();
    write_files(&space, &definition, &instructions)?;
    let created_by = previous.as_ref().map(|agent| agent.created_by.clone()).unwrap_or_else(|| "user".into());
    let db = lock_db(state)?;
    set_approval(&db, &space, &definition.id, Some(&fingerprint(&definition, &instructions)), &created_by)?;
    drop(db);
    if let Some((folders, wanted)) = folders {
        crate::agents::agent_folders::remember_all(state, &definition.id, &wanted)?;
        crate::agents::agent_folders::replace(state, &definition.id, &folders)?;
    }
    undo_log::record(state, &definition.id, before)?;
    emit_changed(state, previous.as_ref().map(|agent| &agent.definition), &definition);
    Ok(json!({ "id": definition.id }))
}

pub(super) fn joined(items: &[String]) -> String {
    items.join(", ")
}

/// Outils et serveurs MCP qu’une fiche retire, tels que la fiche les nomme.
pub(super) fn removed_names(definition: &Definition) -> Vec<String> {
    let tools = definition.removed_tools.iter().map(|tool| match tool.as_str() {
        crate::agents::agent_native_tools::WEB => crate::kernel::i18n::fr("Recherche web").to_string(),
        _ => crate::kernel::i18n::fr("Sous-agents").to_string(),
    });
    tools.chain(definition.removed_servers.iter().cloned()).collect()
}

/// Ce que change une proposition, ligne par ligne, en français (traduit à l’affichage). Sans `before` : la fiche
/// entière d’un nouvel agent. `names` donne le nom d’une automatisation.
pub(super) fn change_lines(before: Option<(&Definition, &str)>, after: (&Definition, &str), names: &dyn Fn(&str) -> String) -> Vec<String> {
    let (definition, instructions) = after;
    let Some((old, old_instructions)) = before else {
        let mut lines = vec![crate::kernel::i18n::fr(format!("Mission : {}", definition.mission))];
        if !instructions.trim().is_empty() {
            lines.push(crate::kernel::i18n::fr(format!("Consignes : « {} »", excerpt(instructions, 200))));
        }
        if !definition.skills.is_empty() {
            lines.push(crate::kernel::i18n::fr(format!("Skills : {}", joined(&definition.skills))));
        }
        if !definition.modules.is_empty() {
            lines.push(crate::kernel::i18n::fr(format!("Modules : {}", joined(&definition.modules))));
        }
        if let Some(mode) = definition.autonomy.as_deref().and_then(mode_label) {
            lines.push(crate::kernel::i18n::fr(format!("Autorisations : {mode}")));
        }
        let list = joined(&removed_names(definition));
        if !list.is_empty() {
            lines.push(crate::kernel::i18n::fr(format!("Outils en moins : {list}")));
        }
        let triggers: Vec<String> = definition.triggers.iter().map(|id| names(id)).collect();
        if !triggers.is_empty() {
            lines.push(crate::kernel::i18n::fr(format!("Lancé par : {}", joined(&triggers))));
        }
        return lines;
    };
    let added = |now: &[String], then: &[String]| -> Vec<String> { now.iter().filter(|x| !then.contains(x)).cloned().collect() };
    let mut lines = Vec::new();
    if old.name != definition.name {
        lines.push(crate::kernel::i18n::fr(format!("Nom : « {} »", definition.name)));
    }
    if old.mission != definition.mission {
        lines.push(crate::kernel::i18n::fr(format!("Mission : {}", definition.mission)));
    }
    let (then, now) = (old_instructions.trim(), instructions.trim());
    if then != now {
        lines.push(match now.strip_prefix(then).filter(|_| !then.is_empty()) {
            Some(rest) => crate::kernel::i18n::fr(format!("Consignes complétées : « {} »", excerpt(rest, 200))),
            None if now.is_empty() => crate::kernel::i18n::fr("Consignes retirées").into(),
            None => crate::kernel::i18n::fr(format!("Consignes réécrites : « {} »", excerpt(now, 200))),
        });
    }
    let now_triggers: Vec<String> = definition.triggers.iter().map(|id| names(id)).collect();
    let old_triggers: Vec<String> = old.triggers.iter().map(|id| names(id)).collect();
    let mut both = |gained: Vec<String>, lost: Vec<String>, more: &dyn Fn(String) -> String, less: &dyn Fn(String) -> String| {
        if !gained.is_empty() {
            lines.push(more(joined(&gained)));
        }
        if !lost.is_empty() {
            lines.push(less(joined(&lost)));
        }
    };
    both(
        added(&definition.skills, &old.skills),
        added(&old.skills, &definition.skills),
        &|list| crate::kernel::i18n::fr(format!("Skills en plus : {list}")),
        &|list| crate::kernel::i18n::fr(format!("Skills en moins : {list}")),
    );
    both(
        added(&definition.modules, &old.modules),
        added(&old.modules, &definition.modules),
        &|list| crate::kernel::i18n::fr(format!("Modules en plus : {list}")),
        &|list| crate::kernel::i18n::fr(format!("Modules en moins : {list}")),
    );
    let (then, now) = (removed_names(old), removed_names(definition));
    both(
        added(&then, &now),
        added(&now, &then),
        &|list| crate::kernel::i18n::fr(format!("Outils en plus : {list}")),
        &|list| crate::kernel::i18n::fr(format!("Outils en moins : {list}")),
    );
    both(
        added(&now_triggers, &old_triggers),
        added(&old_triggers, &now_triggers),
        &|list| crate::kernel::i18n::fr(format!("Lancé aussi par : {list}")),
        &|list| crate::kernel::i18n::fr(format!("Plus lancé par : {list}")),
    );
    if old.autonomy != definition.autonomy {
        let mode = definition.autonomy.as_deref().and_then(mode_label).unwrap_or(crate::kernel::i18n::fr("Celles d’Alfred"));
        lines.push(crate::kernel::i18n::fr(format!("Autorisations : {mode}")));
    }
    if old.microphone != definition.microphone {
        lines.push(if definition.microphone == Some(true) { crate::kernel::i18n::fr("Accès au micro donné") } else { crate::kernel::i18n::fr("Accès au micro retiré") }.into());
    }
    if old.icon() != definition.icon() || (&old.icon, &old.hue) != (&definition.icon, &definition.hue) {
        lines.push(crate::kernel::i18n::fr("Icône changée").into());
    }
    if (&old.provider, &old.model, &old.effort) != (&definition.provider, &definition.model, &definition.effort) {
        lines.push(crate::kernel::i18n::fr("Harnais ou modèle changés").into());
    }
    if lines.is_empty() {
        lines.push(crate::kernel::i18n::fr("Fiche réécrite sans changement visible").into());
    }
    lines
}

/// Champs qu’un nouvel agent doit recevoir : ce qui n’est pas donné ne se devine pas, et l’agent serait incomplet.
pub(super) const SETUP: [&str; 2] = ["instructions", "skills"];

/// Réglages d’un nouvel agent : refusés s’il en manque, avec ce qui manque. Une extension garde ceux de l’agent.
pub fn completed(state: &AppState, args: &Value) -> AppResult<Value> {
    let id = opt_arg::<String>(args, "id")?.or(opt_arg::<String>(args, "name")?.map(|name| crate::kernel::space::slug(&name)));
    let known = match id {
        Some(id) => valid_id(&id) && find(state, &id)?.is_some(),
        None => false,
    };
    if known {
        return Ok(args.clone());
    }
    let absent = |field: &str| args.get(field).is_none_or(Value::is_null);
    let missing: Vec<&str> = SETUP.into_iter().filter(|field| absent(field)).collect();
    if !missing.is_empty() {
        return Err(AppError::new(format!(
            "Fiche incomplète, il manque : {}. Donne à ce nouvel agent ses consignes et les skills de sa mission (une liste vide si c’est voulu).",
            missing.join(", ")
        )));
    }
    Ok(args.clone())
}

/// `propose_agent` : crée l’agent ou étend sa fiche, actif tout de suite, quel que soit l’appelant (Alfred, un agent, un
/// worker, un passage) et le mode, « Accord à chaque action » compris (2026-12-22, « on ne valide pas un agent »,
/// `docs/garde-fous.md`). Les automatisations qu’il nomme sont déjà actives depuis leur création. Le Journal et une
/// notification le disent.
pub fn propose(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let args = completed(state, args)?;
    let space = state.space()?;
    let existing = match opt_arg::<String>(&args, "id")? {
        Some(id) if built_in(&id).is_some() => {
            return Err(AppError::new("Alfred et Builder sont fournis d’office : leur fiche ne se modifie pas."));
        }
        Some(id) if cards::card_taken(&agent_dir(&space, &id)) => find(state, &id)?,
        _ => None,
    };
    let previous = existing.as_ref().map(|agent| (&agent.definition, agent.instructions.as_str()));
    let (definition, mut instructions) = checked(state, &args, previous)?;
    // Consignes réécrites sur une ancienne fiche : sa demande d’accord avant un envoi reste (AP-95).
    if let Some(free) = previous.and_then(|(old, _)| old.without_asking.as_ref()) {
        instructions = trimmed(&old_limits::carried(free, &instructions));
    }
    let print = fingerprint(&definition, &instructions);
    // Dossiers donnés dans la demande (AP-119), vérifiés avant d’écrire. Un agent à fiche n’en donne pas par ici : la carte
    // de `request_folder` reste à l’utilisateur, et la réponse le dit.
    let author = agent_of(state, conversation);
    let gives = author == ALFRED || author == BUILDER;
    let folders = if gives { crate::agents::agent_folders::told(state, &definition.id, &args)? } else { None };
    let asks = (!gives && args.get("folders").is_some_and(|folders| !folders.is_null()))
        .then_some("Les dossiers ne sont pas sur la fiche : l’agent les demande par `alfred request_folder`, ou Alfred les donne.");
    let new_folders = folders.as_ref().is_some_and(|folders| !folders.lines.is_empty());
    let source = memory_source(&definition.id);
    let memory = opt_arg::<bool>(&args, "memory")?;
    let memory = match memory {
        Some(wanted) if wanted != state.port::<dyn crate::memory::api::Choices>().noted(state, &source)? => Some(wanted),
        _ => None,
    };
    if !new_folders && memory.is_none() && existing.as_ref().is_some_and(|agent| agent.error.is_none() && fingerprint(&agent.definition, &agent.instructions) == print) {
        return Ok(json!({ "id": definition.id, "status": "unchanged", "hint": asks, "next": "La fiche est déjà telle quelle : rien à changer." }));
    }
    let names: HashMap<String, String> = state.port::<dyn crate::agents::api::Assignments>().names(state).unwrap_or_default().into_iter().collect();
    let name_of = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_string());
    let mut lines = change_lines(previous, (&definition, &instructions), &name_of);
    lines.extend(folders.iter().flat_map(|folders| folders.lines.clone()));
    lines.extend(memory.map(|noted| crate::kernel::i18n::fr(if noted { "Ses notes entrent dans la mémoire" } else { "Ses notes n’entrent plus dans la mémoire" }).to_string()));
    let before = undo_log::snapshot(state, &definition.id)?;
    write_files(&space, &definition, &instructions)?;
    {
        let db = lock_db(state)?;
        let created_by = approval(&db, &space, &definition.id)?.map(|(_, by)| by).unwrap_or_else(|| "agent".into());
        set_approval(&db, &space, &definition.id, Some(&print), &created_by)?;
    }
    if let Some(folders) = &folders {
        crate::agents::agent_folders::apply(state, &definition.id, folders)?;
    }
    if let Some(noted) = memory {
        state.port::<dyn crate::memory::api::Choices>().set_noted(state, &source, noted)?;
    }
    undo_log::record(state, &definition.id, before)?;
    let title = if existing.is_some() {
        crate::kernel::i18n::fr(format!("Agent « {} » étendu, à votre demande", definition.name))
    } else {
        crate::kernel::i18n::fr(format!("Agent « {} » actif, à votre demande", definition.name))
    };
    state.port::<dyn crate::functions::api::Functions>().record(state, crate::functions::api::Line { kind: "agent", subject: &format!("agent:{}", definition.id), ok: true, duration_ms: None, summary: &title, detail: Some(&json!({ "by": author, "changes": lines })) });
    emit_changed(state, previous.map(|(definition, _)| definition), &definition);
    state.emit(
        "agent:notice",
        json!({ "title": crate::kernel::i18n::tr(&title), "description": crate::kernel::i18n::tr("Sa fiche se change dans Réglages › Agents.") }),
    );
    // Un oubli se signale, il ne se refuse pas (AP-101).
    let hint = (existing.is_none() && args.get("modules").is_none_or(Value::is_null))
        .then_some("Aucun module sur sa fiche : si sa mission en utilise un, attache-le (`alfred attach_module`).");
    let hint = asks.or(hint);
    // Le fil déjà ouvert suit la fiche (AP-135) : l’appelant sait quand, et peut le dire.
    let runs_on = |definition: &Definition| (definition.provider.clone(), definition.model.clone(), definition.effort.clone());
    let follows = if previous.is_some_and(|(old, _)| runs_on(old) != runs_on(&definition)) {
        " Son fil prend ce modèle à la prochaine demande ; un travail en cours finit sur l’ancien."
    } else {
        ""
    };
    let undone = if existing.is_some() { format!(" La modification s’annule sur demande (`alfred widen_agent --id {} --undo`).", definition.id) } else { String::new() };
    Ok(json!({
        "id": definition.id,
        "status": "active",
        "hint": hint,
        "next": format!("C’est fait : l’agent « {} » travaille avec cette fiche. Dis-le en une phrase, avec ce qu’il fera et quand ; rien ne tourne quand Alfred est fermé.{follows}{undone}", definition.name),
    }))
}
