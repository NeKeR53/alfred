//! Ce qu’on demande à Codex hors d’une session : modèles, skills, serveurs MCP, compte.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{json, Value};

use super::generated as g;
use super::protocol::{read, typed};
use super::rpc::{connect, Rpc};
use super::translation::status_text;
use crate::agents::adapters::folders;
use crate::agents::session::Model;
use crate::kernel::error::{arg, AppResult};

/// Lance un `codex app-server` de service, sans outils, le temps d’une lecture.
pub(super) async fn utility<T>(program: &Path, cwd: &str, work: impl AsyncFnOnce(&Rpc) -> AppResult<T>) -> AppResult<T> {
    let rpc = connect(program, cwd, Vec::new(), Vec::new(), |_, _| {}, |_| {}).await?;
    let result = work(&rpc).await;
    rpc.terminate();
    result
}

/// Serveurs MCP de la configuration de Codex, celle du dossier comprise. Codex la rend entière, avec ses secrets : seuls
/// les noms en sortent.
pub async fn servers(program: &Path, cwd: &str) -> AppResult<Vec<String>> {
    let read = utility(program, cwd, async |rpc: &Rpc| rpc.request("config/read", json!({ "cwd": cwd })).await).await?;
    let known = read["config"]["mcp_servers"].as_object().into_iter().flatten();
    Ok(known.filter(|(_, server)| server["enabled"] != false).map(|(name, _)| name.clone()).collect())
}

/// Catalogue des modèles du CLI installé.
pub async fn models(program: &Path, cwd: &str) -> AppResult<Vec<Model>> {
    utility(program, cwd, async |rpc: &Rpc| {
        let mut models = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        loop {
            let mut params = json!({ "limit": 100 });
            if let Some(cursor) = &cursor {
                params["cursor"] = json!(cursor);
            }
            let page = rpc.request("model/list", typed::<g::ModelListParams>(params)?).await?;
            for item in page["data"].as_array().into_iter().flatten() {
                let Some(id) = item["model"].as_str() else { continue };
                models.push(Model {
                    id: id.to_owned(),
                    name: item["displayName"].as_str().unwrap_or(id).to_owned(),
                    efforts: item["supportedReasoningEfforts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|effort| effort["reasoningEffort"].as_str().map(str::to_owned))
                        .collect(),
                    ..Model::default()
                });
            }
            cursor = page["nextCursor"].as_str().map(str::to_owned);
            match &cursor {
                Some(next) if seen.insert(next.clone()) && models.len() < 1000 => {}
                _ => break,
            }
        }
        Ok(models)
    })
    .await
}

/// Skills que Codex propose vraiment, comme OneApp : `skills/list` répond avec ceux du dossier et du compte. Les
/// skills désactivés sont écartés.
pub async fn skills(program: &Path, cwd: &str) -> AppResult<Vec<Value>> {
    utility(program, cwd, async |rpc: &Rpc| {
        let result = rpc
            .request("skills/list", typed::<g::SkillsListParams>(json!({ "cwds": [cwd], "forceReload": true }))?)
            .await?;
        let listed: Option<g::SkillsListResponse> = read(&result);
        let skills = listed
            .map(|listed| {
                listed
                    .data
                    .into_iter()
                    .flat_map(|entry| entry.skills)
                    .filter(|skill| skill.enabled)
                    .map(|skill| {
                        let mut reference = json!({ "kind": "skill", "name": skill.name, "path": status_text(&skill.path) });
                        if !skill.description.is_empty() {
                            reference["description"] = json!(skill.description);
                        }
                        reference
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(skills)
    })
    .await
}

/// Connexion lue dans la réponse d’`account/read` : un compte, quel qu’il soit (ChatGPT, clé d’API, Bedrock,
/// Vertex), vaut connexion. Sans compte, Codex n’est « non connecté » que s’il exige une connexion OpenAI : un
/// fournisseur qui s’en passe laisse l’état inconnu. Une réponse illisible laisse aussi l’état inconnu.
pub(in crate::agents) fn account_logged_in(result: &Value) -> Option<bool> {
    match result.get("account")? {
        Value::Null => result.get("requiresOpenaiAuth")?.as_bool()?.then_some(false),
        _ => Some(true),
    }
}

/// État de la connexion, lu par `account/read` dans un `codex app-server` : le serveur même qui fait tourner l’agent,
/// avec la même configuration et le même stockage des identifiants. `codex login status` ne lit que le fichier
/// d’identifiants, et répond « Not logged in » pour un agent qui marche.
pub async fn logged_in(program: &Path) -> AppResult<Option<bool>> {
    let cwd = folders::temp();
    utility(program, &cwd.to_string_lossy(), async |rpc: &Rpc| {
        Ok(account_logged_in(&rpc.request("account/read", json!({ "refreshToken": false })).await?))
    })
    .await
}

/// `agents.skills` : skills de Codex pour le compositeur (`$`, `/`).
pub async fn skills_command(args: &Value) -> AppResult<Value> {
    let cwd: String = arg(args, "cwd")?;
    crate::agents::program::checked_dir(&cwd)?;
    let program = crate::agents::program::resolve_program("codex").ok_or_else(|| crate::agents::program::missing(crate::agents::Provider::Codex))?;
    Ok(Value::Array(skills(&program, &cwd).await?))
}
