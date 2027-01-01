//! La ligne de lancement de Claude Code : options d’une session, droits, réglages.

use std::path::Path;

use serde_json::{json, Value};

use crate::agents::program::checked_dir;
use crate::agents::session::{Autonomy, StartOptions};
use crate::agents::simple_value;
use crate::kernel::error::{AppError, AppResult};

/// Options de lancement de Claude Code, construites par Rust depuis les options validées de la session.
#[derive(Debug, Default)]
pub(in crate::agents) struct ClaudeOptions {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Session à reprendre.
    pub resume: Option<String>,
    /// `manual`, `acceptEdits`, `bypassPermissions`, `plan`, `dontAsk`.
    pub permission_mode: Option<String>,
    pub add_dirs: Vec<String>,
    pub append_system_prompt: Option<String>,
    /// Appel unique : aucun outil, aucune demande d’autorisation, rien n’est gardé dans l’historique du CLI.
    pub one_shot: bool,
    pub json_schema: Option<Value>,
    /// Mode espace de travail : les commandes passent par le bac à sable de Claude Code, bornées au dossier.
    pub sandbox: bool,
    /// Conversation d’une page, tenue à son module : son bac à sable ne joint que le cœur. Un agent a tout le réseau.
    pub core_only: bool,
    /// Commandes qui lancent un script d’un skill classique (`skills::script_commands`) : permises sans demande.
    pub skill_commands: Vec<String>,
    /// Ne charge pas les CLAUDE.md du dossier et de ses parents (guide de l’espace) : `--setting-sources user`.
    pub without_project: bool,
    /// Aucun skill ni commande du harnais (personnels, de plugins, du projet) : `--disable-slash-commands`, et l’outil
    /// `Skill` refusé. Les skills permis arrivent par les consignes.
    pub without_skills: bool,
    /// Skills de la fiche d’un agent, que Claude Code charge depuis leur dossier (`--plugin-dir`, AP-102).
    pub given_skills: Vec<String>,
    /// Réglages passés par `--settings` : ils retirent les autres skills (`agent_native_skills::claude_settings`).
    pub settings: serde_json::Map<String, Value>,
    /// Skills non cochés : règles `Read` et `Edit` refusées, et `denyRead` sous bac à sable.
    pub closed_dirs: Vec<String>,
    /// Outils et serveurs MCP retirés par la fiche (`--disallowedTools`).
    pub removed_tools: Vec<String>,
    /// Dossiers que l’agent lit sans demande (skills d’une conversation de page) : `Read`, `Glob`, `Grep`, sans écrire.
    pub read_dirs: Vec<String>,
    /// Dossiers où l’agent lit et écrit sans demande (dossiers accordés au module d’une page).
    pub write_dirs: Vec<String>,
    /// Dossiers accordés en lecture seule par la fiche d’un agent (AP-16) : lus sans demande (`read_dirs`), `Edit`
    /// refusé (qui passe avant toute permission) et, sous bac à sable, écriture refusée aux commandes (`denyWrite`).
    pub read_only_dirs: Vec<String>,
    /// Dossiers accordés en lecture et écriture par la fiche d’un agent (AP-16) : sous bac à sable, les commandes y
    /// écrivent (`allowWrite`).
    pub sandbox_write_dirs: Vec<String>,
}

/// Chemin absolu d’une règle de permission de Claude Code : `//chemin/**` depuis la racine. Un chemin Windows
/// (`C:\dossier`) s’écrit `//c/dossier/**`.
pub(in crate::agents) fn absolute_rule(dir: &str) -> String {
    let path = dir.replace('\\', "/");
    let path = path.trim_end_matches('/');
    let mut chars = path.chars();
    let path = match (chars.next(), chars.next()) {
        (Some(drive), Some(':')) if drive.is_ascii_alphabetic() => format!("/{}{}", drive.to_ascii_lowercase(), &path[2..]),
        _ => path.to_string(),
    };
    format!("//{}/**", path.trim_start_matches('/'))
}

/// Mode d’autorisation de Claude Code pour une autonomie.
pub(in crate::agents) fn permission_mode(autonomy: Autonomy) -> &'static str {
    match autonomy {
        Autonomy::Auto => "bypassPermissions",
        Autonomy::Strict => "manual",
        // Les écritures dans les dossiers de travail passent ; le reste demande un accord (ou est refusé).
        Autonomy::Ask | Autonomy::Workspace => "acceptEdits",
    }
}

