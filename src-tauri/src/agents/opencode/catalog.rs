//! Ce qu’OpenCode dit avoir : ses modèles et ses serveurs MCP.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use super::generated;
use super::protocol::unavailable;
use crate::agents::adapters::opencode_server::Server;
use crate::agents::session::Model;
use crate::kernel::error::{AppError, AppResult};

/// Attente des fournisseurs chargés par les plugins d’OpenCode, juste après le démarrage du serveur.
pub(super) const PLUGINS_WAIT: Duration = Duration::from_secs(10);

pub(super) const PLUGINS_POLL: Duration = Duration::from_millis(500);

/// Un modèle cherché arrive en 0,1 à 0,6 s : l’ouverture de la conversation l’attend de près au début.
pub(super) const MODEL_POLL: Duration = Duration::from_millis(50);

pub(super) const MODEL_POLL_FOR: Duration = Duration::from_secs(2);

/// `/api/model` lu en JSON brut : la forme d’un modèle évolue à chaque version d’OpenCode (`type`, `compatibility`,
/// `cost` en liste…), et le type généré depuis l’OpenAPI vendu refusait toute la réponse ; la liste restait vide.
/// Seuls l’identifiant, le fournisseur, le nom, l’état et les variantes sont lus.
pub(super) async fn read_models(server: &Server, cwd: &str) -> AppResult<Vec<Value>> {
    read_list(server, "model", cwd).await
}

/// Liste `/api/<what>` d’un dossier, en JSON brut.
pub(super) async fn read_list(server: &Server, what: &str, cwd: &str) -> AppResult<Vec<Value>> {
    use generated::ClientInfo as _;
    let api = &server.api;
    let response = api
        .client()
        .get(format!("{}/api/{what}", api.baseurl()))
        .header("api-version", generated::Client::api_version())
        .header("accept", "application/json")
        .query(&[("location[directory]", cwd)])
        .send()
        .await
        .map_err(|_| unavailable())?;
    match response.status().as_u16() {
        200 => {}
        400 | 422 => return Err(AppError::new("OpenCode a refusé la demande d’Alfred.")),
        _ => return Err(unavailable()),
    }
    // Les modèles portent les réglages du fournisseur (clés d’API comprises) : ils ne sortent pas de ce module.
    let body: Value = response.json().await.map_err(|_| unavailable())?;
    Ok(body["data"].as_array().cloned().unwrap_or_default())
}

/// Modèles d’un serveur qui vient de démarrer. Depuis OpenCode 2.4, les plugins se chargent en arrière-plan : juste
/// après le démarrage, la liste est vide ou partielle. On la relit jusqu’à trouver `wanted` (fournisseur, modèle), ou,
/// sans modèle cherché, jusqu’à ce qu’elle ne change plus d’une lecture à l’autre ; au bout de `PLUGINS_WAIT`, on garde
/// la dernière lecture. Le délai part de la première lecture de ce dossier par le serveur : un serveur qui tourne déjà
/// répond tout de suite, même pour un modèle qui n’existe plus.
pub(super) async fn models_on(server: &Server, cwd: &str, wanted: Option<(&str, &str)>) -> AppResult<Vec<Value>> {
    let opened = server.opened_at(cwd);
    let mut models = read_models(server, cwd).await?;
    loop {
        let found = |models: &[Value]| {
            wanted.is_some_and(|(provider, id)| {
                models.iter().any(|candidate| candidate["providerID"] == provider && candidate["id"] == id)
            })
        };
        if found(&models) || opened.elapsed() >= PLUGINS_WAIT {
            return Ok(models);
        }
        tokio::time::sleep(if wanted.is_some() && opened.elapsed() < MODEL_POLL_FOR { MODEL_POLL } else { PLUGINS_POLL }).await;
        let next = read_models(server, cwd).await?;
        if wanted.is_none() && !next.is_empty() && next.len() == models.len() {
            return Ok(next);
        }
        models = next;
    }
}

/// Serveurs MCP d’OpenCode dans ce dossier. Il les charge après son démarrage : une liste vide se relit jusqu’à
/// `PLUGINS_WAIT`.
pub async fn servers(program: &Path, cwd: &str) -> AppResult<Vec<String>> {
    let server = Server::start(program, cwd, Vec::new(), None).await?;
    let started = std::time::Instant::now();
    let listed = loop {
        match read_list(&server, "mcp", cwd).await {
            Ok(listed) if listed.is_empty() && started.elapsed() < PLUGINS_WAIT => tokio::time::sleep(PLUGINS_POLL).await,
            listed => break listed,
        }
    };
    server.stop();
    let given = listed?.into_iter().filter(|server| server["status"]["status"] != "disabled");
    Ok(given.filter_map(|server| server["name"].as_str().map(str::to_owned)).collect())
}

/// Catalogue des modèles, lu sur un serveur de service sans outils.
pub async fn models(program: &Path, cwd: &str) -> AppResult<Vec<Model>> {
    let server = Server::start(program, cwd, Vec::new(), None).await?;
    let models = models_on(&server, cwd, None).await;
    server.stop();
    Ok(models?
        .iter()
        .filter(|model| model["enabled"] != false && model["status"] != "deprecated")
        .filter_map(|model| {
            let provider = model["providerID"].as_str()?;
            let id = model["id"].as_str()?;
            Some(Model {
                id: format!("{provider}/{id}"),
                name: model["name"].as_str().unwrap_or(id).to_owned(),
                efforts: model["variants"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|variant| variant["id"].as_str().map(str::to_owned))
                    .collect(),
                ..Model::default()
            })
        })
        .collect())
}
