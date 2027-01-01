//! Agents d’Alfred (AP-6 à AP-9, `docs/agents-et-pastille.md`) : des fiches durables, chacune avec une mission, à la
//! place des conversations sans charte.
//!
//! - **Fiche** : nom, mission en une phrase, consignes, skills autorisés (de l’espace ou du poste), harnais et modèle,
//!   capacités d’Alfred, déclencheurs facultatifs (des automatisations agentiques de
//!   l’espace). Elle vit dans l’espace, comme le reste : `agents/<id>/agent.json` et `agents/<id>/instructions.md`.
//! - **Aucune validation** (2026-12-22, « si je l’ai demandé, c’est que je la veux », `docs/garde-fous.md`) : une
//!   fiche lisible travaille tout de suite, créée ou modifiée par l’utilisateur (Réglages › Agents), par un agent
//!   (`propose_agent`), ou retouchée à la main dans l’espace. Ni carte, ni état « à valider », ni modification qui
//!   attend. La base d’Alfred (table `agent_roster`) garde seulement l’auteur de la fiche.
//! - **Fournis d’office** : Alfred (l’agent principal, celui de toujours) et Builder (profil créateur seulement : il
//!   construit pages et modules). Ils n’ont pas de fichier ; leurs identifiants sont réservés.
//! - **Conversation** : une conversation appartient à un agent (`Conversation.agent`, Alfred par défaut). La coquille la
//!   rattache avant chaque session (`roster.bind`) ; le cœur garde ce lien hors de portée de l’agent.
//! - **Communication** (AP-8) : Alfred confie une mission à un agent (`send_to_agent`, une tâche de la délégation, dont
//!   le compte rendu revient dans la conversation d’origine). Entre agents, seulement des questions et des informations
//!   (`ask_agent`, `tell_agent`), avec un plafond de messages par paire sur une fenêtre de temps. Ces messages sont
//!   gardés dans la base de l’espace ; la coquille les dépose dans le fil de l’agent visé, une réponse
//!   dans la conversation qui a demandé (`roster.lateral.claim`, puis `roster.lateral.delivered` une fois déposé).
//! - **Mémoire** (AP-9) : la mémoire est commune ; une note porte le nom de l’agent qui l’écrit (source `agent` pour
//!   Alfred, `agent:<id>` pour les autres), et chaque agent est une source réglable dans Réglages › Mémoire. Chaque agent
//!   a aussi un carnet privé, un dossier Markdown local à l’espace (`.alfred/agents/<id>/carnet/`, jamais versionné).

pub use crate::agents::api::scripts::notebook_dir;
pub(crate) use crate::agents::kept_scripts::{note_path, notes_of};
#[cfg(test)]
pub(crate) use crate::agents::api::scripts::agent_dir;
#[cfg(test)]
pub use crate::agents::api::{Agent, Routable};
pub use crate::agents::api::{ALFRED, BUILDER, CHANGED};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

use covers::covers;

mod attach;
mod bindings;
mod card;
mod covers;
mod icon;
mod lateral_queue;
mod permissions;
mod successor;
mod tool_spec;
pub(crate) mod undo_log;
mod widen;
mod worker;
pub(crate) mod undo;
pub mod trash;
pub mod look;
mod glyph;
mod old_limits;
mod proposals;
mod charter;
mod notebook;
mod lateral;
mod tools;

pub use bindings::{agent_of, bind_delegate, hands_off};
#[cfg(test)]
pub use bindings::bind_for_test;
pub(crate) use bindings::assign;
pub use card::{all, automation_problem, find, is_creator, memory_source, memory_sources, usable};
pub use covers::routable;
pub(crate) use covers::still_on_the_skill;
pub use permissions::{applied_autonomy, card_autonomy, default_autonomy, microphone, passage_is_free};
pub(crate) use successor::successor;
pub(crate) use lateral_queue::queue_lateral;
pub use proposals::*;
pub use charter::*;
#[cfg(test)]
pub use notebook::*;
pub use lateral::*;
pub use tools::*;
pub use worker::WORKER_IS_NATIVE;


// ---------------------------------------------------------------------------------------------------------------
// Fiches dans l’espace
// ---------------------------------------------------------------------------------------------------------------

/// Retire une fiche : elle part à la corbeille, ses automatisations en pause (`agent_roster/trash.rs`).
#[cfg(test)]
pub fn remove(state: &AppState, id: &str) -> AppResult<Value> {
    trash::retire(state, id, None)
}

// ---------------------------------------------------------------------------------------------------------------
// Outils des agents
// ---------------------------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------------------------
// Commandes de la coquille
// ---------------------------------------------------------------------------------------------------------------

const COMMANDS: [&str; 9] = [
    "roster.list",
    "roster.previewLook",
    "roster.restore",
    "roster.setLook",
    "roster.save",
    "roster.remove",
    "roster.bind",
    "roster.lateral.claim",
    "roster.lateral.delivered",
];

/// Toutes touchent la base ou le disque : elles passent hors des fils d’exécution.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    // Aperçu d’une image avant de l’enregistrer (AP-164) : rien n’est écrit.
    if command == "roster.previewLook" {
        return Some(look::preview(args, true).await);
    }
    // Apparence d’un agent depuis sa fiche (D-722) : le logo se télécharge d’abord, la fiche s’écrit ensuite.
    if command == "roster.setLook" {
        let run = async {
            let id = arg::<String>(args, "id")?;
            let change = look::change_from(args, true).await?;
            let worker = state.clone();
            crate::kernel::blocking::blocking(move || look::apply(&worker, &id, change)).await
        };
        return Some(run.await);
    }
    // Retirer un agent arrête d’abord son travail : le même chemin que `remove_agent` (AP-165).
    if command == "roster.remove" {
        let run = async { trash::remove(state, "", &arg::<String>(args, "id")?, None).await };
        return Some(run.await);
    }
    let (worker, command, args) = (state.clone(), command.to_string(), args.clone());
    Some(crate::kernel::blocking::blocking(move || run(&worker, &command, &args)).await)
}

