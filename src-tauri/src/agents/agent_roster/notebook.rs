//! Le carnet privé d’un agent : ses notes et ses scripts.

use crate::agents::kept_scripts::{note_path, notes_of};
use serde_json::{json, Value};

use super::bindings::agent_of;
use crate::agents::api::scripts::notebook_dir;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;
use crate::kernel::space::Space;
use crate::agents::adapters::agent_notebook_files as notes;

pub(super) const MAX_NOTE: usize = 200 * 1024;

pub(super) const READ_PART: usize = 60_000;

pub fn notebook_read(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let agent = agent_of(state, conversation);
    let dir = notebook_dir(&space, &agent);
    let Some(relative) = opt_arg::<String>(args, "path")? else {
        return Ok(json!({ "agent": agent, "notes": notes_of(&dir) }));
    };
    let path = note_path(&dir, &relative)?;
    let content = match notes::read_note(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::new(format!("Ton carnet n’a pas de note « {relative} ».")));
        }
        Err(error) => return Err(error.into()),
    };
    let offset: usize = opt_arg(args, "offset")?.unwrap_or(0);
    let total = content.chars().count();
    let part: String = content.chars().skip(offset).take(READ_PART).collect();
    let next = Some(offset.saturating_add(READ_PART)).filter(|next| *next < total);
    Ok(json!({ "path": relative, "content": part, "next": next }))
}

pub fn notebook_write(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let agent = agent_of(state, conversation);
    let dir = notebook_dir(&space, &agent);
    let relative: String = arg(args, "path")?;
    if relative.trim().replace('\\', "/") == crate::agents::agent_rules::FILE {
        return Err(AppError::new("Tes règles de travail s’écrivent par `alfred agent_rules`, pas dans le carnet."));
    }
    let text: String = arg(args, "text")?;
    let append = opt_arg::<bool>(args, "append")?.unwrap_or(false);
    let path = note_path(&dir, &relative)?;
    let before = match append.then(|| notes::read_note(&path)) {
        Some(Ok(before)) => before,
        None => String::new(),
        Some(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        // Présente mais illisible (un autre encodage, un fichier tenu) : la réécrire la remplacerait par le seul ajout.
        Some(Err(error)) => return Err(error.into()),
    };
    if before.len() + text.len() > MAX_NOTE {
        return Err(AppError::new("Note trop longue (200 Ko au plus)."));
    }
    let content = if append && !before.is_empty() {
        format!("{}\n{}\n", before.trim_end(), text.trim_end())
    } else {
        format!("{}\n", text.trim_end())
    };
    notes::write_note(&path, &content)?;
    let mut answer = json!({ "saved": true, "path": relative });
    // Vu avec de vrais agents (AP-113) : le script gardé était sa seule description, et chaque passage réussissait à vide.
    if path.extension().is_some_and(|extension| extension == "ts") && crate::space::api::Runtime::Ts.does_nothing(&content) {
        answer["hint"] = json!(format!("Ce script est gardé, mais il n’a aucun code : lancé, il réussit sans rien faire. Envoie le code entier dans `text` : `alfred notebook_write --path {relative} --text -` lit l’entrée standard."));
    }
    Ok(answer)
}

pub(super) fn inbox_has_messages(space: &Space, agent: &str) -> bool {
    notes::has_content(&notebook_dir(space, agent).join("inbox.md"))
}
