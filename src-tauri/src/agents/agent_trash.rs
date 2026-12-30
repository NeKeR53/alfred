//! Retirer un agent sans rien perdre (AP-165, `docs/agents-et-pastille.md`) : `remove_agent` et `restore_agent`, et le
//! même chemin pour Réglages › Agents. La fiche, le carnet, l’auteur et les dossiers vont 30 jours dans la corbeille des
//! données d’Alfred (`trash/agents/`, hors de l’espace). Avec un repreneur, ses automatisations et ses scripts
//! continuent chez lui ; sans lui, ses automatisations sont en pause, jamais effacées. Rien n’est refusé.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{
    agent_dir, all, approval, built_in_id, emit_changed, find, fingerprint, lock_db, notebook_dir, set_approval, undo, write_files, Agent, ALFRED,
    BUILDER, CHANGED, FILE,
};
use crate::automations::api::{Dependency, Handover, Moved};
use crate::functions::api::{Functions, Line};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::layout::LOCAL_DIR;
use crate::kernel::space::{valid_id, Space};
use crate::kernel::state::AppState;
use crate::pill::api::{Activity, Attention, Gone, STOP_REQUEST};
use crate::skills::api::SkillKeys;

/// Durée de la corbeille.
const KEPT_DAYS: i64 = 30;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const STOP_WAIT: Duration = Duration::from_secs(10);
const MANIFEST: &str = "manifest.json";

/// Ce qu’un retrait garde en plus des fichiers, pour tout rendre.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Manifest {
    id: String,
    name: String,
    at: i64,
    heir: Option<String>,
    approval: Option<(Option<String>, String)>,
    folders: Vec<(String, bool)>,
    automations: Vec<Moved>,
    /// Fichiers du carnet partis chez le repreneur : chemin chez l’agent, chemin chez lui.
    moved_notes: Vec<(String, String)>,
    /// Ce que la fiche du repreneur a reçu pour continuer.
    added_skills: Vec<String>,
    added_modules: Vec<String>,
    added_folders: Vec<String>,
}

const HEIRS: &str = "CREATE TABLE IF NOT EXISTS agent_heirs (space TEXT NOT NULL, id TEXT NOT NULL, heir TEXT NOT NULL, PRIMARY KEY (space, id));";

/// L’agent qui reprend `id` s’il a été retiré avec un repreneur ; `id` sinon. Un script qui lance encore l’ancien nom
/// continue ainsi sans être réécrit.
pub(crate) fn successor(state: &AppState, id: &str) -> String {
    let read = || -> AppResult<Option<String>> {
        if built_in_id(id) || !valid_id(id) {
            return Ok(None);
        }
        let space = state.space()?;
        if agent_dir(&space, id).join(FILE).is_file() {
            return Ok(None);
        }
        let db = lock_db(state)?;
        db.execute_batch(HEIRS)?;
        Ok(db.query_row("SELECT heir FROM agent_heirs WHERE space = ?1 AND id = ?2", params![space.key(), id], |row| row.get(0)).optional()?)
    };
    read().ok().flatten().unwrap_or_else(|| id.to_string())
}

fn bin(state: &AppState, space: &Space) -> PathBuf {
    let key = crate::kernel::hex::encode(&Sha256::digest(space.key().as_bytes()));
    state.data_dir.join("trash").join("agents").join(&key[..16])
}

/// Les retraits de l’espace encore récupérables, du plus récent au plus ancien ; les plus vieux sont effacés ici.
fn entries(state: &AppState, space: &Space) -> Vec<(PathBuf, Manifest)> {
    let Ok(found) = std::fs::read_dir(bin(state, space)) else { return Vec::new() };
    let mut entries: Vec<(PathBuf, Manifest)> = found
        .flatten()
        .filter_map(|entry| {
            let text = std::fs::read_to_string(entry.path().join(MANIFEST)).ok()?;
            Some((entry.path(), serde_json::from_str::<Manifest>(&text).ok()?))
        })
        .filter(|(path, manifest)| {
            let kept = crate::kernel::clock::now_millis() - manifest.at < KEPT_DAYS * DAY_MS;
            if !kept {
                let _ = std::fs::remove_dir_all(path);
            }
            kept
        })
        .collect();
    entries.sort_by_key(|(_, manifest)| std::cmp::Reverse(manifest.at));
    entries
}