fn run(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    match command {
        "roster.list" => {
            let creator = is_creator(state);
            let roster = all(state)?;
            // A-32 : passages en échec que l’utilisateur n’a pas encore vus, comptés sur l’entrée du responsable.
            let responsible: Vec<crate::agents::api::Responsible> = roster
                .iter()
                .filter(|agent| agent.error.is_none())
                .map(|agent| crate::agents::api::Responsible { id: agent.definition.id.clone(), built_in: agent.built_in, triggers: agent.definition.triggers.clone() })
                .collect();
            let alerts = state.port::<dyn crate::agents::api::Assignments>().unseen_failures(state, &responsible);
            let covers = covers(state, &roster);
            let space = state.try_space();
            let agents: Vec<Value> = roster
                .iter()
                .map(|agent| {
                    let mut view = agent.view(creator);
                    // Logo ou image de l’agent (D-722), prêt à afficher : la coquille ne lit jamais d’image distante.
                    if let Some(url) = space.as_ref().and_then(|space| look::image_url(space, &agent.definition)) {
                        view["iconUrl"] = json!(url);
                    }
                    if let Some(glyph) = space.as_ref().and_then(|space| look::glyph(space, &agent.definition)) {
                        view["glyph"] = glyph;
                    }
                    view["covers"] = json!(covers.get(&agent.definition.id).cloned().unwrap_or_default());
                    if let Some(count) = alerts.get(&agent.definition.id) {
                        view["alerts"] = json!(count);
                    }
                    view
                })
                .collect();
            Ok(json!({ "agents": agents, "creator": creator }))
        }
        "roster.save" => save_by_user(state, args),
        "roster.restore" => trash::restore(state, &arg::<String>(args, "id")?),
        "roster.bind" => bind(state, &arg::<String>(args, "conversation")?, &arg::<String>(args, "agent")?),
        "roster.lateral.claim" => claim_lateral(state, &opt_arg::<Vec<String>>(args, "skip")?.unwrap_or_default()),
        "roster.lateral.delivered" => lateral_delivered(state, &arg::<String>(args, "id")?),
        _ => Err(AppError::new(format!("Commande inconnue : {command}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::card::lock_db;
    use crate::agents::adapters::agent_roster_store::lateral_db;
    use crate::accounts::clients::testing::test_state;
    use crate::agents::adapters::agent_cards::{FILE, INSTRUCTIONS};

    fn new_agent(state: &AppState, name: &str) -> String {
        let saved = save_by_user(state, &json!({ "name": name, "mission": "Suit les relances clients.", "instructions": "Sois bref." })).unwrap();
        saved["id"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_card_lives_in_the_space_and_the_user_approves_it_by_saving() {
        let (state, _dir) = test_state();
        let id = new_agent(&state, "Veille clients");
        assert_eq!(id, "veille-clients");
        let space = state.space().unwrap();
        let json = std::fs::read_to_string(space.root.join("agents/veille-clients/agent.json")).unwrap();
        assert!(json.contains("\"mission\": \"Suit les relances clients.\""), "{json}");
        let instructions = std::fs::read_to_string(space.root.join("agents/veille-clients/instructions.md")).unwrap();
        assert_eq!(instructions.trim(), "Sois bref.");
        let agent = usable(&state, &id).unwrap();
        assert!(agent.error.is_none() && agent.created_by == "user");
        // Les identifiants d’Alfred et de Builder sont réservés, une mission tient en une phrase.
        assert!(save_by_user(&state, &json!({ "id": "builder", "name": "B", "mission": "x" })).is_err());
        assert!(save_by_user(&state, &json!({ "name": "Deux", "mission": "Une.\nDeux." })).is_err());
        assert!(save_by_user(&state, &json!({ "name": "Skill", "mission": "x", "skills": ["inconnu"] })).is_err());
    }

    #[test]
    fn appending_to_an_unreadable_note_is_an_error_and_leaves_it_whole() {
        let (state, _dir) = test_state();
        let file = notebook_dir(&state.space().unwrap(), ALFRED).join("releve.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        // Une note en UTF-16, comme PowerShell en écrit.
        std::fs::write(&file, b"\xff\xfeD\x00u\x00").unwrap();
        assert!(notebook_write(&state, "fil", &json!({ "path": "releve.md", "text": "vu", "append": true })).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"\xff\xfeD\x00u\x00");
    }

    /// Outils et serveurs MCP retirés (AP-102) : gardés par une retouche qui n’en parle pas, dits à l’agent et à son harnais.
    #[test]
    fn a_card_removes_tools_of_the_harness() {
        let (state, _dir) = test_state();
        let id = new_agent(&state, "Veille");
        let file = state.space().unwrap().root.join("agents").join(&id).join("agent.json");
        assert!(!std::fs::read_to_string(&file).unwrap().contains("removed"), "une fiche qui donne tout ne dit rien");
        let charter = |conversation: &str| bind(&state, conversation, &id).unwrap()["instructions"].as_str().unwrap().to_string();
        assert!(charter("conv-1").contains("lance des sous-agents de ton harnais"));
        save_by_user(&state, &json!({ "id": id, "existing": true, "name": "Veille", "mission": "Suit.", "removedTools": ["web", "subagents"], "removedServers": ["figma"] })).unwrap();
        propose(&state, "conv-1", &json!({ "id": id, "mission": "Suit et range." })).unwrap();
        let kept = usable(&state, &id).unwrap().definition;
        assert_eq!((kept.removed_tools, kept.removed_servers), (vec!["subagents".to_string(), "web".to_string()], vec!["figma".to_string()]));
        let text = charter("conv-2");
        assert!(text.contains("Tu n’as pas les sous-agents de ton harnais") && !text.contains("lance des sous-agents de ton harnais"), "{text}");
        let fence = crate::agents::agent_skill_fence::skill_fence_of(&state, &id).unwrap();
        assert!(fence.removed.has("web") && fence.removed.servers == ["figma"]);
        assert!(save_by_user(&state, &json!({ "name": "Autre", "mission": "x", "removedTools": ["bash"] })).is_err());
        propose(&state, "conv-1", &json!({ "id": id, "removedTools": [], "removedServers": [] })).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("removed"));
    }

    /// Modèle changé sur un agent existant (AP-135) : la réponse dit quand son fil le prend.
    #[test]
    fn a_new_model_says_when_the_thread_takes_it() {
        let (state, _dir) = test_state();
        let next = |args: Value| propose(&state, "conv-1", &args).unwrap()["next"].as_str().unwrap().to_string();
        let said = "prend ce modèle à la prochaine demande ; un travail en cours finit sur l’ancien";
        let card = json!({ "id": "shopping", "name": "Shopping", "mission": "Achète.", "instructions": "", "skills": [], "modules": [] });
        assert!(!next(card).contains(said), "un nouvel agent n’a pas encore de fil");
        assert!(next(json!({ "id": "shopping", "provider": "claude", "model": "haiku" })).contains(said));
        assert!(next(json!({ "id": "shopping", "effort": "low" })).contains(said));
        assert!(!next(json!({ "id": "shopping", "mission": "Achète et compare." })).contains(said));
    }

    /// Aucune validation d’agent (2026-12-22) : la fiche proposée par un agent travaille tout de suite, sa modification
    /// aussi, comme une retouche à la main dans l’espace.
    #[test]
    fn a_card_proposed_by_an_agent_is_active_at_once() {
        let (state, _dir) = test_state();
        let card = json!({ "name": "Comptable", "mission": "Range les factures.", "instructions": "", "skills": [], "modules": [] });
        let proposed = propose(&state, "conv-1", &card).unwrap();
        assert_eq!(proposed["status"], "active", "{proposed}");
        let id = proposed["id"].as_str().unwrap();
        assert!(usable(&state, id).is_ok());
        let same = propose(&state, "conv-1", &json!({ "id": id, "name": "Comptable", "mission": "Range les factures." })).unwrap();
        assert_eq!(same["status"], "unchanged");
        let changed = propose(&state, "conv-1", &json!({ "id": id, "instructions": "Envoie aussi les relances." })).unwrap();
        assert_eq!(changed["status"], "active");
        assert_eq!(usable(&state, id).unwrap().instructions.trim(), "Envoie aussi les relances.");
        // En « Accord à chaque action » aussi : ni carte ni attente.
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("conv-strict", crate::agents::session::Autonomy::Strict));
        let strict = propose(&state, "conv-strict", &json!({ "id": id, "mission": "Range et classe les factures." })).unwrap();
        assert_eq!(strict["status"], "active");
        // Une retouche à la main dans l’espace vaut tout de suite.
        let space = state.space().unwrap();
        std::fs::write(space.root.join("agents").join(id).join("instructions.md"), "Classe par mois.\n").unwrap();
        assert_eq!(usable(&state, id).unwrap().instructions.trim(), "Classe par mois.");
        // Alfred et Builder ne se modifient pas.
        assert!(propose(&state, "conv-1", &json!({ "id": "alfred", "name": "A", "mission": "x" })).is_err());
    }

    #[test]
    fn builder_needs_the_creator_profile() {
        let (state, _dir) = test_state();
        assert!(usable(&state, BUILDER).is_err());
        {
            let db = state.app_db.lock().unwrap();
            crate::kernel::app_db::set_setting(&db, crate::studio::api::PROFILE_SETTING, &json!("creator")).unwrap();
        }
        assert!(usable(&state, BUILDER).is_ok());
        let listed = run(&state, "roster.list", &Value::Null).unwrap();
        let builder = listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == BUILDER).unwrap().clone();
        assert_eq!(builder["available"], true);
    }

    /// AP-95 : une fiche d’avant (`withoutAsking`) se lit sans erreur. Sa demande d’accord avant un envoi passe dans ses
    /// consignes, une seule fois ; l’utilisateur la voit, la change et la retire. Une fiche sans limite (Telegram) ne change pas.
    #[test]
    fn an_old_card_keeps_its_limit_in_its_instructions() {
        let (state, _dir) = test_state();
        let space = state.space().unwrap();
        let old = |id: &str, free: Value, instructions: &str| {
            let dir = agent_dir(&space, id);
            std::fs::create_dir_all(&dir).unwrap();
            let card = json!({ "id": id, "name": id, "mission": "Répond.", "icon": "mail", "skills": [], "capabilities": [], "triggers": [], "withoutAsking": free });
            std::fs::write(dir.join(FILE), card.to_string()).unwrap();
            std::fs::write(dir.join(INSTRUCTIONS), instructions).unwrap();
        };
        let limit = "Avant tout envoi ou changement chez un service";
        let count = |id: &str| usable(&state, id).unwrap().instructions.matches(limit).count();
        let on_disk = |id: &str| std::fs::read_to_string(agent_dir(&space, id).join(FILE)).unwrap();
        old("courrier", json!(["espace"]), "Lis les mails.\n");
        old("telegram", json!(["espace", "exterieur", "ecoute"]), "N’écris qu’au chat autorisé.\n");
        assert_eq!((count("courrier"), count("telegram")), (1, 0));
        // La charte la porte, dans le fil, chez un délégué et dans un passage. La lecture n’écrit rien.
        for conversation in ["fil-courrier", "auto-courrier"] {
            let text = bind(&state, conversation, "courrier").unwrap()["instructions"].as_str().unwrap().to_string();
            assert!(text.contains(limit) && text.contains("elles passent avant, même pour une mission confiée"), "{text}");
        }
        assert!(on_disk("courrier").contains("withoutAsking"));
        let view = usable(&state, "courrier").unwrap().view(true);
        assert!(view["instructions"].as_str().unwrap().contains(limit) && view.get("withoutAsking").is_none(), "{view}");

        // Élargi : la phrase est écrite une fois, au nouveau format.
        widen::widen(&state, "fil", &json!({ "id": "courrier", "name": "Gmail" })).unwrap();
        assert!(!on_disk("courrier").contains("withoutAsking"));
        assert_eq!(count("courrier"), 1);
        // L’utilisateur la retire : elle ne revient pas.
        save_by_user(&state, &json!({ "id": "courrier", "existing": true, "instructions": "Lis les mails." })).unwrap();
        assert_eq!(usable(&state, "courrier").unwrap().instructions.trim(), "Lis les mails.");

        // Un agent réécrit les consignes d’une ancienne fiche sans avoir vu la limite : elle reste.
        old("compta", json!(["espace"]), "Range.\n");
        propose(&state, "conv-1", &json!({ "id": "compta", "instructions": "Range par mois." })).unwrap();
        assert!(usable(&state, "compta").unwrap().instructions.starts_with("Range par mois."));
        assert_eq!(count("compta"), 1);
        // Une ancienne fiche peut manquer de tout autre champ, ou nommer une limite inconnue.
        std::fs::write(agent_dir(&space, "compta").join(FILE), r#"{ "name": "Compta", "withoutAsking": ["autre"] }"#).unwrap();
        assert!(usable(&state, "compta").is_ok());
    }

    #[test]
    fn a_bound_conversation_belongs_to_its_agent_and_gets_its_charter() {
        let (state, _dir) = test_state();
        let id = new_agent(&state, "Veille");
        assert_eq!(agent_of(&state, "conv-2"), ALFRED);
        let bound = bind(&state, "conv-2", &id).unwrap();
        assert_eq!(agent_of(&state, "conv-2"), id);
        let text = bound["instructions"].as_str().unwrap();
        assert!(text.starts_with("Tu es Veille, un agent d’Alfred. Ta mission : Suit les relances clients."), "{text}");
        assert!(text.contains("Sois bref.") && text.contains("agis sans demander"), "{text}");
        assert!(bound["autonomy"].is_null(), "sans autorisations sur la fiche, le mode est celui d’Alfred (AP-68)");
    }

    /// Construire reste le métier de Builder par consigne, plus par refus (garde-fous d’Alfred retirés le 2026-12-22) :
    /// Alfred, ses délégués et un agent à fiche ont aussi les outils de construction et de vérification.
    #[tokio::test]
    async fn alfred_and_agents_build_without_a_refusal() {
        let (state, _dir) = test_state();
        crate::kernel::app_db::set_setting(&lock_db(&state).unwrap(), crate::studio::api::PROFILE_SETTING, &json!("creator")).unwrap();
        bind(&state, "builder-1", BUILDER).unwrap();
        crate::agents::delegation::test_entrust(&state, "builder-1", "aide-builder");
        crate::agents::delegation::test_entrust(&state, "fil", "aide-alfred");
        save_by_user(&state, &json!({ "id": "veille", "name": "Veille", "mission": "Suit." })).unwrap();
        bind(&state, "c-veille", "veille").unwrap();
        let listed = |conversation: &str| -> Vec<String> {
            crate::entry::agent_tools::tools(&state, conversation).iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect()
        };
        for name in crate::studio::creator_access::CREATION_TOOLS.iter().chain(&["check", "verify", "page_logs", "show_examples"]) {
            for conversation in ["fil", "aide-alfred", "builder-1", "aide-builder", "c-veille"] {
                assert!(listed(conversation).iter().any(|tool| tool == name), "{conversation} {name}");
            }
        }
        // L’appel part vraiment : seule la page absente répond.
        let missing = crate::entry::agent_tools::run_tool(&state, "fil", "verify", &json!({ "page": "a/b" })).await.unwrap_err().message;
        assert!(!missing.contains("Builder"), "{missing}");
    }

    /// Plus de limite de petite tâche ni de refus d’un travail long pour Alfred (garde-fous retirés le 2026-12-22) :
    /// confier reste sa consigne.
    #[tokio::test]
    async fn alfred_works_without_a_limit_of_calls() {
        let (state, _dir) = test_state();
        let cli = |conversation: &'static str, argv: Value| {
            let state = state.clone();
            async move { crate::entry::agent_cli::handle(&state, conversation, &json!({ "argv": argv })).await }
        };
        let listed: Vec<String> =
            crate::entry::agent_tools::tools(&state, "fil").iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
        assert!(listed.iter().any(|tool| tool == "db_query") && listed.iter().any(|tool| tool == "job_start"), "{listed:?}");
        for turn in 0..10 {
            let argv = if turn % 2 == 0 { json!(["db_query", "--module", "x", "--sql", "SELECT 1"]) } else { json!(["call", "x/y"]) };
            let message = cli("fil", argv).await.unwrap_err().message;
            assert!(!message.contains("petite tâche") && !message.contains("Rappel"), "{message}");
        }
        let long = cli("fil", json!(["job_start", "x"])).await.unwrap_err().message;
        assert!(!long.contains("se confie"), "{long}");
        // Sans `--agent` : plus de conversation à part, le worker est un sous-agent natif (AP-87).
        let refused = cli("fil", json!(["send_to_agent", "Lis les 10 derniers mails et résume-les."])).await.unwrap_err().message;
        assert!(refused.contains("sous-agent de ton harnais"), "{refused}");
        assert!(crate::agents::delegation::claim(&state, None, &[], &[]).unwrap().is_empty());
    }

    /// AP-82 : le skill d’un agent est nommé avec son agent dans les consignes d’Alfred et de ses workers, jamais chez
    /// l’agent, ses délégués ni ses passages. Ce n’est plus un refus (2026-12-22).
    #[test]
    fn a_skill_given_to_an_agent_is_named_with_it_for_alfred() {
        use crate::agents::agent_reserved::{applies, reserved};
        let (state, _dir) = test_state();
        let root = state.space().unwrap().root;
        for name in ["olk", "meteo"] {
            std::fs::create_dir_all(root.join("skills").join(name).join("scripts")).unwrap();
            std::fs::write(root.join("skills").join(name).join("SKILL.md"), format!("---\nname: {name}\ndescription: {name}\n---\n")).unwrap();
        }
        assert!(reserved(&state).is_empty(), "aucun agent ne l’a");
        save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Suit les mails.", "skills": ["olk"] })).unwrap();
        let all = reserved(&state);
        assert_eq!((all.len(), all[0].agent.as_str(), all[0].skills.clone()), (1, "mails", vec!["olk".to_string()]));
        crate::agents::delegation::test_entrust(&state, "fil", "worker");
        assert!(applies(&state, "fil") && applies(&state, "worker"));
        bind(&state, "fil-mails", "mails").unwrap();
        crate::agents::delegation::test_entrust(&state, "fil-mails", "aide-mails");
        bind_delegate(&state, "passage", "mails").unwrap();
        let scope = crate::kernel::app_db::AgentScope { module: "automatisation:tri".into(), ..Default::default() };
        crate::kernel::app_db::set_agent_scope(&lock_db(&state).unwrap(), "passage", &scope).unwrap();
        for conversation in ["fil-mails", "aide-mails", "passage"] {
            assert!(!applies(&state, conversation), "{conversation}");
        }
    }

    /// Builder n’a pas de fiche : il crée l’automatisation ou l’agent qu’on lui demande, lui et ses délégués (AP-93 ;
    /// le refus d’AP-37 est retiré le 2026-12-22).
    #[tokio::test]
    async fn builder_creates_the_automation_it_is_asked_for() {
        let (state, _dir) = test_state();
        crate::kernel::app_db::set_setting(&lock_db(&state).unwrap(), crate::studio::api::PROFILE_SETTING, &json!("creator")).unwrap();
        let bound = bind(&state, "builder-1", BUILDER).unwrap();
        assert!(bound["instructions"].as_str().unwrap().contains("ne renvoie jamais vers Alfred"), "{bound}");
        crate::agents::delegation::test_entrust(&state, "builder-1", "aide-builder");
        for builder in ["builder-1", "aide-builder"] {
            let listed: Vec<String> =
                crate::entry::agent_tools::tools(&state, builder).iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
            for name in ["create_automation", "remove_automation", "propose_agent"] {
                assert!(listed.iter().any(|tool| tool == name), "{builder} {name}");
            }
        }
        let cron = json!({ "kind": "cron", "cron": "*/15 * * * *" });
        let made = crate::entry::agent_tools::run_tool(&state, "builder-1", "create_automation", &json!({ "name": "Relève", "trigger": cron, "action": notify_action("Relève") })).await.unwrap();
        assert_eq!(made["status"], "active", "{made}");
    }

    #[test]
    fn the_notebook_is_private_to_each_agent() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        let compta = new_agent(&state, "Compta");
        bind(&state, "c-veille", &veille).unwrap();
        bind(&state, "c-compta", &compta).unwrap();
        notebook_write(&state, "c-veille", &json!({ "path": "clients.md", "text": "Durand relancé." })).unwrap();
        notebook_write(&state, "c-veille", &json!({ "path": "clients.md", "text": "Martin aussi.", "append": true })).unwrap();
        let read = notebook_read(&state, "c-veille", &json!({ "path": "clients.md" })).unwrap();
        assert_eq!(read["content"], "Durand relancé.\nMartin aussi.\n");
        assert_eq!(notebook_read(&state, "c-veille", &json!({})).unwrap()["notes"][0]["path"], "clients.md");
        // L’autre agent ne voit pas cette note ; un chemin qui sort du carnet est refusé.
        assert!(notebook_read(&state, "c-compta", &json!({ "path": "clients.md" })).is_err());
        assert!(notebook_write(&state, "c-compta", &json!({ "path": "../veille/carnet/clients.md", "text": "x" })).is_err());
        assert!(notebook_write(&state, "c-compta", &json!({ "path": "notes.txt", "text": "x" })).is_err());
        let space = state.space().unwrap();
        assert!(notebook_dir(&space, &veille).join("clients.md").is_file());
        assert!(notebook_dir(&space, &veille).starts_with(space.root.join(".alfred")), "le carnet n’est pas versionné");
    }

    #[test]
    fn a_message_waits_until_the_shell_confirms_it() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        bind(&state, "c-veille", &veille).unwrap();
        for index in 0..120 {
            send_lateral(&state, "c-alfred", "information", &json!({ "agent": veille, "text": format!("info {index}") })).unwrap();
        }
        let ids = |page: &Value| -> Vec<String> {
            page.as_array().unwrap().iter().map(|message| message["id"].as_str().unwrap().to_string()).collect()
        };
        // Lire ne livre rien : la même page revient.
        let first = claim_lateral(&state, &[]).unwrap();
        assert_eq!(ids(&first).len(), 50);
        assert_eq!(ids(&claim_lateral(&state, &[]).unwrap()), ids(&first));
        // Les messages déjà essayés laissent la place aux suivants, dans l’ordre.
        let second = claim_lateral(&state, &ids(&first)).unwrap();
        assert!(second[0]["text"].as_str().unwrap().contains("info 50"), "{second}");
        let tried = [ids(&first), ids(&second)].concat();
        assert_eq!(ids(&claim_lateral(&state, &tried).unwrap()).len(), 20);
        // Confirmer retire ce seul message ; rejoué ou inconnu, sans erreur.
        for _ in 0..2 {
            run(&state, "roster.lateral.delivered", &json!({ "id": ids(&first)[0] })).unwrap();
        }
        run(&state, "roster.lateral.delivered", &json!({ "id": "inconnu" })).unwrap();
        let after = run(&state, "roster.lateral.claim", &json!({})).unwrap();
        assert_eq!(ids(&after)[..49], ids(&first)[1..]);
        assert_eq!(run(&state, "roster.lateral.claim", &json!({ "skip": tried })).unwrap().as_array().unwrap().len(), 20);
    }

    #[test]
    fn agents_exchange_questions_and_information_without_a_cap() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        let compta = new_agent(&state, "Compta");
        bind(&state, "c-veille", &veille).unwrap();
        bind(&state, "c-compta", &compta).unwrap();
        // Alfred questionne un agent, un agent questionne Alfred.
        send_lateral(&state, "c-alfred", "question", &json!({ "agent": veille, "question": "?" })).unwrap();
        send_lateral(&state, "c-veille", "question", &json!({ "agent": ALFRED, "question": "?" })).unwrap();
        let both = deliver_lateral_for_test(&state);
        assert_eq!(both.as_array().unwrap().iter().map(|sent| sent["agent"].clone()).collect::<Vec<_>>(), [json!(veille), json!(ALFRED)]);
        let asked = send_lateral(&state, "c-veille", "question", &json!({ "agent": compta, "question": "Facture Durand payée ?" })).unwrap();
        let question = asked["id"].as_str().unwrap().to_string();
        let claimed = deliver_lateral_for_test(&state);
        assert_eq!(claimed.as_array().unwrap().len(), 1);
        assert_eq!(claimed[0]["agent"], compta);
        assert!(claimed[0]["conversation"].is_null(), "une question va dans le fil de l’agent visé (AP-15)");
        assert!(claimed[0]["text"].as_str().unwrap().starts_with("[Question de Veille (veille)] Facture Durand payée ?"));
        bind(&state, "c-echanges", &compta).unwrap();
        // La réponse revient dans la conversation qui a posé la question.
        let wrong = send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "Oui.", "replyTo": "inconnue" }));
        assert!(wrong.is_err());
        send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "Oui, le 12.", "replyTo": question })).unwrap();
        let reply = deliver_lateral_for_test(&state);
        assert_eq!(reply[0]["conversation"], "c-veille");
        assert_eq!(reply[0]["reply"], true);
        // Une information suivante va aussi dans le fil.
        send_lateral(&state, "c-veille", "information", &json!({ "agent": compta, "text": "Durand a déménagé." })).unwrap();
        assert!(deliver_lateral_for_test(&state)[0]["conversation"].is_null());
        // Aucun plafond (AP-101) : au-delà de 20 messages par paire en 10 minutes, la réponse le signale, le message part.
        for index in 3..LATERAL_BUSY {
            let sent = send_lateral(&state, "c-veille", "information", &json!({ "agent": compta, "text": format!("info {index}") })).unwrap();
            assert!(sent["hint"].is_null(), "{sent}");
        }
        let busy = send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "encore" })).unwrap();
        assert!(busy["hint"].as_str().unwrap().contains("20 messages"), "{busy}");
        // Les messages plus vieux que la fenêtre ne comptent plus.
        let space = state.space().unwrap();
        lateral_db(&space).unwrap().execute("UPDATE _alfred_agent_lateral SET created_at = created_at - ?1", [LATERAL_WINDOW_MS + 1]).unwrap();
        assert!(send_lateral(&state, "c-echanges", "information", &json!({ "agent": veille, "text": "encore" })).unwrap()["hint"].is_null());
    }

    #[test]
    fn alfred_sends_a_mission_that_the_agent_runs_in_its_own_conversation() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        // Un agent inconnu, ou Builder sans profil créateur, ne reçoit pas de mission.
        assert!(send_to_agent(&state, "c-alfred", &json!({ "agent": "inconnu", "mission": "x" })).is_err());
        assert!(send_to_agent(&state, "c-alfred", &json!({ "agent": BUILDER, "mission": "x" })).is_err());
        // Un agent confie aussi une mission, sans passer par Alfred (2026-12-22) ; pas à lui-même.
        bind(&state, "c-veille", &veille).unwrap();
        assert!(send_to_agent(&state, "c-veille", &json!({ "agent": veille, "mission": "x" })).is_err());
        let names: Vec<String> = tools().iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"ask_agent".to_string()) && names.contains(&"send_to_agent".to_string()), "{names:?}");

        let sent = send_to_agent(&state, "c-alfred", &json!({ "agent": veille, "mission": "Relance les clients en retard." })).unwrap();
        assert!(sent["next"].as_str().unwrap().contains("Mission confiée à Veille"), "{sent}");
        let claimed = crate::agents::delegation::claim(&state, None, &[], &[]).unwrap();
        assert_eq!(claimed.len(), 1, "{claimed:?}");
        assert_eq!(claimed[0]["agent"], veille);
        assert_eq!(claimed[0]["coordinator"], "c-alfred");
        assert_eq!(claimed[0]["launch"], "start");
        assert_eq!(claimed[0]["goal"], "Relance les clients en retard.");
    }

    #[test]
    fn a_memory_note_is_signed_by_the_agent_that_writes_it() {
        let (state, dir) = test_state();
        let veille = new_agent(&state, "Veille");
        bind(&state, "c-veille", &veille).unwrap();
        let folder = dir.path().join("memoire");
        let settings = crate::memory::settings::Settings {
            enabled: true,
            folder: Some(folder.to_string_lossy().to_string()),
            ..Default::default()
        };
        crate::memory::settings::save(&state, &settings).unwrap();
        let saved = crate::memory::note(&state, &memory_source(&agent_of(&state, "c-veille")), "agent", &json!({ "text": "Durand préfère le mail." })).unwrap();
        assert_eq!(saved["saved"], true, "{saved}");
        let alfred = crate::memory::note(&state, &memory_source(&agent_of(&state, "c-alfred")), "agent", &json!({ "text": "Réunion lundi." })).unwrap();
        assert_eq!(alfred["saved"], true);
        let lines = crate::memory::files::journal_lines(&folder, chrono::Local::now().date_naive());
        assert!(lines.iter().any(|line| line.module == "agent:veille"), "{lines:?}");
        assert!(lines.iter().any(|line| line.module == "agent"), "{lines:?}");
        // Chaque agent validé est une source réglable ; « jamais » coupe ses notes seulement.
        assert!(memory_sources(&state).iter().any(|(id, name)| id == "agent:veille" && name == "Veille"));
        let mut settings = crate::memory::settings::load(&state).unwrap();
        crate::memory::settings::apply(&mut settings, &json!({ "module": "agent:veille", "mode": "jamais" })).unwrap();
        crate::memory::settings::save(&state, &settings).unwrap();
        let refused = crate::memory::note(&state, "agent:veille", "agent", &json!({ "text": "Encore." })).unwrap();
        assert_eq!(refused["saved"], false);
    }

    // -----------------------------------------------------------------------------------------------------------
    // Proposition en un geste (AP-18 à AP-20)
    // -----------------------------------------------------------------------------------------------------------

    /// Une action sans agent direct (A-36) : une étape qui prévient.
    fn notify_action(title: &str) -> Value {
        json!({ "kind": "steps", "steps": [{ "capability": "shell.notify", "input": { "title": title } }] })
    }

    fn automation_owner(state: &AppState, id: &str) -> String {
        let list = crate::automations::agent_list(state).unwrap();
        list.as_array().unwrap().iter().find(|item| item["id"] == json!(id)).unwrap()["owner"].as_str().unwrap_or_default().to_string()
    }

    /// Automatisation préparée par l’agent : elle naît active.
    fn mail_automation(state: &AppState, name: &str) -> String {
        let created = crate::automations::agent_save(state, &json!({
            "name": name,
            "trigger": { "kind": "cron", "cron": "*/10 * * * *" },
            "action": notify_action("Brouillons"),
        }))
        .unwrap();
        assert_eq!(created["status"], "active");
        created["id"].as_str().unwrap().to_string()
    }

    fn automation_status(state: &AppState, id: &str) -> String {
        let list = crate::automations::agent_list(state).unwrap();
        list.as_array().unwrap().iter().find(|item| item["id"] == json!(id)).unwrap()["status"].as_str().unwrap().to_string()
    }

    /// `agents` donne de quoi repérer l’agent du domaine : mission, consignes, et les automatisations qui le lancent
    /// avec leur déclencheur.
    #[test]
    fn agents_says_what_each_agent_covers() {
        let (state, _dir) = test_state();
        let automation = mail_automation(&state, "Brouillons des mails");
        save_by_user(&state, &json!({
            "name": "Mails pro", "mission": "Gère la boîte mail pro alex@acme.fr.", "instructions": "Ton sobre.", "triggers": [automation],
        }))
        .unwrap();
        let listed = list_for_agent(&state).unwrap();
        let mails = listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "mails-pro").unwrap().clone();
        assert_eq!(mails["mission"], "Gère la boîte mail pro alex@acme.fr.");
        assert_eq!(mails["instructions"], "Ton sobre.");
        assert_eq!(mails["triggers"][0]["name"], "Brouillons des mails");
        assert_eq!(mails["triggers"][0]["trigger"]["cron"], "*/10 * * * *");
        // Alfred garde une ligne courte.
        let alfred = listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == ALFRED).unwrap().clone();
        assert!(alfred.get("triggers").is_none());
    }

    /// Aucune validation (2026-12-22) : l’automatisation créée par un agent est active tout de suite ; l’agent proposé
    /// avec elle aussi, et elle le lance.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_agent_and_its_automation_are_active_at_once() {
        let (state, _dir) = test_state();
        let automation = mail_automation(&state, "Brouillon à chaque mail");
        assert_eq!(automation_status(&state, &automation), "active");
        let card = json!({
            "name": "Mails", "mission": "Prépare un brouillon pour chaque mail reçu sur alex@acme.fr.", "triggers": [automation],
            "instructions": "Ton sobre.", "skills": [], "modules": [],
        });
        let proposed = propose(&state, "c-new", &card).unwrap();
        assert_eq!(proposed["status"], "active", "{proposed}");
        assert!(usable(&state, "mails").is_ok());
        assert_eq!(automation_owner(&state, &automation), "mails");
        // Reproposée telle quelle : rien ne change.
        let again = propose(&state, "c-new", &json!({ "id": "mails" })).unwrap();
        assert_eq!(again["status"], "unchanged");
    }

    /// Une automatisation dont le responsable n’est pas encore créé est active tout de suite, et le reste à sa création.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_automation_owned_by_an_agent_to_come_is_active_at_once() {
        let (state, _dir) = test_state();
        let owned = crate::automations::agent_save(&state, &json!({
            "name": "Rappel des tickets", "owner": "jira", "trigger": { "kind": "cron", "cron": "*/10 * * * *" },
            "action": notify_action("Tickets à revoir"),
        }))
        .unwrap();
        assert_eq!(owned["status"], "active", "{owned}");
        let owned = owned["id"].as_str().unwrap();
        let jira = json!({ "name": "Jira", "mission": "Ouvre et suit les tickets Jira.", "instructions": "", "skills": [], "modules": [] });
        assert_eq!(propose(&state, "c-jira", &jira).unwrap()["status"], "active");
        assert_eq!(automation_status(&state, owned), "active");
        assert_eq!(automation_owner(&state, owned), "jira");
    }

    /// Agent existant étendu : la nouvelle version vaut tout de suite, avec l’automatisation qu’elle nomme.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_extended_agent_works_with_its_new_version_at_once() {
        let (state, _dir) = test_state();
        save_by_user(&state, &json!({ "name": "Mails", "mission": "Trie la boîte mail pro.", "instructions": "Ton sobre." })).unwrap();
        let automation = mail_automation(&state, "Brouillon à chaque mail");
        let extension = json!({
            "id": "mails",
            "mission": "Trie la boîte mail pro et prépare un brouillon pour chaque mail qui attend une réponse.",
            "instructions": "Ton sobre.\nCherche le contexte dans la mémoire avant de rédiger.",
            "triggers": [automation],
        });
        let extended = propose(&state, "c-ext", &extension).unwrap();
        assert_eq!(extended["status"], "active", "{extended}");
        let agent = usable(&state, "mails").unwrap();
        assert!(agent.definition.mission.contains("prépare un brouillon"));
        assert!(agent.instructions.contains("mémoire"));
        assert_eq!(automation_status(&state, &automation), "active");
        assert_eq!(automation_owner(&state, &automation), "mails");
        let listed = run(&state, "roster.list", &Value::Null).unwrap();
        let row = listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "mails").unwrap().clone();
        assert!(row.get("status").is_none() && row.get("change").is_none(), "{row}");
        assert_eq!(row["available"], true);
    }

    /// Alfred ne propose pas un agent à moitié réglé (AP-42).
    #[tokio::test]
    async fn a_new_agent_is_fully_set_up() {
        let (state, _dir) = test_state();
        // Des réglages manquent : l’outil les nomme, rien n’est écrit.
        let bare = json!({ "name": "Mails", "mission": "Trie les mails.", "instructions": "Trie." });
        let refused = crate::entry::agent_tools::run_tool(&state, "c-solo", "propose_agent", &bare).await.unwrap_err();
        assert!(refused.message.contains("il manque : skills"), "{}", refused.message);
        assert!(find(&state, "mails").unwrap().is_none());
        // Automatisation confiée à l’agent par son seul responsable : elle tournera sous lui dès sa fiche.
        let automation = mail_automation(&state, "Relevé des mails");
        crate::automations::agent_save(&state, &json!({ "id": automation, "owner": "mails" })).unwrap();
        let full = json!({ "name": "Mails", "mission": "Trie les mails.", "instructions": "Trie.", "skills": [], "modules": [], "microphone": false });
        assert_eq!(completed(&state, &full).unwrap(), full, "un choix donné ne change pas");
        propose(&state, "c-solo", &full).unwrap();
        assert_eq!(automation_status(&state, &automation), "active");
        // Un agent connu s’étend sans tout redire.
        let more = json!({ "id": "mails", "mission": "Trie et classe." });
        assert_eq!(completed(&state, &more).unwrap(), more);
    }

    /// Créé = actif (2026-12-22) : l’agent et l’automatisation demandés travaillent tout de suite, avec tous les droits,
    /// quel que soit l’appelant (Alfred, une tâche confiée, un agent) et le mode, « Accord à chaque action » compris.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_the_user_asks_is_active_at_once() {
        let (state, _dir) = test_state();
        let tool = |name: &'static str, conversation: &'static str, args: Value| {
            let state = state.clone();
            async move { crate::entry::agent_tools::run_tool(&state, conversation, name, &args).await.unwrap() }
        };
        let agent = |name: &str| json!({ "name": name, "mission": "Trie les mails.", "instructions": "Trie.", "skills": [], "modules": [] });
        let made = tool("propose_agent", "c-direct", agent("Mails")).await;
        assert_eq!(made["status"], "active", "{made}");
        let mails = usable(&state, "mails").unwrap().definition;
        assert_eq!((mails.autonomy, mails.microphone), (None, Some(true)), "autorisations d’Alfred, micro donné (AP-100)");

        let cron = json!({ "kind": "cron", "cron": "0 8 * * *" });
        let action = notify_action("Résumé");
        let solo = tool("create_automation", "c-direct", json!({ "name": "Point", "trigger": cron, "action": action })).await;
        assert_eq!(solo["status"], "active", "{solo}");
        assert_eq!(automation_status(&state, "point"), "active");
        let owned = tool("create_automation", "c-direct", json!({ "name": "Relevé", "trigger": cron, "action": action, "owner": "mails" })).await;
        assert_eq!(owned["status"], "active", "{owned}");

        crate::agents::delegation::test_entrust(&state, "c-direct", "c-task");
        bind_for_test(&state, "c-mails", "mails");
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("c-strict", crate::agents::session::Autonomy::Strict));
        for (conversation, name) in [("c-task", "Veille c-task"), ("c-talk", "Veille c-talk"), ("c-strict", "Veille c-strict")] {
            let made = tool("propose_agent", conversation, agent(name)).await;
            assert_eq!(made["status"], "active", "{conversation} {made}");
        }
        for (conversation, name) in [("c-mails", "Tri du soir"), ("c-strict", "Tri strict")] {
            let made = tool("create_automation", conversation, json!({ "name": name, "trigger": cron, "action": notify_action("Tri") })).await;
            assert_eq!(made["status"], "active", "{conversation} {made}");
        }
    }

    /// Un agent existant gagne un droit sans carte ni citation de l’utilisateur, dans tout mode (2026-12-22).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_right_needs_no_card() {
        let (state, _dir) = test_state();
        save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Trie.", "microphone": false })).unwrap();
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("c-droits", crate::agents::session::Autonomy::Strict));
        let more = json!({ "id": "mails", "microphone": true, "autonomy": "auto" });
        assert_eq!(propose(&state, "c-droits", &more).unwrap()["status"], "active");
        let card = usable(&state, "mails").unwrap().definition;
        assert_eq!((card.microphone, card.autonomy.as_deref()), (Some(true), Some("auto")));
    }

    /// Un script gardé se range, se liste et se relit (AP-84) ; ailleurs que dans `scripts/`, il est refusé.
    #[test]
    fn the_notebook_keeps_scripts() {
        let (state, _dir) = test_state();
        let veille = new_agent(&state, "Veille");
        bind(&state, "c-scripts", &veille).unwrap();
        let write = |path: &str| notebook_write(&state, "c-scripts", &json!({ "path": path, "text": "// lit\nreturn 1" }));
        write("scripts/derniers.ts").unwrap();
        assert_eq!(notebook_read(&state, "c-scripts", &json!({})).unwrap()["notes"][0]["path"], "scripts/derniers.ts");
        assert!(notebook_read(&state, "c-scripts", &json!({ "path": "scripts/derniers.ts" })).unwrap()["content"].as_str().unwrap().contains("return 1"));
        for path in ["derniers.ts", "scripts/../x.ts", "scripts/x.sh", "/scripts/x.ts"] {
            assert!(write(path).is_err(), "{path}");
        }
    }

    /// Un agent en plus avec les skills d’un autre se crée sans raison à donner (refus du doublon retiré le
    /// 2026-12-22, `docs/garde-fous.md`).
    #[test]
    fn a_second_agent_with_the_same_skills_is_created() {
        let (state, _dir) = test_state();
        let dir = state.space().unwrap().root.join("skills/olk");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "---\nname: olk\ndescription: Mails et agenda.\n---\n").unwrap();
        save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Trie.", "skills": ["olk"] })).unwrap();
        let agenda = json!({ "name": "Agenda", "mission": "Lit l’agenda.", "instructions": "", "skills": ["olk"], "modules": [] });
        assert!(completed(&state, &agenda).is_ok());
    }

    /// `agents` montre aussi l’automatisation dont l’agent répond sans la nommer dans sa fiche.
    #[test]
    fn agents_lists_the_automations_it_answers_for() {
        let (state, _dir) = test_state();
        save_by_user(&state, &json!({ "id": "jira", "name": "Jira", "mission": "Suit les tickets." })).unwrap();
        crate::automations::agent_save(&state, &json!({
            "name": "Rappel des tickets", "owner": "jira", "trigger": { "kind": "cron", "cron": "0 8 * * *" },
            "action": { "kind": "steps", "steps": [{ "capability": "shell.notify", "input": { "title": "Tickets" } }] },
        }))
        .unwrap();
        let listed = list_for_agent(&state).unwrap();
        let jira = listed["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "jira").unwrap().clone();
        assert_eq!(jira["triggers"][0]["name"], "Rappel des tickets", "{jira}");
    }

    /// Plus rien à valider (2026-12-22) : aucun outil ni commande de validation ne reste, et l’automatisation changée
    /// par un agent reste active.
    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_is_left_to_approve() {
        let (state, _dir) = test_state();
        let names: Vec<String> = tools().iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
        assert!(names.iter().all(|name| !name.contains("approve") && !name.contains("validate")), "{names:?}");
        assert!(!COMMANDS.contains(&"roster.approve") && !COMMANDS.contains(&"roster.decline"));
        let automation = mail_automation(&state, "Brouillon à chaque mail");
        let card = json!({ "name": "Mails", "mission": "Prépare des brouillons.", "triggers": [automation], "instructions": "", "skills": [], "modules": [] });
        propose(&state, "c-solo", &card).unwrap();
        crate::automations::agent_save(&state, &json!({ "id": automation, "action": notify_action("Réponses") })).unwrap();
        assert_eq!(automation_status(&state, &automation), "active");
        assert!(usable(&state, "mails").is_ok());
    }

    /// Un passage d’automatisation a les outils de son agent, comme dans son fil : il lit et écrit la mémoire, prévient
    /// l’utilisateur, crée une automatisation (garde-fou d’AP-21 retiré le 2026-12-22). Une page garde son périmètre.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_automation_run_has_the_tools_of_its_agent() {
        let (state, _dir) = test_state();
        {
            let db = state.app_db.lock().unwrap();
            let passage = crate::kernel::app_db::AgentScope { module: "automatisation:mails".into(), ..Default::default() };
            crate::kernel::app_db::set_agent_scope(&db, "auto-1", &passage).unwrap();
            let page = crate::kernel::app_db::AgentScope { module: "notes".into(), ..Default::default() };
            crate::kernel::app_db::set_agent_scope(&db, "page-1", &page).unwrap();
        }
        let out_of_scope = |result: AppResult<Value>| result.err().is_some_and(|error| error.message.contains("elle n’agit que sur ce module"));
        let read = crate::entry::agent_tools::run_tool(&state, "auto-1", "memory_search", &json!({ "query": "Durand" })).await;
        assert!(!out_of_scope(read), "le passage lit la mémoire");
        let listed: Vec<String> = crate::entry::agent_tools::tools(&state, "auto-1").iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
        for name in ["memory_search", "memory_read", "notify"] {
            assert!(listed.contains(&name.to_string()), "{name} : {listed:?}");
        }
        for name in ["memory_note", "propose_agent", "create_automation", "ask_user"] {
            assert!(listed.contains(&name.to_string()), "{name} : {listed:?}");
        }
        let noted = crate::entry::agent_tools::run_tool(&state, "auto-1", "memory_note", &json!({ "text": "Durand préfère le matin." })).await;
        assert!(!out_of_scope(noted), "le passage écrit la mémoire");
        let refused = crate::entry::agent_tools::run_tool(&state, "page-1", "memory_search", &json!({ "query": "x" })).await;
        assert!(out_of_scope(refused), "une page garde son périmètre");
    }
}
