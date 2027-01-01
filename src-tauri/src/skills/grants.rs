//! Ce que les skills actifs ouvrent aux agents, et les règles de commande que les harnais appliquent.

use crate::kernel::space::Space;
use crate::skills::adapters::skill_dirs;
use crate::skills::api::{Grants, Skill, prefix_commands};
use crate::skills::api::shell::Shell;
use crate::skills::inventory::active_skills;
use crate::skills::scripts::{MAX_SCRIPTS_PER_SKILL, collect_scripts, programs_of, script_interpreters};
use std::path::Path;
use crate::skills::api::shell;

const MAX_SCRIPTS: usize = 300;

/// Scripts des skills actifs SANS module (chemins absolus) : un agent de l’espace les lance sans carte d’accord,
/// comme un skill classique. Un skill avec module n’y est pas : l’agent passe par le module. Seuls les fichiers déjà
/// là au lancement de la session comptent (`.py`, `.sh`, `.ps1`), pas un dossier entier.
fn classic_scripts(skills: &[Skill]) -> Vec<String> {
    let mut scripts = Vec::new();
    for skill in skills {
        let mut found = Vec::new();
        collect_scripts(Path::new(&skill.dir), &mut found);
        found.sort();
        scripts.extend(found.into_iter().take(MAX_SCRIPTS_PER_SKILL).map(|path| path.to_string_lossy().to_string()));
        if scripts.len() >= MAX_SCRIPTS {
            scripts.truncate(MAX_SCRIPTS);
            break;
        }
    }
    scripts
}

/// Le script tel que l’agent l’écrit : absolu, ou relatif à son dossier de travail s’il y est. Sous Windows, l’agent
/// écrit aussi bien `C:/x/a.py` et `skills/x/a.py` (Git Bash, où une barre oblique inverse non citée disparaît) que
/// `C:\x\a.py` et `.\skills\x\a.py` (PowerShell, cmd). Ailleurs, `\` fait partie d’un nom : il reste tel quel.
fn script_spellings(script: &str, cwd: &Path) -> Vec<String> {
    let slashed = |text: &str| if cfg!(windows) { text.replace('\\', "/") } else { text.to_string() };
    let mut spellings = vec![script.to_string()];
    // Un skill est souvent un lien : le harnais annonce alors le chemin réel de son dossier.
    let resolved = skill_dirs::real(Path::new(script)).to_string_lossy().into_owned();
    if resolved != script {
        spellings.push(resolved);
    }
    for spelling in spellings.clone() {
        if slashed(&spelling) != spelling {
            spellings.push(slashed(&spelling));
        }
    }
    if let Ok(relative) = Path::new(script).strip_prefix(cwd) {
        let native = relative.to_string_lossy().to_string();
        let forward = slashed(&native);
        spellings.push(format!("./{forward}"));
        spellings.push(forward.clone());
        if native != forward {
            spellings.push(format!(".\\{native}"));
            spellings.push(native);
        }
    }
    spellings
}

/// Commandes permises pour ces scripts : `<interpréteur> <script>`, seules ou suivies d’arguments (` *`). Pour les
/// règles des harnais (Claude Code `Bash(…)`, OpenCode `shell`).
pub fn script_commands(scripts: &[String], cwd: &Path) -> Vec<String> {
    let mut commands = Vec::new();
    for script in scripts {
        let Some(interpreters) = script_interpreters(Path::new(script)) else { continue };
        for spelling in script_spellings(script, cwd) {
            // Le modèle écrit le chemin nu ou entre guillemets, et Claude Code compare la commande telle quelle (AP-102) :
            // sans la bonne forme, le script d’un skill coché resterait dans le bac à sable.
            let bare = (!spelling.contains(' ')).then(|| spelling.clone());
            for quoted in bare.into_iter().chain([format!("\"{spelling}\""), format!("'{spelling}'")]) {
                for interpreter in interpreters.iter() {
                    let base = if interpreter.is_empty() { quoted.clone() } else { format!("{interpreter} {quoted}") };
                    commands.push(format!("{base} *"));
                    commands.push(base);
                }
            }
        }
    }
    commands
}

/// Ce qu’ouvrent les skills actifs sans module à une conversation sans fiche : scripts, commandes et dossiers. Ceux qui
/// sont confiés à un agent n’ouvrent rien (AP-82).
pub fn classic_grants(space_dir: &Path, entrusted: &[(String, String)]) -> Grants {
    let space = Space { root: space_dir.to_path_buf() };
    let classic: Vec<Skill> = active_skills(&space).unwrap_or_default().into_iter().filter(|skill| skill.modules.is_empty() && !entrusted.iter().any(|(name, _)| *name == skill.name)).collect();
    Grants {
        scripts: classic_scripts(&classic),
        programs: classic.iter().flat_map(|skill| programs_of(&skill.name, Path::new(&skill.dir))).collect(),
        homes: classic.into_iter().map(|skill| skill.dir).collect(),
    }
}

/// Commandes permises pour les programmes des skills, pour les règles des harnais.
pub fn program_commands(programs: &[String], homes: &[String]) -> Vec<String> {
    let projects = homes.iter().map(|home| if home.contains(' ') { format!("--project \"{home}\" ") } else { format!("--project {home} ") });
    let ways: Vec<String> = ["".to_string(), "uv run ".to_string()].into_iter().chain(projects.map(|project| format!("uv run {project}"))).collect();
    let bases: Vec<String> = programs.iter().flat_map(|program| ways.iter().map(move |way| format!("{way}{program}"))).collect();
    prefix_commands(&bases)
}

/// La commande lance un script ou un programme accordé, sans rien d’autre qu’un filtre : ni enchaînement, ni redirection
/// vers un fichier, ni substitution. Pour les harnais qui posent la question commande par commande (Codex).
pub fn is_granted_command(command: &str, granted: &Grants, cwd: &Path) -> bool {
    use shell::is_granted_command;
    // Sans enveloppe, Codex lance la commande dans le shell du système : sous Windows, `\` y est un caractère du chemin.
    let shell = if cfg!(windows) { Shell::PowerShell } else { Shell::Posix };
    is_granted_command(command, shell, granted, cwd)
}

/// La commande est l’une de ces règles (« x » exactement, ou « x * » suivi d’arguments), sans rien d’autre : ni
/// enchaînement, ni redirection, ni substitution.
pub fn is_allowed_command(command: &str, rules: &[String]) -> bool {
    let command = command.trim();
    let (shell, command) = shell::unwrapped(command, Shell::Posix);
    // PowerShell exécute aussi `(…)`, `{…}`, `@(…)` et lit ses variables.
    if shell == Shell::PowerShell && command.contains(['(', ')', '{', '}', '$', '@']) {
        return false;
    }
    let command = command.as_str();
    if ["&&", "||", ";", "|", "`", "$(", "${", ">", "<", "&", "\n", "\r"].iter().any(|danger| command.contains(danger)) {
        return false;
    }
    matches_rules(command, rules)
}

fn matches_rules(command: &str, allowed: &[String]) -> bool {
    allowed.iter().any(|rule| match rule.strip_suffix(" *") {
        Some(base) => command.strip_prefix(base).is_some_and(|rest| rest.starts_with(' ')),
        None => command == rule,
    })
}