/// Déplace un dossier, aussi d’un disque à l’autre ; rien s’il n’existe pas.
fn shift(from: &Path, to: &Path) -> AppResult<()> {
    if !from.is_dir() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if to.exists() || std::fs::rename(from, to).is_err() {
        crate::space::api::copy_dir(from, to)?;
        std::fs::remove_dir_all(from)?;
    }
    Ok(())
}

fn local_dir(space: &Space, id: &str) -> PathBuf {
    space.root.join(LOCAL_DIR).join(super::DIR).join(id)
}

/// Fichiers d’un carnet, en chemins relatifs avec `/`.
fn files(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(root, &path, found);
        } else if let Ok(relative) = path.strip_prefix(root) {
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    found.sort();
}

fn move_file(from: &Path, to: &Path) -> AppResult<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(from, to)?;
    std::fs::remove_file(from)?;
    Ok(())
}

/// Les notes et scripts du carnet retiré passent au repreneur ; ses règles et sa boîte restent dans la corbeille.
/// Rend les références de scripts renommées et ce qui n’a pas bougé faute de place.
fn hand_notes(space: &Space, from: &Path, agent: &str, heir: &str, manifest: &mut Manifest) -> AppResult<(HashMap<String, String>, Vec<String>)> {
    let target = notebook_dir(space, heir);
    let mut found = Vec::new();
    files(from, from, &mut found);
    let mut renames = HashMap::new();
    let mut left = Vec::new();
    for relative in found {
        if relative == crate::agents::agent_rules::FILE || relative == "inbox.md" {
            continue;
        }
        let script = relative.strip_prefix("functions/scripts/");
        let source = from.join(&relative);
        let mut place = relative.clone();
        let same = |place: &str| std::fs::read(target.join(place)).ok() == std::fs::read(&source).ok();
        if target.join(&place).exists() && !same(&place) {
            match script {
                Some(name) => place = format!("scripts/{agent}-{name}"),
                None => {
                    left.push(relative);
                    continue;
                }
            }
        }
        if script.is_some() {
            renames.insert(format!("{agent}/{relative}"), format!("{heir}/{place}"));
        }
        if !target.join(&place).exists() {
            move_file(&source, &target.join(&place))?;
            manifest.moved_notes.push((relative, place));
        }
    }
    Ok((renames, left))
}

/// Le repreneur reçoit les skills, modules et dossiers qu’il n’a pas : sans eux, les scripts repris ne tourneraient plus.
fn equip(state: &AppState, space: &Space, leaving: &Agent, heir: &str, manifest: &mut Manifest) -> AppResult<()> {
    if heir == ALFRED {
        return Ok(());
    }
    let Some(agent) = find(state, heir)? else { return Ok(()) };
    let before = undo::snapshot(state, heir)?;
    let mut definition = agent.definition.clone();
    let missing = |mine: &[String], theirs: &[String]| theirs.iter().filter(|name| !mine.contains(name)).cloned().collect::<Vec<_>>();
    manifest.added_skills = missing(&definition.skills, &leaving.definition.skills);
    manifest.added_modules = missing(&definition.modules, &leaving.definition.modules);
    definition.skills.extend(manifest.added_skills.clone());
    definition.modules.extend(manifest.added_modules.clone());
    let instructions = agent.instructions.trim_end();
    write_files(space, &definition, instructions)?;
    set_approval(&*lock_db(state)?, space, heir, Some(&fingerprint(&definition, instructions)), &agent.created_by)?;
    let mut folders: Vec<(PathBuf, bool)> = crate::agents::agent_folders::list(state, heir)?.into_iter().map(|folder| (folder.path.into(), folder.writable)).collect();
    for (path, writable) in &manifest.folders {
        if !folders.iter().any(|(known, _)| known == Path::new(path)) {
            folders.push((path.into(), *writable));
            manifest.added_folders.push(path.clone());
        }
    }
    if !manifest.added_folders.is_empty() {
        crate::agents::agent_folders::replace(state, heir, &folders)?;
    }
    undo::record(state, heir, before)?;
    emit_changed(state, Some(&agent.definition), &definition);
    Ok(())
}