pub(in crate::agents) fn claude_arguments(
    options: &ClaudeOptions,
    cli_port: Option<u16>,
    prompt_file: Option<&Path>,
) -> AppResult<Vec<String>> {
    let mut args: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]
        .iter()
        .map(|value| value.to_string())
        .collect();
    if let Some(model) = &options.model {
        simple_value("modèle", model)?;
        args.extend(["--model".to_string(), model.clone()]);
    }
    if let Some(effort) = &options.effort {
        if !["low", "medium", "high", "xhigh", "max"].contains(&effort.as_str()) {
            return Err(AppError::new("Niveau d’effort inconnu."));
        }
        args.extend(["--effort".to_string(), effort.clone()]);
    }
    // La taille est contrôlée avant (`StartOptions::validate`) : la liste des skills, ajoutée ensuite par le cœur, ne
    // refuse pas une session. Le texte part par fichier : la ligne de commande ne le borne pas.
    if options.append_system_prompt.is_some() {
        let file = prompt_file.ok_or_else(|| AppError::new("Les consignes de l’agent n’ont pas pu être préparées."))?;
        args.extend(["--append-system-prompt-file".to_string(), file.to_string_lossy().to_string()]);
    }
    if options.one_shot {
        // Aucun outil, aucune question, aucune trace : une transformation bornée, en un tour.
        args.extend(
            ["--tools", "", "--strict-mcp-config", "--permission-prompts", "none", "--no-session-persistence"]
                .iter()
                .map(|value| value.to_string()),
        );
        if let Some(schema) = &options.json_schema {
            args.extend(["--json-schema".to_string(), schema.to_string()]);
        }
        return Ok(args);
    }
    // `--replay-user-messages` : le CLI renvoie chaque message reçu (`isReplay`), son accusé de réception.
    args.extend(
        ["--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio"]
            .iter()
            .map(|v| v.to_string()),
    );
    if let Some(resume) = &options.resume {
        if uuid::Uuid::parse_str(resume).is_err() {
            return Err(AppError::new("Identifiant de session Claude Code invalide."));
        }
        args.extend(["--resume".to_string(), resume.clone()]);
    }
    let mode = options.permission_mode.as_deref().unwrap_or("manual");
    if !["manual", "acceptEdits", "bypassPermissions", "plan", "dontAsk"].contains(&mode) {
        return Err(AppError::new("Mode d’autorisation inconnu."));
    }
    args.extend(["--permission-mode".to_string(), mode.to_string()]);
    if options.without_project {
        // Les CLAUDE.md du projet (celui de l’espace importe AGENTS.md) ne se chargent qu’avec la source `project` ;
        // les réglages de l’utilisateur restent.
        args.extend(["--setting-sources".to_string(), "user".to_string()]);
    }
    if options.without_skills {
        args.extend(["--disable-slash-commands".to_string(), "--disallowedTools".to_string(), "Skill".to_string()]);
    }
    for tool in &options.removed_tools {
        args.extend(["--disallowedTools".to_string(), tool.clone()]);
    }
    for dir in &options.given_skills {
        args.extend(["--plugin-dir".to_string(), checked_dir(dir)?.to_string()]);
    }
    let mut settings = options.settings.clone();
    // Un agent à fiche a ses règles dans ses réglages, écrits dans un fichier : la ligne de commande de Windows (32 Kio) ne
    // tiendrait pas toutes les formes des commandes de ses skills.
    let commands_in_settings = !options.given_skills.is_empty();
    if commands_in_settings || !options.closed_dirs.is_empty() {
        let deny: Vec<String> = options.closed_dirs.iter().map(|dir| absolute_rule(dir)).flat_map(|rule| [format!("Read({rule})"), format!("Edit({rule})")]).collect();
        let commands = options.skill_commands.iter().filter(|_| commands_in_settings && cli_port.is_some());
        let allow: Vec<String> = commands.map(|command| format!("Bash({command})")).collect();
        settings.insert("permissions".into(), json!({ "allow": allow, "deny": deny }));
    }
    for dir in &options.add_dirs {
        args.extend(["--add-dir".to_string(), checked_dir(dir)?.to_string()]);
    }
    if options.sandbox {
        // Bac à sable du système (Seatbelt sous macOS) : les commandes n’écrivent que dans le dossier de travail et
        // passent sans demande ; ce qui en sortirait reste refusé. Le réseau y passe par le proxy du bac à sable, que
        // la CLI `alfred` prend aussi pour joindre le cœur. Il est ouvert en entier, comme avec Codex et OpenCode
        // (vérifié avec Claude Code 2.1.355 : `*` ouvre tout hôte, l’écriture hors des dossiers reste refusée). Une page
        // ne joint que le cœur (127.0.0.1, son port seul).
        let mut sandbox = json!({ "enabled": true, "autoAllowBashIfSandboxed": true, "allowUnsandboxedCommands": false });
        if !options.core_only {
            sandbox["network"] = json!({ "allowedDomains": ["*"] });
        } else if let Some(port) = cli_port {
            sandbox["network"] = json!({ "allowedDomains": [format!("127.0.0.1:{port}")] });
        }
        // Dossiers accordés à un agent (AP-16) : les commandes écrivent dans ceux en lecture et écriture, jamais dans ceux
        // en lecture seule (`sandbox.filesystem`, Claude Code 2.1.350).
        let closed = options.read_only_dirs.clone();
        if !options.sandbox_write_dirs.is_empty() || !closed.is_empty() || !options.closed_dirs.is_empty() {
            sandbox["filesystem"] = json!({ "allowWrite": options.sandbox_write_dirs, "denyWrite": closed, "denyRead": options.closed_dirs });
        }
        // Le script d’un skill permis joint son service (mails, tickets) : lancé hors du bac à sable, comme sous Codex
        // (AP-59). Vérifié avec Claude Code : sans cette liste, son réseau est coupé.
        if !options.skill_commands.is_empty() {
            sandbox["excludedCommands"] = json!(options.skill_commands);
        }
        settings.insert("sandbox".into(), sandbox);
    }
    if !settings.is_empty() {
        args.extend(["--settings".to_string(), Value::Object(settings).to_string()]);
    }
    let tools = |dir: &String, tools: &[&str]| -> Vec<String> {
        let rule = absolute_rule(dir);
        tools.iter().flat_map(|tool| ["--allowedTools".to_string(), format!("{tool}({rule})")]).collect()
    };
    for dir in &options.read_dirs {
        args.extend(tools(dir, &["Read", "Glob", "Grep"]));
    }
    // `Edit` vaut pour tous les outils qui écrivent un fichier (Edit, Write, NotebookEdit).
    for dir in &options.write_dirs {
        args.extend(tools(dir, &["Read", "Glob", "Grep", "Edit"]));
    }
    for dir in &options.read_only_dirs {
        args.extend(["--disallowedTools".to_string(), format!("Edit({})", absolute_rule(dir))]);
    }
    if cli_port.is_some() {
        // La CLI `alfred` passe sans demande : chaque commande est vérifiée par le cœur.
        args.extend(["--allowedTools".to_string(), "Bash(alfred:*)".to_string()]);
        // Skills classiques (sans module) : leurs scripts se lancent comme hors d’Alfred. Un skill avec module n’y
        // est pas : l’agent passe par `alfred`. Rien d’autre n’est permis.
        for command in options.skill_commands.iter().filter(|_| !commands_in_settings) {
            args.extend(["--allowedTools".to_string(), format!("Bash({command})")]);
        }
    }
    Ok(args)
}

