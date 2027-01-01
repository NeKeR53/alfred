//! OpenCode : `opencode serve` privé (API v2, HTTP + SSE), piloté par le client généré depuis l’OpenAPI vendu
//! (`generated.rs`, voir `src-tauri/codegen`). Repris de OneApp (ADR 0022). Les conversations partagent un serveur
//! (`pool.rs`) ; le jeton de la CLI `alfred`, propre à chacune, est donné à sa session (`session.environment`), et à
//! celles de ses sous-agents.
//!
//! - Le mot de passe du serveur, le jeton d’appairage et le jeton des outils restent dans ce module.
//! - Chaque demande passe par la boîte de réception d’OpenCode : `session.inbox.enqueued` en accuse réception,
//!   `session.inbox.delivered` dit que le modèle la prend (événements `delivery`). Une demande ordinaire ne part qu’à la
//!   fin de l’exécution précédente ; `steer` en glisse une dans l’exécution en cours (`delivery: "steer"`), que le
//!   modèle prend entre deux étapes. La file d’attente reste celle de l’interface.
//! - `/api/event` est volatil et sans identifiant SSE : après une reconnexion ou un trou dans le `seq` durable, ce
//!   qui a été manqué est relu par `session.message.list`.

mod approvals;
mod catalog;
mod conversation;
mod driver;
mod enclosed;
pub(crate) mod enclosure;
mod events;
#[rustfmt::skip]
#[allow(clippy::all)]
pub(in crate::agents) mod generated;
mod mapping;
mod opening;
mod pool;
mod protocol;
mod rules;
mod state;
mod tasks;

pub use catalog::{models, servers};
pub(super) use conversation::OpenCode;
pub use driver::shutdown;
#[cfg(test)]
pub use driver::addresses;
#[cfg(test)]
pub(super) use rules::permissions;

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::{json, Value};

    use super::enclosure;
    use super::generated::{self, types};
    use super::protocol::{api_error, settings_error, tolerant, typed};
    use super::rules::{asked_paths, exchange_rule, folders, permissions, rule, skill_rules, skill_rules_of};
    use crate::agents::session::{Autonomy, StartOptions};
    use crate::kernel::error::AppResult;

    #[test]
    fn the_folders_of_a_page_are_read_and_written_without_a_prompt() {
        let rules = enclosure::folder_rules(&folders(&["/Users/a/Rapports/".into()], true), Path::new("/espace"));
        assert!(rules.contains(&json!({ "action": "external_directory", "resource": "/Users/a/Rapports/*", "effect": "allow" })));
        assert!(rules.contains(&json!({ "action": "edit", "resource": "/Users/a/Rapports/*", "effect": "allow" })));
    }

    /// Conversation de page : tous les skills d’OpenCode sont refusés ; une autre conversation garde les siens.
    #[test]
    fn a_page_conversation_denies_every_opencode_skill() {
        let page = StartOptions { given_skills_only: true, ..StartOptions::default() };
        assert_eq!(skill_rules_of(&page), vec![json!({ "action": "skill", "resource": "*", "effect": "deny" })]);
        assert!(skill_rules_of(&StartOptions { hands_off: true, ..StartOptions::default() }).is_empty());
        let agent = StartOptions { given_skills_only: true, given_skills: vec!["/espace/skills/meteo".into()], ..StartOptions::default() };
        assert_eq!(skill_rules_of(&agent)[1], json!({ "action": "skill", "resource": "meteo", "effect": "allow" }));
    }

    /// Réponses d’un faux serveur à `session.get`, lues par le vrai client généré.
    async fn session_get(status: u16, payload: Value) -> AppResult<Value> {
        let app = axum::Router::new().fallback(move || async move {
            (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(payload))
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let client = reqwest013::Client::builder().no_proxy().build().unwrap();
        let id: types::SessionId = typed("ses_1").unwrap();
        let result = generated::Client::new_with_client(&url, client).session_get(&id).await;
        server.abort();
        tolerant(result).map_err(|error| api_error(*error))
    }

    #[tokio::test]
    async fn a_response_with_new_fields_is_read() {
        let session = json!({ "data": {
            "id": "ses_1", "projectID": "p", "cost": 0, "title": "essai",
            "tokens": { "input": 1, "output": 1, "reasoning": 0, "cache": { "read": 0, "write": 0 } },
            "model": { "id": "m", "providerID": "opencode", "variant": "high" },
            "time": { "created": 1, "updated": 2, "busy": 1, "idle": 2 },
            "location": { "directory": "/tmp" },
        } });
        let read = session_get(200, session).await.unwrap();
        assert_eq!(read["data"]["model"], json!({ "id": "m", "providerID": "opencode", "variant": "high" }));
        assert_eq!(read["data"]["time"]["busy"], 1);
        // Une erreur reste une erreur.
        let error = session_get(404, json!({ "_tag": "SessionNotFoundError" })).await.unwrap_err();
        assert_eq!(error.message, "La session OpenCode est introuvable.");
        assert!(session_get(404, json!(["introuvable"])).await.is_err());
        assert!(session_get(500, json!({})).await.is_err());
    }

    #[test]
    fn modes_become_session_rules() {
        assert_eq!(permissions(Autonomy::Auto, false, false), Vec::<Value>::new());
        let commands = crate::agents::test_skills::<dyn crate::skills::api::SkillCommands>();
        let skill = skill_rules(commands.as_ref(), &["/espace/skills/relire/scripts/relire.py".to_string()], Path::new("/espace"));
        assert!(skill.iter().all(|rule| rule["action"] == "shell" && rule["effect"] == "allow"));
        assert!(skill.iter().any(|rule| rule["resource"] == "python3 skills/relire/scripts/relire.py *"), "{skill:?}");
        assert!(skill_rules(commands.as_ref(), &[], Path::new("/espace")).is_empty());
        assert_eq!(permissions(Autonomy::Workspace, false, true)[0], rule("external_directory", "deny"));
        assert!(permissions(Autonomy::Workspace, false, true).iter().any(|rule| rule["resource"] == "alfred *" && rule["effect"] == "allow"));
        assert_eq!(permissions(Autonomy::Ask, false, false), vec![rule("external_directory", "ask")]);
        assert_eq!(permissions(Autonomy::Strict, false, false).len(), 4);
        assert!(permissions(Autonomy::Auto, true, false).iter().all(|rule| rule["effect"] == "deny"));
        assert_eq!(asked_paths(&json!({ "resources": ["/a/b/*", "c/.env"] }), "/x"), Some(vec!["/a/b".into(), "/x/c/.env".into()]));
        assert_eq!(asked_paths(&json!({ "resources": ["*"] }), "/x"), None, "commande illisible : le chemin est inconnu");
        assert_eq!(asked_paths(&json!({}), "/x"), None);
        assert_eq!(exchange_rule("/data/echanges/c1/")["resource"], "/data/echanges/c1/*");
        assert_eq!(settings_error("x").detail, Some(json!({ "kind": "settings" })));
    }
}
