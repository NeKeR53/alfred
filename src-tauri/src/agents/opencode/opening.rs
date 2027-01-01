//! La session côté OpenCode : la créer ou la reprendre, avec ses droits, son environnement et ses consignes.

use serde_json::{json, Value};

use super::catalog::models_on;
use super::enclosed::give_environment;
use super::generated::types;
use super::protocol::{api_error, body, settings_error, tolerant, typed, unavailable};
use super::rules::session_rules;
use crate::agents::adapters::opencode_server::Server;
use crate::agents::session::Launch;
use crate::kernel::error::AppResult;

/// Sous-agents d’une conversation reprise qui reçoivent son environnement.
pub(super) const MAX_DESCENDANTS: usize = 200;
pub(super) const INSTRUCTIONS_KEY: &str = "alfred";
/// Entrée de l’historique rejoué dans une session neuve.
pub(super) const HISTORY_KEY: &str = "alfred-history";

/// Sessions des sous-agents d’une conversation reprise, petits-enfants compris : le serveur ne garde leur
/// environnement que pendant sa vie, et l’agent peut poursuivre l’un d’eux.
async fn descendants(server: &Server, session: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut next = vec![session.to_owned()];
    while let Some(parent) = next.pop().filter(|_| found.len() < MAX_DESCENDANTS) {
        let Ok(parent) = typed::<types::SessionId>(&parent) else { continue };
        let parent = types::SessionListParentId::SessionId(parent);
        let page = server.api.session_list(None, None, None, Some("100"), None, Some(&parent), None, None, None).await;
        let Ok(page) = tolerant(page) else { continue };
        for child in page["data"].as_array().into_iter().flatten().filter_map(|child| child["id"].as_str()) {
            found.push(child.to_owned());
            next.push(child.to_owned());
        }
    }
    found
}

/// Crée ou reprend la session OpenCode ; rend son identifiant.
pub(super) async fn open_session(
    server: &Server,
    launch: &Launch,
    environment: &types::SessionEnvironmentBody,
) -> AppResult<String> {
    let options = &launch.options;
    let api = &server.api;
    let model_ref = match &options.model {
        Some(model) => {
            let (provider, id) = model
                .split_once('/')
                .filter(|(provider, id)| !provider.is_empty() && !id.is_empty())
                .ok_or_else(|| settings_error("Le modèle OpenCode doit être de la forme fournisseur/modèle."))?;
            let models = models_on(server, &options.cwd, Some((provider, id))).await?;
            let found = models
                .iter()
                .find(|candidate| candidate["providerID"] == provider && candidate["id"] == id)
                .ok_or_else(|| settings_error("Ce modèle n’est plus disponible dans OpenCode. Choisissez-en un autre."))?;
            if let Some(effort) = &options.effort {
                let available =
                    found["variants"].as_array().into_iter().flatten().any(|variant| variant["id"] == effort.as_str());
                if !available {
                    return Err(settings_error("Ce niveau de raisonnement n’est plus disponible pour le modèle OpenCode."));
                }
            }
            Some(json!({ "providerID": provider, "id": id, "variant": options.effort }))
        }
        None => None,
    };
    // Disque et base : le fil d’exécution est cédé aux autres tâches.
    let rules = crate::kernel::blocking::run(|| session_rules(&launch.state, options, launch.token.is_some()));
    let id = match &options.resume_session_id {
        Some(resumed) => {
            // Reprise : l’historique reste dans OpenCode ; la politique et le modèle courants remplacent les anciens.
            let id: types::SessionId = typed(resumed)?;
            let existing = tolerant(api.session_get(&id).await).map_err(|error| api_error(*error))?;
            api.session_update(&id, &body(json!({ "permissions": rules }))?).await.map_err(api_error)?;
            if let Some(model) = &model_ref {
                if existing["data"]["model"] != *model {
                    api.session_switch_model(&id, &body(json!({ "model": model }))?).await.map_err(api_error)?;
                }
            }
            resumed.clone()
        }
        None => {
            let mut create = json!({ "location": { "directory": options.cwd }, "permissions": rules });
            if let Some(model) = &model_ref {
                create["model"] = model.clone();
            }
            if let Some(title) = options.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
                create["title"] = Value::from(title);
            }
            let created = tolerant(api.session_create(&body(create)?).await).map_err(|error| api_error(*error))?;
            created["data"]["id"].as_str().ok_or_else(unavailable)?.to_owned()
        }
    };
    // Avant tout message : une commande lancée sans lui aurait l’environnement du serveur.
    give_environment(server, &id, environment).await?;
    // Les consignes partent une seule fois, à la création de la session ; ensuite, un message n’envoie que lui-même.
    // OpenCode garde ses entrées à la reprise, et en redonnerait une entière au modèle dès qu’un mot y change. Un skill
    // activé ou une consigne modifiée entre-temps vaut donc pour la conversation suivante, comme avec Codex.
    if options.resume_session_id.is_some() {
        for child in descendants(server, &id).await {
            let _ = give_environment(server, &child, environment).await;
        }
        return Ok(id);
    }
    for (key, value) in [(INSTRUCTIONS_KEY, &options.instructions), (HISTORY_KEY, &options.history)] {
        let Some(value) = value else { continue };
        let session: types::SessionId = typed(&id)?;
        api.experimental_session_instructions_entry_put(&session, &typed(key)?, &body(json!({ "value": value }))?)
            .await
            .map_err(api_error)?;
    }
    Ok(id)
}
