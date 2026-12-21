//! Skills confiés à un agent (AP-82, `docs/agents-et-pastille.md`).
//!
//! Un skill coché sur la fiche d’un agent est son travail : Alfred le lui confie, il ne le lance pas. Le cœur refuse donc,
//! dans la conversation d’Alfred et de ses workers, la commande propre du skill (`olk …`), ses scripts, son dossier et les
//! fonctions de son module, et le refus nomme l’agent. L’agent, ses délégués et ses passages d’automatisation n’ont
//! aucun de ces refus : seule leur fiche les borne (`agent_skill_fence`).
//!
//! Le contrôle lit la commande, pas ce que fait le programme qu’elle lance : un script qu’Alfred écrirait pour appeler
//! `olk` n’est retenu que par ses consignes.

use std::path::{Path, PathBuf};

use crate::agent_roster::ALFRED;
use crate::harness_commands::{program_name, simple_commands, unwrapped, Shell};
use crate::state::AppState;

/// Ce que les skills d’un agent ouvrent, et qu’Alfred lui laisse.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reserved {
    pub agent: String,
    pub name: String,
    pub skills: Vec<String>,
    pub programs: Vec<String>,
    /// Dossiers des skills : ceux que l’utilisateur a rangés, et leur vrai chemin.
    pub dirs: Vec<PathBuf>,
    pub modules: Vec<String>,
}

/// Cette conversation confie-t-elle au lieu de se servir des skills d’un agent ? Celle d’Alfred et celles de ses workers.
/// Ni un agent, ni ses délégués, ni une page, ni un passage d’automatisation, ni une réponse attendue en réunion, qui n’a
/// pas le temps d’un agent (AP-13).
pub fn applies(state: &AppState, conversation: &str) -> bool {
    let alfred = |conversation: &str| crate::agent_roster::agent_of(state, conversation) == ALFRED;
    alfred(conversation)
        && crate::agent_tools::scope_of(state, conversation).is_none()
        && !crate::pill::meeting::answering(conversation)
        && crate::agents::delegation::coordinator_of(state, conversation).is_none_or(|coordinator| {
            alfred(&coordinator) && crate::agent_tools::scope_of(state, &coordinator).is_none()
        })
}

/// Skills cochés sur les fiches qui travaillent (validées, lisibles). Relu à chaque demande : un agent créé dans cette
/// conversation compte tout de suite.
pub fn reserved(state: &AppState) -> Vec<Reserved> {
    let Ok(space) = state.space() else { return Vec::new() };
    let home = crate::dispatch::home_dir();
    crate::agent_roster::all(state)
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| !agent.built_in && agent.valid && agent.error.is_none() && !agent.definition.skills.is_empty())
        .filter_map(|agent| {
            let skills = crate::skills::skills_named(&space, &home, &agent.definition.skills);
            if skills.is_empty() {
                return None;
            }
            let mut dirs: Vec<PathBuf> =
                skills.iter().flat_map(|skill| [PathBuf::from(&skill.dir), crate::agents::real(Path::new(&skill.dir))]).collect();
            dirs.sort();
            dirs.dedup();
            Some(Reserved {
                agent: agent.definition.id,
                name: agent.definition.name,
                programs: skills.iter().flat_map(|skill| crate::skills::programs_of(&skill.name, Path::new(&skill.dir))).collect(),
                modules: skills.iter().flat_map(|skill| skill.modules.iter().cloned()).collect(),
                skills: skills.into_iter().map(|skill| skill.name).collect(),
                dirs,
            })
        })
        .collect()
}

/// Commande du harnais qui se sert d’un skill confié à un agent : le refus, avec l’agent. `None` : elle passe.
pub fn refuses_command(state: &AppState, conversation: &str, command: &str, shell: Shell, cwd: &Path) -> Option<String> {
    if !applies(state, conversation) {
        return None;
    }
    let all = reserved(state);
    let (owner, what) = owner_of(&all, command, shell, cwd, cfg!(windows))?;
    Some(refusal(state, conversation, owner, &what))
}

/// Fonction d’un module apporté par un skill confié à un agent.
pub fn refuses_module(state: &AppState, conversation: &str, reference: &str) -> Option<String> {
    if !applies(state, conversation) {
        return None;
    }
    let module = reference.split('/').next().unwrap_or(reference);
    let all = reserved(state);
    let owner = all.iter().find(|owner| owner.modules.iter().any(|known| known == module))?;
    Some(refusal(state, conversation, owner, reference))
}

fn refusal(state: &AppState, conversation: &str, owner: &Reserved, what: &str) -> String {
    let (name, id) = (&owner.name, &owner.agent);
    let next = if crate::agent_roster::hands_off(state, conversation) {
        format!("Confie-lui la demande : `alfred send_to_agent --agent {id} \"mission complète\"`, puis termine ton tour. Ne passe ni par une autre commande, ni par un sous-agent de ton harnais.")
    } else {
        format!("Ne passe pas par une autre commande : rends `needs_information` et dis que ce travail revient à {name} (`{id}`).")
    };
    format!("Refusé : « {what} » est le travail de {name}, qui a ce skill. {next}")
}

