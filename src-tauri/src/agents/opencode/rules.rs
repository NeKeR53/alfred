//! Les règles de droits d’une session OpenCode.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::enclosure;
use crate::agents::agent_skill_fence::AgentFolder;
use crate::agents::session::{Autonomy, StartOptions};
use crate::kernel::state::AppState;

/// Lecture et écriture permises dans le dossier d’échange de la conversation.
pub(super) fn exchange_rule(dir: &str) -> Value {
    json!({ "action": "external_directory", "resource": format!("{}/*", dir.trim_end_matches('/')), "effect": "allow" })
}

/// Dossiers d’une session, lecture seule ou lecture-écriture.
pub(super) fn folders(dirs: &[String], writable: bool) -> Vec<AgentFolder> {
    dirs.iter().map(|dir| AgentFolder { path: PathBuf::from(dir), writable }).collect()
}

/// Conversation de page : aucun skill d’OpenCode (outil `skill`, tous les noms ; OpenCode le retire de la liste des
/// outils), ceux du module arrivent par les consignes. Agent à fiche : l’outil ne montre et n’ouvre que les skills cochés
/// (AP-102). Alfred garde les siens.
pub(super) fn skill_rules_of(options: &StartOptions) -> Vec<Value> {
    if options.given_skills_only {
        crate::agents::agent_native_skills::opencode_rules(&options.given_skills)
    } else {
        Vec::new()
    }
}

pub(super) fn rule(action: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": "*", "effect": effect })
}

/// Outils qui écrivent, lancent une commande ou sortent du dossier : refusés à un appel unique.
pub(super) const WRITING_TOOLS: &[&str] = &["edit", "write", "shell", "external_directory", "webfetch", "websearch", "subagent", "task"];

/// Règles d’autorisation propres à la session. OpenCode applique la dernière règle qui correspond, après celles de
/// son agent, qui autorisent tout par défaut. Jamais de refus global « * » : il couperait aussi l’accès au fournisseur
/// du modèle.
pub(in crate::agents) fn permissions(autonomy: Autonomy, one_shot: bool, tools: bool) -> Vec<Value> {
    let mut rules: Vec<Value> = if one_shot {
        WRITING_TOOLS.iter().map(|action| rule(action, "deny")).collect()
    } else {
        match autonomy {
            Autonomy::Auto => Vec::new(),
            Autonomy::Strict => ["edit", "write", "shell", "external_directory"].iter().map(|action| rule(action, "ask")).collect(),
            Autonomy::Ask => vec![rule("external_directory", "ask")],
            // Dans son dossier, tout passe sans demande ; ce qui en sort est refusé.
            Autonomy::Workspace => vec![rule("external_directory", "deny")],
        }
    };
    if tools {
        // La CLI `alfred` passe sans demande : chaque commande est vérifiée par le cœur.
        for resource in ["alfred", "alfred *"] {
            rules.push(json!({ "action": "shell", "resource": resource, "effect": "allow" }));
        }
    }
    rules
}

/// Skills classiques (sans module) : leurs scripts se lancent sans demande, comme hors d’Alfred. Un skill avec module
/// n’y est pas : l’agent passe par `alfred`.
pub(in crate::agents) fn skill_rules(commands: &dyn crate::skills::api::SkillCommands, scripts: &[String], cwd: &Path) -> Vec<Value> {
    commands
        .script_commands(scripts, cwd)
        .into_iter()
        .map(|command| json!({ "action": "shell", "resource": command, "effect": "allow" }))
        .collect()
}

/// Règles d’autorisation d’une session, de la plus large à la plus précise : OpenCode applique la dernière qui correspond.
pub(super) fn session_rules(state: &AppState, options: &StartOptions, tools: bool) -> Vec<Value> {
    let mut rules = permissions(options.autonomy, options.one_shot, tools);
    if options.watched {
        rules.insert(0, rule("shell", "ask"));
    }
    if tools && !options.one_shot {
        let commands = state.port::<dyn crate::skills::api::SkillCommands>();
        rules.extend(skill_rules(commands.as_ref(), &options.skill_scripts, Path::new(&options.cwd)));
        rules.extend(
            crate::skills::api::prefix_commands(&options.cli_commands)
                .into_iter()
                .chain(commands.program_commands(&options.skill_programs, &options.skill_homes))
                .map(|command| json!({ "action": "shell", "resource": command, "effect": "allow" })),
        );
    }
    let cwd = Path::new(&options.cwd);
    // Le dossier principal et l’espace d’abord : un dossier plus précis en lecture seule garde sa règle.
    if !options.one_shot {
        rules.extend(enclosure::home_rules(&homes(options), cwd));
    }
    // Skills d’une conversation de page ou d’agent : leurs dossiers se lisent sans demande, sans y écrire ; les dossiers
    // accordés au module ou par la fiche se lisent, et s’écrivent selon leur mode.
    rules.extend(enclosure::folder_rules(&folders(&options.skill_dirs, false), cwd));
    // Le chemin que l’utilisateur a donné (un lien, un lecteur monté) vaut le vrai dossier.
    let mut granted = options.agent_folders.clone();
    granted.extend(options.fenced_agent.iter().flat_map(|agent| crate::agents::agent_folders::as_given(state, agent)));
    rules.extend(enclosure::folder_rules(&granted, cwd));
    rules.extend(enclosure::folder_rules(&folders(&options.work_dirs, true), cwd));
    // Le dossier d’échange de la conversation (le sien seul) : OpenCode relit ses captures (`alfred page_screenshot`)
    // sans carte d’accord. Dernière règle : elle passe avant le refus du mode espace de travail.
    if let (Some(conversation), false) = (&options.conversation, options.one_shot) {
        if let Ok(dir) = crate::agents::conversations::exchange_dir(state, conversation) {
            rules.push(exchange_rule(&dir.to_string_lossy()));
        }
    }
    // Dernières règles : rien ne les rouvre.
    rules.extend(enclosure::closed_rules(&options.closed_dirs.iter().map(PathBuf::from).collect::<Vec<_>>(), cwd));
    rules.extend(skill_rules_of(options));
    rules.extend(crate::agents::agent_native_tools::opencode_rules(&options.removed));
    rules
}

/// Dossiers où la session est chez elle : son dossier principal, et l’espace, sauf en « Seulement dans son dossier ».
pub(super) fn homes(options: &StartOptions) -> Vec<PathBuf> {
    let space = options.space_dir.as_ref().filter(|_| options.autonomy != Autonomy::Workspace);
    std::iter::once(&options.cwd).chain(space).map(PathBuf::from).collect()
}

/// Chemins cités par une demande d’accord (`/chemin/*` pour un dossier) ; `None` : OpenCode ne dit pas lequel.
pub(super) fn asked_paths(data: &Value, cwd: &str) -> Option<Vec<PathBuf>> {
    let resources = data["resources"].as_array().filter(|resources| !resources.is_empty())?;
    resources
        .iter()
        .map(|resource| {
            let text = resource.as_str().filter(|text| *text != "*")?;
            let text = text.strip_suffix("/*").or(text.strip_suffix("\\*")).unwrap_or(text);
            // La racine d’un disque garde sa barre : `C:` seul désigne un autre dossier.
            let text = if text.is_empty() || text.ends_with(':') { format!("{text}/") } else { text.to_owned() };
            Some(Path::new(cwd).join(text))
        })
        .collect()
}
