//! La charte d’un agent : ce qu’il apprend quand une conversation lui est rattachée ou qu’une mission lui est confiée.

use super::notebook::inbox_has_messages;
use serde_json::{json, Value};

use super::card::{lock_db, usable};
use crate::agents::api::{Agent, ALFRED, BUILDER};
use crate::agents::api::scripts::notebook_dir;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::kernel::space::Space;
use crate::agents::adapters::agent_roster_store as store;

/// `roster.bind` : la coquille rattache la conversation à l’agent avant chaque session ; le cœur vérifie qu’il peut
/// travailler et rend ses consignes (pour Builder, ce qui s’ajoute aux consignes de construction de la coquille), son
/// harnais et l’autonomie que sa fiche permet.
pub fn bind(state: &AppState, conversation: &str, agent: &str) -> AppResult<Value> {
    if conversation.is_empty() || conversation.len() > 200 {
        return Err(AppError::new("Identifiant de conversation invalide."));
    }
    let found = usable(state, agent)?;
    let db = lock_db(state)?;
    store::bind(&db, conversation, agent)?;
    drop(db);
    let space = state.space()?;
    let definition = &found.definition;
    let delegate = crate::agents::delegation::is_delegate_conversation(state, conversation);
    let mut instructions = instructions_for(state.port::<dyn crate::skills::api::SkillCatalog>().as_ref(), &space, &found, delegate);
    // Le sujet de sa réponse (AP-143), pour ce que l’utilisateur lit : ni un délégué, ni un passage.
    if !delegate && state.port::<dyn crate::kernel::contracts::user::Activity>().passage_of(state, conversation).is_none() {
        instructions.push('\n');
        instructions.push_str(crate::agents::api::INSTRUCTION);
    }
    if !found.built_in {
        // Dossiers accordés (AP-16), propres au poste : lus dans la base d’Alfred, pas dans la fiche.
        for line in crate::agents::agent_folders::instruction_lines(state, &definition.id) {
            instructions.push('\n');
            instructions.push_str(&line);
        }
    }
    Ok(json!({
        "instructions": instructions,
        "provider": definition.provider,
        "model": definition.model,
        "effort": definition.effort,
        "autonomy": definition.autonomy,
    }))
}

/// Ce que le délégué d’un agent à fiche apprend en plus : les droits de l’agent, et personne ne le relance (AP-101).
pub(super) fn delegate_lines(space: &Space, agent: &Agent) -> Vec<String> {
    vec![
        format!("Tu es un délégué de {} : sa conversation t’a confié une partie de sa mission. Tu as tous ses droits et toutes ses commandes.", agent.definition.name),
        format!("Mémoire commune d’Alfred : `alfred memory_read`, `alfred memory_search`. Carnet de {} : `alfred notebook_read`, `alfred notebook_write` ({}). Ce que ta coordinatrice doit savoir va dans ton rapport.", agent.definition.name, notebook_dir(space, &agent.definition.id).display()),
        "Personne ne te relance. Un travail que tu confies (`alfred send_to_agent`, `alfred delegate`) s’attend dans ton tour : `alfred task_status --wait 90`, à répéter jusqu’à sa fin. Une question à l’utilisateur (`alfred ask_user`) ou à un agent (`alfred ask_agent`) reçoit sa réponse chez ta coordinatrice : mets dans ton rapport ce qu’il lui faut pour continuer.".into(),
    ]
}

