//! Les commandes `skills.*` de l’interface.

use crate::kernel::error::{AppError, AppResult, arg};
use crate::kernel::state::AppState;
use crate::skills::api::Workshop;
use crate::skills::inventory::{local_skills, space_skills};
use crate::skills::library::{import, read, remove, set_active, set_local_active};
use crate::skills::notices::CHANGED;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !command.starts_with("skills.") {
        return None;
    }
    let result = async {
        let space = state.space()?;
        let args = args.clone();
        let command = command.to_string();
        let home = crate::kernel::layout::home_dir();
        let created = command == "skills.createModule";
        if created {
            state.port::<dyn Workshop>().require_creation(state).await?;
        }
        let state2 = state.clone();
        let (value, changed) = tokio::task::spawn_blocking(move || -> AppResult<(Value, bool)> {
            match command.as_str() {
                "skills.list" => Ok((
                    json!({ "space": space_skills(&space)?, "local": local_skills(&space, &home) }),
                    false,
                )),
                "skills.read" => Ok((read(&space, &home, &PathBuf::from(arg::<String>(&args, "dir")?))?, false)),
                "skills.import" => {
                    Ok((serde_json::to_value(import(&space, &PathBuf::from(arg::<String>(&args, "path")?))?)?, true))
                }
                "skills.setActive" => {
                    set_active(&space, &arg::<String>(&args, "name")?, arg(&args, "active")?)?;
                    Ok((Value::Null, true))
                }
                "skills.setLocalActive" => {
                    let dir = PathBuf::from(arg::<String>(&args, "dir")?);
                    set_local_active(&space, &home, &dir, arg(&args, "active")?)?;
                    Ok((Value::Null, true))
                }
                "skills.remove" => {
                    remove(&state2, &space, &arg::<String>(&args, "name")?)?;
                    Ok((Value::Null, true))
                }
                "skills.createModule" => {
                    let id = crate::skills::skill_modules::create_module(&space, &arg::<String>(&args, "name")?)?;
                    Ok((json!({ "module": id }), true))
                }
                _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
            }
        })
        .await
        .map_err(|_| AppError::new("La lecture des skills a été interrompue."))??;
        if changed {
            state.emit(CHANGED, Value::Null);
        }
        if created {
            // Un module de plus : la coquille relit l’espace (menus, page Plugins).
            state.emit("space:changed", Value::Null);
        }
        Ok(value)
    }
    .await;
    Some(result)
}