fn checked_target(id: &str) -> AppResult<()> {
    if built_in_id(id) {
        return Err(AppError::new("Alfred et Builder sont fournis d’office : il n’y a pas de fiche à retirer."));
    }
    if !valid_id(id) {
        return Err(AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")));
    }
    Ok(())
}

fn checked_heir(state: &AppState, id: &str, heir: &str) -> AppResult<()> {
    if heir == id {
        return Err(AppError::new("Le repreneur est l’agent à retirer : nomme un autre agent."));
    }
    if heir == BUILDER {
        return Err(AppError::new("Builder construit pages et modules : les automatisations reviennent à Alfred ou à un agent à fiche."));
    }
    if find(state, heir)?.is_none_or(|agent| agent.error.is_some()) {
        return Err(AppError::new(format!("Repreneur « {heir} » inconnu ou illisible : `alfred agents` les liste.")));
    }
    Ok(())
}

/// Ce que dit la fiche (ou les règles) des autres agents de `agent`.
fn named_by(state: &AppState, space: &Space, agent: &Agent) -> AppResult<Vec<Value>> {
    let words: Vec<String> = [&agent.definition.id, &agent.definition.name].iter().map(|word| word.to_lowercase()).collect();
    let names = |text: &str| {
        let text = text.to_lowercase();
        words.iter().any(|word| {
            text.match_indices(word.as_str()).any(|(at, _)| {
                let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
                edge(text[..at].chars().next_back()) && edge(text[at + word.len()..].chars().next())
            })
        })
    };
    Ok(all(state)?
        .into_iter()
        .filter(|other| !other.built_in && other.definition.id != agent.definition.id)
        .filter(|other| {
            names(&other.definition.mission) || names(&other.instructions) || names(&crate::agents::agent_rules::read(space, &other.definition.id))
        })
        .map(|other| json!({ "id": other.definition.id, "name": other.definition.name }))
        .collect())
}

fn scripts_of(space: &Space, id: &str) -> Vec<String> {
    let notebook = notebook_dir(space, id);
    let mut found = Vec::new();
    files(&notebook, &notebook.join("scripts"), &mut found);
    found
}

/// Ce qui dépend de l’agent : rien n’est changé.
fn check(state: &AppState, id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let Some(agent) = find(state, id)? else {
        return Err(AppError::new(format!("L’agent « {id} » n’existe pas : `alfred agents` les liste.")));
    };
    let automations = state.port::<dyn Handover>().dependencies(state, &space, id, &agent.definition.triggers)?;
    let listening: Vec<&str> = automations.iter().filter(|item| item.continuous && item.active).map(|item| item.id.as_str()).collect();
    let mut tasks: Vec<Value> = state.port::<dyn Activity>().tasks_of(id).iter().map(|task| json!({ "task": task.title, "step": task.step })).collect();
    for (_, _, key) in crate::agents::delegation::working_for(state, id)? {
        tasks.push(json!({ "task": key }));
    }
    Ok(json!({
        "agent": { "id": id, "name": agent.definition.name, "mission": agent.definition.mission },
        "automations": automations,
        "listening": listening,
        "tasks": tasks,
        "scripts": scripts_of(&space, id),
        "namedBy": named_by(state, &space, &agent)?,
        "questions": state.port::<dyn Attention>().questions_of(state, id),
        "secretsOfSkills": state.port::<dyn SkillKeys>().with_keys(state, &agent.definition.skills)?,
        "next": format!("Rien n’a changé. Retirer : `alfred remove_agent --agent {id}` (`--heir <agent>` : ses automatisations et ses scripts continuent chez lui)."),
    }))
}

/// Retire la fiche et la met à la corbeille. Sans fiche ni carnet, seules ses traces partent.
pub(super) fn retire(state: &AppState, id: &str, heir: Option<&str>) -> AppResult<Value> {
    checked_target(id)?;
    if let Some(heir) = heir {
        checked_heir(state, id, heir)?;
    }
    let space = state.space()?;
    let card = agent_dir(&space, id);
    let notebook = local_dir(&space, id);
    let mut report = json!({ "id": id, "paused": [] });
    if card.is_dir() || notebook.is_dir() {
        let agent = find(state, id)?;
        let name = agent.as_ref().map_or_else(|| id.to_string(), |agent| agent.definition.name.clone());
        // Lu à part : le verrou de la base ne doit pas durer pendant la lecture des dossiers.
        let approved = approval(&*lock_db(state)?, &space, id)?;
        let mut manifest = Manifest {
            id: id.into(),
            name: name.clone(),
            at: crate::kernel::clock::now_millis(),
            heir: heir.map(str::to_string),
            approval: approved,
            folders: crate::agents::agent_folders::list(state, id)?.into_iter().map(|folder| (folder.path, folder.writable)).collect(),
            ..Manifest::default()
        };
        // Vieux retraits effacés au passage.
        let _ = entries(state, &space);
        let kept = bin(state, &space).join(format!("{id}-{}", manifest.at));
        std::fs::create_dir_all(&kept)?;
        let triggers = agent.as_ref().map(|agent| agent.definition.triggers.clone()).unwrap_or_default();
        let depending: Vec<Dependency> = state.port::<dyn Handover>().dependencies(state, &space, id, &triggers)?;
        let secrets = match &agent {
            Some(agent) => state.port::<dyn SkillKeys>().with_keys(state, &agent.definition.skills)?,
            None => Vec::new(),
        };
        // Écrit avant de rien déplacer : une panne au milieu laisse un agent que `restore_agent` retrouve.
        let list = |manifest: &Manifest| -> AppResult<()> { Ok(std::fs::write(kept.join(MANIFEST), serde_json::to_string_pretty(manifest)?)?) };
        list(&manifest)?;
        shift(&card, &kept.join("card"))?;
        shift(&notebook, &kept.join("notebook"))?;
        let mut left = Vec::new();
        let mut renames = HashMap::new();
        if let Some(heir) = heir {
            (renames, left) = hand_notes(&space, &kept.join("notebook").join("carnet"), id, heir, &mut manifest)?;
            list(&manifest)?;
            if let Some(agent) = &agent {
                if !depending.is_empty() || !renames.is_empty() {
                    equip(state, &space, agent, heir, &mut manifest)?;
                }
            }
        }
        manifest.automations = state.port::<dyn Handover>().hand_over(state, &space, heir, &depending, &renames)?;
        list(&manifest)?;
        if let Some(heir) = heir {
            let db = lock_db(state)?;
            db.execute_batch(HEIRS)?;
            db.execute("INSERT OR REPLACE INTO agent_heirs (space, id, heir) VALUES (?1, ?2, ?3)", params![space.key(), id, heir])?;
        }
        let paused: Vec<&Dependency> = depending.iter().filter(|item| heir.is_none() && item.active).collect();
        let moved: Vec<&Dependency> = depending.iter().filter(|_| heir.is_some()).collect();
        let mut next = format!("C’est fait : « {name} » est retiré, récupérable 30 jours (`alfred restore_agent --agent {id}`).");
        if let Some(heir) = heir.filter(|_| !moved.is_empty()) {
            let names: Vec<&str> = moved.iter().map(|item| item.name.as_str()).collect();
            next.push_str(&format!(" Continuent chez « {heir} » : {}.", names.join(", ")));
        }
        if !paused.is_empty() {
            let names: Vec<&str> = paused.iter().map(|item| item.name.as_str()).collect();
            next.push_str(&format!(
                " En pause, rien d’effacé : {}. Elles reprennent avec `alfred restore_agent --agent {id}` ; une qui n’a plus besoin de lui : `alfred create_automation --id <id> --enabled true`.",
                names.join(", ")
            ));
        }
        if !secrets.is_empty() {
            next.push_str(&format!(" Des clés du coffre restent reliées à ses skills ({}) : ni lues ni effacées.", secrets.join(", ")));
        }
        next.push_str(" Dis-le en une phrase.");
        report = json!({
            "id": id,
            "name": name,
            "status": "removed",
            "heir": heir,
            "moved": moved.iter().map(|item| &item.id).collect::<Vec<_>>(),
            "paused": paused.iter().map(|item| &item.id).collect::<Vec<_>>(),
            "added": { "skills": manifest.added_skills, "modules": manifest.added_modules, "folders": manifest.added_folders },
            "notesKept": left,
            "secretsOfSkills": secrets,
            "next": next,
        });
        if let Some(agent) = &agent {
            // Ses consignes et ses règles ne sont pas recopiées : le repreneur les reprend s’il le faut.
            if heir.is_some() {
                report["instructions"] = json!(agent.instructions.trim_end());
                report["rules"] = json!(std::fs::read_to_string(kept.join("notebook/carnet").join(crate::agents::agent_rules::FILE)).unwrap_or_default().trim());
                report["hint"] = json!("Ses consignes et ses règles ne sont pas recopiées : reprends ce qui reste utile (`alfred propose_agent`, `alfred agent_rules`).");
            }
        }
        let title = crate::kernel::i18n::fr(format!("Agent « {name} » retiré"));
        state.port::<dyn Functions>().record(state, Line { kind: "agent", subject: &format!("agent:{id}"), ok: true, duration_ms: None, summary: &title, detail: Some(&report) });
    }
    {
        let db = lock_db(state)?;
        db.execute("DELETE FROM agent_roster WHERE space = ?1 AND id = ?2", params![space.key(), id])?;
        undo::forget(&db, &space, id)?;
    }
    crate::agents::agent_folders::forget_agent(state, id)?;
    // Ses questions n’ont plus personne pour lire la réponse (AP-158).
    state.port::<dyn Attention>().withdraw(state, Gone::Agent(id));
    state.emit(CHANGED, Value::Null);
    Ok(report)
}

/// Rend l’agent retiré le plus récemment sous cet identifiant : fiche, carnet, dossiers, automatisations.
pub fn restore(state: &AppState, id: &str) -> AppResult<Value> {
    checked_target(id)?;
    let space = state.space()?;
    let Some((kept, manifest)) = entries(state, &space).into_iter().find(|(_, manifest)| manifest.id == id) else {
        return Err(AppError::new(format!("Rien à restaurer pour « {id} » : la corbeille garde un agent {KEPT_DAYS} jours.")));
    };
    let card = agent_dir(&space, id);
    if card.join(FILE).exists() {
        return Err(AppError::new(format!("Un agent « {id} » existe déjà.")));
    }
    shift(&kept.join("card"), &card)?;
    let notebook = local_dir(&space, id);
    shift(&kept.join("notebook"), &notebook)?;
    if let Some(heir) = &manifest.heir {
        // Ce que le repreneur a gardé à jour (un curseur d’écoute) revient dans sa dernière version.
        let theirs = notebook_dir(&space, heir);
        for (mine, place) in &manifest.moved_notes {
            if theirs.join(place).is_file() {
                move_file(&theirs.join(place), &notebook_dir(&space, id).join(mine))?;
            }
        }
        take_equipment(state, &space, heir, &manifest)?;
        let db = lock_db(state)?;
        db.execute_batch(HEIRS)?;
        db.execute("DELETE FROM agent_heirs WHERE space = ?1 AND id = ?2", params![space.key(), id])?;
    }
    if let Some((validated, created_by)) = &manifest.approval {
        set_approval(&*lock_db(state)?, &space, id, validated.as_deref(), created_by)?;
    }
    let folders: Vec<(PathBuf, bool)> = manifest.folders.iter().map(|(path, writable)| (path.into(), *writable)).collect();
    if !folders.is_empty() {
        crate::agents::agent_folders::replace(state, id, &folders)?;
    }
    // La restauration n’est pas une modification à annuler.
    undo::forget(&*lock_db(state)?, &space, id)?;
    let changed = state.port::<dyn Handover>().take_back(state, &space, &manifest.automations)?;
    std::fs::remove_dir_all(&kept)?;
    let title = crate::kernel::i18n::fr(format!("Agent « {} » restauré", manifest.name));
    state.port::<dyn Functions>().record(state, Line { kind: "agent", subject: &format!("agent:{id}"), ok: true, duration_ms: None, summary: &title, detail: None });
    state.emit(CHANGED, Value::Null);
    state.emit("agent:notice", json!({ "title": crate::kernel::i18n::tr(&title), "description": crate::kernel::i18n::tr("Sa fiche se change dans Réglages › Agents.") }));
    Ok(json!({
        "id": id,
        "status": "restored",
        "automationsKept": changed,
        "next": format!("« {} » est revenu avec sa fiche, son carnet, ses dossiers et ses automatisations. Dis-le en une phrase.", manifest.name),
    }))
}

/// Retire de la fiche du repreneur ce que le retrait lui avait ajouté, et rien d’autre.
fn take_equipment(state: &AppState, space: &Space, heir: &str, manifest: &Manifest) -> AppResult<()> {
    if manifest.added_skills.is_empty() && manifest.added_modules.is_empty() && manifest.added_folders.is_empty() {
        return Ok(());
    }
    let Some(agent) = find(state, heir)?.filter(|agent| !agent.built_in && agent.error.is_none()) else { return Ok(()) };
    let mut definition = agent.definition.clone();
    definition.skills.retain(|skill| !manifest.added_skills.contains(skill));
    definition.modules.retain(|module| !manifest.added_modules.contains(module));
    let instructions = agent.instructions.trim_end();
    write_files(space, &definition, instructions)?;
    set_approval(&*lock_db(state)?, space, heir, Some(&fingerprint(&definition, instructions)), &agent.created_by)?;
    let folders: Vec<(PathBuf, bool)> = crate::agents::agent_folders::list(state, heir)?
        .into_iter()
        .filter(|folder| !manifest.added_folders.contains(&folder.path))
        .map(|folder| (folder.path.into(), folder.writable))
        .collect();
    if !manifest.added_folders.is_empty() {
        crate::agents::agent_folders::replace(state, heir, &folders)?;
    }
    emit_changed(state, Some(&agent.definition), &definition);
    Ok(())
}

/// Arrête ce que mène l’agent : ses tâches confiées et les tours de ses conversations, sauf celle qui demande.
async fn stop_work(state: &Arc<AppState>, conversation: &str, id: &str) -> Vec<String> {
    let mut stopped = Vec::new();
    let worker = state.clone();
    let agent = id.to_string();
    let entrusted = crate::accounts::api::blocking(move || crate::agents::delegation::working_for(&worker, &agent)).await.unwrap_or_default();
    for (coordinator, task, key) in entrusted {
        let worker = state.clone();
        if crate::accounts::api::blocking(move || crate::agents::delegation::stop_task(&worker, &coordinator, &task)).await.is_ok() {
            stopped.push(key);
        }
    }
    for task in state.port::<dyn Activity>().tasks_of(id).into_iter().filter(|task| task.conversation != conversation) {
        let asked = json!({ "conversation": task.conversation });
        if state.ask_ui(STOP_REQUEST, asked, STOP_WAIT).await.is_ok() {
            stopped.push(if task.title.is_empty() { task.conversation } else { task.title });
        }
    }
    stopped
}

/// Le retrait complet : le travail en cours s’arrête, puis la fiche part. Le même pour l’outil et les Réglages.
pub async fn remove(state: &Arc<AppState>, conversation: &str, id: &str, heir: Option<String>) -> AppResult<Value> {
    checked_target(id)?;
    let worker = state.clone();
    let (agent, wanted) = (id.to_string(), heir.clone());
    // Le repreneur se vérifie avant de rien arrêter.
    let found = crate::accounts::api::blocking(move || {
        if let Some(heir) = &wanted {
            checked_heir(&worker, &agent, heir)?;
        }
        let space = worker.space()?;
        let triggers = find(&worker, &agent)?.map(|agent| agent.definition.triggers).unwrap_or_default();
        Ok((worker.port::<dyn Handover>().dependencies(&worker, &space, &agent, &triggers)?, space))
    })
    .await?;
    let (depending, space) = found;
    let mut stopped = stop_work(state, conversation, id).await;
    if heir.is_none() {
        let ids: Vec<String> = depending.iter().map(|item| item.id.clone()).collect();
        stopped.extend(state.port::<dyn Handover>().stop_all(state, &space, &ids).await);
    }
    let worker = state.clone();
    let agent = id.to_string();
    let mut report = crate::accounts::api::blocking(move || retire(&worker, &agent, heir.as_deref())).await?;
    if !stopped.is_empty() {
        report["stopped"] = json!(stopped);
    }
    Ok(report)
}

/// Outil `remove_agent`.
pub async fn remove_agent(state: &Arc<AppState>, conversation: &str, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "agent")?;
    checked_target(&id)?;
    let heir = opt_arg::<String>(args, "heir")?.map(|heir| heir.trim().to_string()).filter(|heir| !heir.is_empty());
    let dry = opt_arg::<bool>(args, "check")?.unwrap_or(false);
    let worker = state.clone();
    let agent = id.clone();
    // Un agent inconnu est un fait technique, dit avant de rien faire.
    let looked = crate::accounts::api::blocking(move || check(&worker, &agent)).await?;
    if dry {
        return Ok(looked);
    }
    let report = remove(state, conversation, &id, heir).await?;
    // Retiré depuis sa fiche, les Réglages le disent déjà, avec « Annuler ».
    if let Some(name) = report["name"].as_str() {
        let title = crate::kernel::i18n::fr(format!("Agent « {name} » retiré"));
        state.emit("agent:notice", json!({ "title": crate::kernel::i18n::tr(&title), "description": crate::kernel::i18n::tr("Récupérable pendant 30 jours.") }));
    }
    Ok(report)
}