/// Ce que Builder apprend quand Alfred lui confie une construction : personne ne lui répond ici, Alfred fait le lien.
pub(super) fn builder_mission_lines(space: &Space) -> Vec<String> {
    vec![
        "Alfred t’a confié cette mission pour l’utilisateur. L’utilisateur lit Alfred, pas toi : ce qu’il doit savoir ou décider va dans ton rapport.".into(),
        "Nouvelle page ou changement de structure : montre d’abord la maquette (`alfred mockup`), puis finis ton tour par `needs_information`, avec le chemin complet de l’image et tes choix en une phrase dans `summary`. Alfred montre l’image (`ask_user`, `show.image`), demande l’accord et te relance avec la réponse. Cette règle passe avant « Personne ne répond » du guide.".into(),
        "Pose ton plan au début et avance-le à chaque étape : l’utilisateur le suit dans la pastille. Étapes courtes, 30 caractères au plus.".into(),
        format!("Mémoire commune d’Alfred : `alfred memory_read`, `alfred memory_search`. Ton carnet : `alfred notebook_read`, `alfred notebook_write` ({}).", notebook_dir(space, BUILDER).display()),
    ]
}

/// Règles d’une mission confiée dans le fil de l’agent (AP-46), par Alfred ou par un autre agent (`from` : son nom) :
/// elles partent avec le message, car le fil garde ses consignes de tous les jours.
pub fn mission_rules(agent: &str, from: &str) -> String {
    let first = format!("{from} te confie cette mission pour l’utilisateur. Tu la mènes dans ton fil, que l’utilisateur peut lire et où il peut te répondre ; {from} reçoit ton compte rendu.");
    let last = format!("Cette mission vaut demande de l’utilisateur : mène-la jusqu’au bout sans redemander son accord, et ne lui demande jamais de t’écrire lui-même. Un vrai blocage (information ou accord qui manque) va dans ton compte rendu : {from} s’en charge.");
    let mut lines = vec![first.as_str(), "Fais la mission toi-même, dans ce tour.", last.as_str()];
    if agent == BUILDER {
        lines.push("Nouvelle page ou changement de structure : montre d’abord la maquette (`alfred mockup`), puis finis ton tour par `needs_information`, avec le chemin complet de l’image et tes choix en une phrase dans `summary`. Alfred montre l’image (`ask_user`, `show.image`), demande l’accord et te relance avec la réponse. Cette règle passe avant « Personne ne répond » du guide.");
        lines.push("Pose ton plan au début et avance-le à chaque étape : l’utilisateur le suit dans la pastille. Étapes courtes, 30 caractères au plus.");
    }
    lines.join("\n")
}

/// Ce que tout agent hors Alfred apprend de son carnet et des autres agents.
pub(super) fn shared_lines(space: &Space, agent: &str) -> Vec<String> {
    let mut lines = vec![
        format!("Ton carnet privé, que toi seul lis : `alfred notebook_read` (sans chemin : la liste de tes notes), `alfred notebook_write --path <note.md> \"…\"`. Garde-y ce qui sert ton métier, un sujet par note ; il est rangé dans {}.", notebook_dir(space, agent).display()),
        "Tes scripts : un travail de plusieurs appels, ou une demande qui peut revenir (« mes derniers mails », « mes tickets »), s’écrit en un seul script, pas appel par appel. `alfred guide script` donne ce qu’il peut appeler, ses limites et un exemple entier, automatisation comprise. Garde celui qui a marché dans ton carnet (`scripts/<nom>.ts`). Avant de refaire une demande, regarde ta liste (`alfred notebook_read`) et relance-le : `alfred run scripts/<nom>.ts --input '{…}'` (sous PowerShell, l’entrée dans un fichier : `--input @entree.json`). S’il échoue, corrige-le au même endroit.".into(),
        "Mémoire commune d’Alfred : `alfred memory_read`, `alfred memory_search` ; `alfred memory_note` y écrit en ton nom, seulement quand l’utilisateur le demande ; `alfred memory_fact` retient un fait durable qu’il te dit sur lui.".into(),
        "Autres agents : `alfred agents` les liste. `alfred ask_agent --agent <id> \"question\"` leur pose une question (la réponse arrive plus tard, comme un message) ; `alfred tell_agent --agent <id> \"information\"` leur donne une information. Une question, une réponse. Une question reçue (« [Question de … ] ») se répond par `alfred tell_agent --agent <id> --reply-to <id> \"…\"`, brièvement.".into(),
        "Une demande qui relève d’un autre agent ne se renvoie pas à l’utilisateur : confie-la-lui (`alfred send_to_agent --agent <id> --mission \"…\"`), son compte rendu te revient. Si tu ne sais pas qui la fait : `alfred request_mission --mission \"…\" --reason \"…\"` la transmet à Alfred, qui la confie et rend compte. Les deux marchent aussi pendant un passage d’automatisation.".into(),
        "Automatisations dont tu es responsable : chaque passage te laisse un compte rendu (déclencheur, étapes, décision et certitude, ce qui a été créé), sans te lancer. `alfred automation_reports` les lit : sers-t’en pour répondre à « pourquoi ce ticket ? » ou pour juger une automatisation.".into(),
    ];
    if agent == BUILDER {
        // Builder n’a pas de fiche : toutes les permissions (AP-93). Ce qu’on lui demande, il le fait.
        lines.push("Ton métier : pages et modules. Si l’utilisateur ou une mission te demande aussi l’automatisation ou l’agent qui s’en sert, fais-le toi-même (`alfred create_automation`, `alfred propose_agent`) : ne renvoie jamais vers Alfred. Une automatisation va à l’agent dont c’est le métier (`owner`).".into());
    }
    if inbox_has_messages(space, agent) {
        lines.push("Des informations d’autres agents t’attendent dans ton carnet (`alfred notebook_read --path inbox.md`).".into());
    }
    lines
}