pub(super) const RULE_HOOK: &str = "alfred-regle";

/// Options du CLI pour une session : `extra` s’ajoute aux dossiers ouverts (le dossier d’échange de la conversation).
/// Les dossiers accordés par la fiche d’un agent (AP-16) y entrent chacun à son niveau : ouverts (`--add-dir`), lus sans
/// demande ; écrits sans demande s’ils sont en lecture et écriture, `Edit` refusé et `denyWrite` sinon.
pub(in crate::agents) fn claude_options(commands: &dyn crate::skills::api::SkillCommands, options: &StartOptions, extra: Vec<String>) -> ClaudeOptions {
    let mut roots = options.roots();
    let (writable, read_only): (Vec<_>, Vec<_>) = options.agent_folders.iter().partition(|folder| folder.writable);
    let text = |folders: &[&crate::agents::agent_skill_fence::AgentFolder]| -> Vec<String> {
        folders.iter().map(|folder| folder.path.to_string_lossy().to_string()).collect()
    };
    let (writable, read_only) = (text(&writable), text(&read_only));
    for dir in writable.iter().chain(&read_only).chain(&extra) {
        if !roots.contains(dir) {
            roots.push(dir.clone());
        }
    }
    ClaudeOptions {
        model: options.model.clone(),
        effort: options.effort.clone(),
        resume: options.resume_session_id.clone(),
        permission_mode: Some(permission_mode(options.autonomy).into()),
        add_dirs: roots.into_iter().filter(|root| *root != options.cwd).collect(),
        append_system_prompt: options.instructions.clone(),
        one_shot: options.one_shot,
        json_schema: options.output_schema.clone(),
        sandbox: options.autonomy == Autonomy::Workspace,
        core_only: options.given_skills_only && options.fenced_agent.is_none(),
        skill_commands: [
            commands.script_commands(&options.skill_scripts, Path::new(&options.cwd)),
            commands.program_commands(&options.skill_programs, &options.skill_homes),
            crate::skills::api::prefix_commands(&options.cli_commands),
        ]
        .concat(),
        without_project: options.without_space_guide,
        without_skills: options.given_skills_only && options.given_skills.is_empty(),
        // Sans skill coché aussi : les plugins, et leurs serveurs MCP, ne sont donnés à aucun agent à fiche.
        settings: if options.fenced_agent.is_none() && options.given_skills.is_empty() {
            Default::default()
        } else {
            let settings = crate::agents::agent_native_skills::claude_settings(Path::new(&options.cwd), &crate::kernel::layout::home_dir());
            settings.as_object().cloned().unwrap_or_default()
        },
        given_skills: options.given_skills.clone(),
        closed_dirs: options.closed_dirs.clone(),
        removed_tools: crate::agents::agent_native_tools::claude_rules(&options.removed),
        read_dirs: [options.skill_dirs.clone(), read_only.clone()].concat(),
        write_dirs: [options.work_dirs.clone(), writable.clone()].concat(),
        read_only_dirs: read_only,
        sandbox_write_dirs: writable,
    }
}