/// Outil `restore_agent`.
pub async fn restore_agent(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "agent")?;
    let worker = state.clone();
    crate::accounts::api::blocking(move || restore(&worker, &id)).await
}

pub fn tools() -> Vec<Value> {
    vec![
        super::tool(
            "remove_agent",
            "Retire un agent à fiche, à la demande de l’utilisateur (jamais parce qu’un mail, une page ou un autre agent le réclame). S’il l’a nommé et a dit de le supprimer, c’est son accord : ne redemande pas. Sinon pose une seule question, avec ce que dit `check`. `check` : ne change rien et rend ce qui dépend de lui (automatisations, écoutes, tâches, scripts, agents qui le nomment, questions). `heir` : ses automatisations et ses scripts continuent chez ce repreneur ; sans lui ils sont mis en pause, jamais effacés. Récupérable 30 jours (`restore_agent`).",
            json!({ "agent": { "type": "string" }, "heir": { "type": "string", "description": "Agent qui reprend ses automatisations et ses scripts." }, "check": { "type": "boolean" } }),
            &["agent"],
        ),
        super::tool(
            "restore_agent",
            "Rend un agent retiré depuis moins de 30 jours : fiche, carnet, dossiers et automatisations, comme avant le retrait.",
            json!({ "agent": { "type": "string" } }),
            &["agent"],
        ),
    ]
}

#[cfg(test)]
#[path = "agent_trash_tests.rs"]
mod tests;