/// Charte d’un agent ; `delegate` : celle de son délégué, que personne ne relance.
pub(super) fn instructions_for(catalog: &dyn crate::skills::api::SkillCatalog, space: &Space, agent: &Agent, delegate: bool) -> String {
    let definition = &agent.definition;
    if definition.id == BUILDER {
        return if delegate { builder_mission_lines(space) } else { shared_lines(space, BUILDER) }.join("\n");
    }
    let mut lines = vec![
        format!("Tu es {}, un agent d’Alfred. Ta mission : {}", definition.name, definition.mission),
        format!("Tu travailles pour l’utilisateur dans son espace de travail ({}) : tu lis et tu prépares librement. Pages et modules sont le métier de Builder, les réglages celui d’Alfred : confie-les-leur, sauf si l’utilisateur te demande de le faire toi-même.", space.root.display()),
    ];
    if !agent.instructions.trim().is_empty() {
        lines.push(format!("Consignes de l’utilisateur :\n{}", agent.instructions.trim()));
    }
    if definition.id == ALFRED {
        // AP-145 : ce qui le sollicite est rare ; il trouve et agit avant de demander.
        lines.push("Avant de poser une question à l’utilisateur, cherche la réponse : l’espace, la mémoire, la conversation, les agents. Quand elle est connue, agis pour lui. Ne dis « c’est fait » qu’une fois.".into());
    }
    // Règles de travail et scripts gardés (AP-88) : relus à chaque démarrage.
    lines.extend(crate::agents::agent_rules::charter_lines(space, &definition.id, delegate));
    lines.push(if definition.skills.is_empty() {
        "Ta fiche ne nomme aucun skill.".to_string()
    } else {
        let installed = catalog.named(space, &crate::kernel::layout::home_dir(), &definition.skills);
        let paths: Vec<String> = definition
            .skills
            .iter()
            .map(|skill| match installed.iter().find(|known| known.name == *skill) {
                Some(known) => format!("{skill} ({})", known.path),
                None => skill.clone(),
            })
            .collect();
        format!("Tes skills : {}. Lis le SKILL.md d’un skill en entier avant de t’en servir. Ses commandes et ses scripts te sont ouverts, même hors de ton dossier, et s’exécutent hors de ton bac à sable. Lance-les seuls dans la commande, un script par son chemin complet entre guillemets ; seul un tube vers un filtre passe (`jq`, `ConvertFrom-Json`). Si ton harnais te fait choisir, demande d’emblée à sortir du bac à sable : l’accord est immédiat. Les scripts rangés dans l’espace, hors de ton dossier, se lancent de même.", paths.join(", "))
    });
    // Une demande d’accord s’écrit dans les consignes ou les règles (AP-95) : elle passe avant `agent_outside::RULE`.
    lines.push(format!(
        "Un message que l’utilisateur te demande d’écrire, de préparer, de montrer ou de proposer n’est pas un ordre d’envoi : ne l’envoie pas, pose la question par `alfred ask_user`, même si tu écris aussi le texte dans ton fil. C’est sur elle qu’il donne son accord, à la voix ou d’un clic. Pour ce qu’il te demande de faire chez un service (« envoie », « crée le ticket »), agis sans demander, puis dis ce que tu as fait. Si tes consignes ou tes règles de travail demandent un accord, elles passent avant, même pour une mission confiée : suis-les à la lettre, et donne-les à chaque sous-agent que tu lances. {}",
        if delegate {
            "Pour demander : `alfred ask_user`, un élément avec `show` et son `action` (« Envoyer »). Joins à l’`action` son `run`, la commande ou le script gardé qui la fait, avec le corps par `{{bodyFile}}` : Alfred la lance dès l’accord, telle que montrée. Sans `run`, la réponse arrive à ta coordinatrice : mets l’envoi complet dans ton rapport, pour qu’elle le fasse."
        } else {
            "Pour demander : `alfred ask_user`, un élément avec `show` et son `action` (« Envoyer »). Joins à l’`action` son `run`, la commande ou le script gardé qui la fait, avec le corps par `{{bodyFile}}` : Alfred la lance dès l’accord, telle que montrée, et ton fil en garde la trace. Sans `run`, attends la réponse « Accord : … », puis fais-le."
        }
    ));
    if !definition.modules.is_empty() {
        lines.push(format!("Tes modules : {}. Commence par eux ; un autre module sert si la demande le veut.", definition.modules.join(", ")));
    }
    lines.push("Fonctions de l’espace : `alfred api` pour leurs types, puis `alfred run`.".into());
    lines.push("Toutes les capacités d’Alfred te sont ouvertes (documents, réunions, recherche, notifications, tâches de fond…) : `alfred guide capacites` dit comment t’en servir.".into());
    // AP-172 : ce que l’utilisateur fait dans l’application.
    lines.push("`alfred app` fait ce que l’utilisateur ferait dans l’application (automatisations, réunions, conversations, réglages, ouvrir une page). Une demande explicite se fait tout de suite, sans enquête ni question. Suppression, achat ou envoi à un tiers : seulement s’il l’a demandé pour cette chose précise ; sinon `alfred ask_user`.".into());
    if definition.microphone != Some(true) {
        lines.push("Sauf l’écoute du micro (`alfred meeting_start`) : la case « Accès au micro » de ta fiche est décochée.".into());
    }
    if delegate {
        lines.extend(delegate_lines(space, agent));
    } else {
        if definition.removed_tools.iter().any(|tool| tool == crate::agents::agent_native_tools::SUBAGENTS) {
            lines.push("Tu n’as pas les sous-agents de ton harnais : ta fiche les retire. Fais le travail toi-même.".into());
        } else {
            lines.push("Travail en parallèle : pour des parties indépendantes de ta mission, ou plusieurs demandes sans lien, lance des sous-agents de ton harnais (Agent, spawn_agent, sous-agent), en arrière-plan : ce sont tes workers. Ils ont tes droits, l’utilisateur les voit et les arrête avec toi, et leur résultat te revient ici.".into());
        }
        lines.extend(shared_lines(space, &definition.id));
    }
    lines.push("Réponds court, le résultat d’abord : ni préambule, ni résumé de ce que tu viens de faire, ni question de politesse à la fin. Un contenu demandé reste entier (dix mails demandés, les dix). Vouvoie l’utilisateur, sans jargon. Réponds en français.".into());
    lines.join("\n")
}
