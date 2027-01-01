//! Les marketplaces de skills et les jetons des dépôts privés.

#[cfg(test)]
use super::testing;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::skills::adapters::{apm_files, apm_hosts};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use super::program::{HOSTS, failure, program, run, secret_id, space_home};
use super::project::checked_source;

// ---------------------------------------------------------------------------------------------------------------
// Marketplaces de skills
// ---------------------------------------------------------------------------------------------------------------

/// Marketplaces de skills branchés, avec leur catalogue (lu dans le cache d’APM ; rafraîchi s’il manque).
pub(super) fn marketplaces(state: &AppState, space: &Space, refresh: bool) -> AppResult<Value> {
    if program(state).is_none() {
        return Ok(json!({ "installed": false, "marketplaces": [] }));
    }
    let home = space_home(space);
    let registered: Value = apm_files::text(&home.join("marketplaces.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "marketplaces": [] }));
    let mut list = Vec::new();
    for marketplace in registered["marketplaces"].as_array().into_iter().flatten() {
        let Some(name) = marketplace["name"].as_str() else { continue };
        let mut catalog = cached_catalog(&home, name);
        let mut error = None;
        if catalog.is_none() || refresh {
            // `browse` relit le catalogue et remplit le cache d’APM.
            match run(state, &space.local_dir(), &["marketplace", "browse", name]) {
                Ok(result) if result.ok => catalog = cached_catalog(&home, name),
                Ok(result) => error = Some(failure("Catalogue injoignable", &result).message),
                Err(failed) => error = Some(failed.message),
            }
        }
        let plugins: Vec<Value> = catalog
            .as_ref()
            .and_then(|catalog| catalog["plugins"].as_array())
            .into_iter()
            .flatten()
            .map(|plugin| {
                let skills: Vec<String> = plugin["skills"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|skill| skill.as_str())
                    .filter_map(|path| path.trim_end_matches('/').rsplit('/').next())
                    .map(str::to_string)
                    .collect();
                json!({
                    "name": plugin["name"],
                    "description": plugin["description"],
                    "skills": skills,
                    "install": format!("{}@{name}", plugin["name"].as_str().unwrap_or_default()),
                })
            })
            .collect();
        list.push(json!({
            "name": name,
            "url": marketplace["url"],
            "description": catalog.as_ref().map(|catalog| catalog["metadata"]["description"].clone()).unwrap_or(Value::Null),
            "plugins": plugins,
            "error": error,
        }));
    }
    Ok(json!({ "installed": true, "marketplaces": list }))
}

/// Catalogue d’un marketplace dans le cache d’APM : le fichier dont le `name` est celui du marketplace.
pub(super) fn cached_catalog(home: &Path, name: &str) -> Option<Value> {
    apm_files::catalogs(home).find_map(|text| {
        let value: Value = serde_json::from_str(&text).ok()?;
        (value["name"].as_str() == Some(name)).then_some(value)
    })
}

pub(super) fn add_marketplace(state: &AppState, space: &Space, source: &str) -> AppResult<Value> {
    let source = checked_source(source)?;
    apm_files::folder(&space.local_dir())?;
    let result = run(state, &space.local_dir(), &["marketplace", "add", &source, "--yes"])?;
    if !result.ok {
        return Err(failure(&format!("Marketplace « {source} » impossible à ajouter"), &result));
    }
    crate::skills::notices::journal(state, "skills", &format!("apm/marketplace/{source}"), true, None, "Marketplace de skills ajouté", None);
    marketplaces(state, space, false)
}

pub(super) fn remove_marketplace(state: &AppState, space: &Space, name: &str) -> AppResult<Value> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) || name.is_empty() {
        return Err(AppError::new("Nom de source invalide."));
    }
    let result = run(state, &space.local_dir(), &["marketplace", "remove", name, "--yes"])?;
    if !result.ok {
        return Err(failure(&format!("Marketplace « {name} » impossible à retirer"), &result));
    }
    marketplaces(state, space, false)
}

// ---------------------------------------------------------------------------------------------------------------
// Jetons des dépôts privés
// ---------------------------------------------------------------------------------------------------------------

pub(super) fn host_entry(host: &str) -> AppResult<(&'static str, &'static str, &'static str, &'static str)> {
    HOSTS.into_iter().find(|(id, ..)| *id == host).ok_or_else(|| AppError::new("Hébergeur inconnu (github, gitlab ou ado)."))
}

/// Teste un jeton auprès de son hébergeur, puis le range dans le coffre. Jamais rendu ni écrit ailleurs.
pub(super) async fn set_token(state: &Arc<AppState>, host: &str, token: &str) -> AppResult<Value> {
    let (host, _, label, _) = host_entry(host)?;
    let token = token.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return Err(AppError::new("Jeton vide ou mal copié."));
    }
    test_token(host, token).await.map_err(|error| AppError::new(format!("Jeton {label} refusé : {}", error.message)))?;
    state.port::<dyn crate::accounts::api::Secrets>().write_async(&secret_id(host), json!({ "token": token })).await?;
    crate::skills::notices::journal(state, "skills", "apm/jeton", true, None, &format!("Jeton {label} pour APM enregistré"), None);
    Ok(json!({ "saved": true }))
}

pub(super) async fn test_token(host: &str, token: &str) -> AppResult<()> {
    #[cfg(test)]
    if let Some(expected) = testing::token_check() {
        return if token == expected { Ok(()) } else { Err(AppError::new("401")) };
    }
    let status = apm_hosts::who(host, token).await.map_err(|unreached| match unreached {
        apm_hosts::Unreached::Client(error) => AppError::new(error.to_string()),
        apm_hosts::Unreached::Service(error) => AppError::new(format!("service injoignable ({error})")),
    })?;
    if status.is_success() {
        Ok(())
    } else {
        Err(AppError::new(format!("le service répond {}", status.as_u16())))
    }
}