fn owner_of<'a>(all: &'a [Reserved], command: &str, shell: Shell, cwd: &Path, windows: bool) -> Option<(&'a Reserved, String)> {
    if all.is_empty() {
        return None;
    }
    let (shell, script) = unwrapped(command, shell);
    // La CLI `alfred` cite souvent un skill dans une mission : le cœur vérifie lui-même ses commandes.
    let commands: Vec<Vec<String>> = simple_commands(shell, &script)
        .into_iter()
        .filter(|words| words.first().is_none_or(|program| program_name(program) != "alfred"))
        .collect();
    let text = commands.iter().map(|words| words.join(" ")).collect::<Vec<_>>().join(" ; ");
    all.iter().find_map(|owner| {
        let program = commands.iter().find_map(|words| {
            candidates(words).into_iter().map(|word| plain_name(word)).find(|name| owner.programs.iter().any(|known| known.eq_ignore_ascii_case(name)))
        });
        if let Some(program) = program {
            return Some((owner, program));
        }
        let dir = owner.dirs.iter().find(|dir| crate::agents::unattended::mentions(&text, dir, cwd, windows))?;
        Some((owner, dir.file_name().unwrap_or_default().to_string_lossy().to_string()))
    })
}

/// Nom d’un programme, sans dossier ni extension de Windows.
fn plain_name(word: &str) -> String {
    let name = program_name(word);
    [".cmd", ".bat", ".ps1"].iter().find_map(|end| name.strip_suffix(end)).map(str::to_string).unwrap_or(name)
}

/// Mots qui peuvent être le programme lancé : le premier, ou chaque mot après un lanceur (`uv run olk`, `xargs olk`).
fn candidates(words: &[String]) -> Vec<&String> {
    const LAUNCHERS: [&str; 11] = ["uv", "uvx", "npx", "bunx", "pipx", "pnpm", "xargs", "start", "start-process", "timeout", "nice"];
    let Some(program) = words.first() else { return Vec::new() };
    let name = plain_name(program);
    if LAUNCHERS.contains(&name.as_str()) {
        return words.iter().collect();
    }
    // `find … -exec olk`, `python -m olk`.
    let after: &[&str] = match name.as_str() {
        "find" => &["-exec", "-execdir", "-ok"],
        name if name.starts_with("py") => &["-m"],
        _ => &[],
    };
    std::iter::once(program).chain(words.windows(2).filter(|pair| after.contains(&pair[0].as_str())).map(|pair| &pair[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mails() -> Vec<Reserved> {
        vec![Reserved {
            agent: "mails".into(),
            name: "Mails".into(),
            skills: vec!["olk".into()],
            programs: vec!["olk".into(), "send".into()],
            dirs: vec!["/u/a/.claude/skills/olk".into()],
            modules: vec!["outlook".into()],
        }]
    }

    #[test]
    fn the_command_of_an_entrusted_skill_is_found_however_it_is_written() {
        let all = mails();
        for command in [
            "olk list",
            "/bin/zsh -lc 'olk list --limit 10'",
            "cd /tmp && olk list | jq .",
            "echo a; OLK_LANG=fr olk list",
            "echo \"$(olk list)\"",
            "(olk list)",
            "bash -c \"olk list\"",
            "sudo olk list",
            "/u/a/.local/bin/olk list",
            "uv run --project /x olk list",
            "uvx olk list",
            "echo 1 | xargs olk read",
            "find . -name a -exec olk read {} +",
            "python3 -m olk list",
            "python3 /u/a/.claude/skills/olk/scripts/send.py",
            "cd /u/a/.claude/skills && python3 olk/scripts/send.py",
            "if true; then olk list; fi",
        ] {
            let found = owner_of(&all, command, Shell::Posix, Path::new("/espace"), false);
            assert_eq!(found.map(|(owner, _)| owner.agent.as_str()), Some("mails"), "{command}");
        }
        for command in [
            r"olk.exe list",
            r#"& "C:\Users\a\AppData\Local\bin\olk.exe" list"#,
            r"C:\Users\a\bin\olk.cmd list",
            r#"'C:\Program Files\PowerShell\7\pwsh.exe' -Command 'olk list | ConvertFrom-Json'"#,
            r"$mails = olk list",
            r"$(olk list)",
            r"cmd /c olk list",
            r"Start-Process olk -ArgumentList list",
        ] {
            assert!(owner_of(&all, command, Shell::PowerShell, Path::new(r"C:\espace"), true).is_some(), "{command}");
        }
    }

    #[test]
    fn a_command_that_only_names_the_skill_passes() {
        let all = mails();
        for command in [
            "alfred send_to_agent --agent mails \"Lance olk list ; olk read 12, avec /u/a/.claude/skills/olk\"",
            "grep olk notes.md",
            "echo olk",
            "find . -name olk",
            "python3 compte.py olk",
            "ls /u/a/.claude/skills",
            "cat /u/a/.claude/skills/olk-ancien/notes.md",
            "git commit -m 'olk; olk list'",
            "curl https://exemple.fr/olk",
        ] {
            assert!(owner_of(&all, command, Shell::Posix, Path::new("/espace"), false).is_none(), "{command}");
        }
        assert!(owner_of(&[], "olk list", Shell::Posix, Path::new("/"), false).is_none());
    }
}
