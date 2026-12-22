//! Passage d’automatisation, sans personne pour répondre (AP-68, `docs/agents-et-pastille.md`).
//!
//! Un passage s’exécute avec le mode d’Alfred. Là où le harnais demande un accord, une carte attendrait pour toujours :
//! le cœur répond au moment de la demande. En « Demander », la demande passe, sauf si elle touche une limite que
//! l’utilisateur a posée (skill non coché, dossier en lecture seule) ou les modules. Avec une limite choisie à la main
//! (« Écrire dans son dossier », « Accord à chaque action »), elle est refusée. Un refus dit toujours la commande et sa
//! raison, à l’agent et dans le compte rendu du passage.
//!
//! Ce contrôle lit la commande, pas ce que fait le programme qu’elle lance : un script qui écrirait lui-même dans un
//! dossier en lecture seule n’est arrêté que par le bac à sable du harnais, quand il en a un.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::session::{Autonomy, StartOptions};
use crate::state::AppState;

/// Refus gardés par passage : au-delà, le compte rendu n’en dirait pas plus.
const MAX_REFUSALS: usize = 10;

/// Limites de la fiche que la demande ne doit pas toucher.
#[derive(Debug, Clone, Default)]
pub struct Limits {
    denied: Vec<PathBuf>,
    read_only: Vec<PathBuf>,
}

impl Limits {
    pub fn of(options: &StartOptions) -> Self {
        let paths = |dirs: &[String]| dirs.iter().map(PathBuf::from).collect::<Vec<_>>();
        let read_only = options.agent_folders.iter().filter(|folder| !folder.writable).map(|folder| folder.path.clone()).collect();
        Self { denied: paths(&options.denied_dirs), read_only }
    }

    /// Seulement les dossiers en lecture seule de la fiche : un skill absent de la fiche n’est pas fermé (AP-96).
    pub fn folders(options: &StartOptions) -> Self {
        Self { denied: Vec::new(), ..Self::of(options) }
    }
}

/// Ce que le harnais demande.
#[derive(Debug, Clone, Copy)]
pub enum Request<'a> {
    Command { command: &'a str, cwd: &'a Path },
    /// Fichiers modifiés par un outil du harnais. Aucun : le harnais ne dit pas lesquels.
    Write(&'a [String]),
    Read(&'a [String]),
    /// Autre outil : web, sous-agent.
    Other(&'a str),
}

impl Request<'_> {
    fn shown(&self) -> String {
        match self {
            Self::Command { command, .. } => {
                let (_, script) = crate::harness_commands::unwrapped(command, shell());
                script.chars().take(300).collect()
            }
            Self::Write(paths) | Self::Read(paths) => paths.join(", "),
            Self::Other(tool) => (*tool).to_string(),
        }
    }
}

fn shell() -> crate::harness_commands::Shell {
    if cfg!(windows) { crate::harness_commands::Shell::PowerShell } else { crate::harness_commands::Shell::Posix }
}

/// La conversation est-elle celle d’un passage d’automatisation, ou d’un de ses délégués ? Personne n’y répond.
pub fn is_run(state: &AppState, conversation: &str) -> bool {
    crate::agent_tools::scope_of(state, conversation).is_some_and(|scope| is_run_scope(&scope))
}

pub fn is_run_scope(scope: &crate::app_db::AgentScope) -> bool {
    scope.module.starts_with("automatisation:")
}

/// Réponse à une demande d’accord du harnais dans un passage : `Ok`, elle passe ; `Err`, le refus et sa raison. `None` :
/// quelqu’un peut répondre, ou le mode ne demande jamais rien ; le harnais garde ses règles.
pub fn answer(state: &AppState, conversation: Option<&str>, autonomy: Autonomy, limits: &Limits, request: Request<'_>) -> Option<Result<(), String>> {
    let conversation = conversation?;
    if autonomy == Autonomy::Auto || !is_run(state, conversation) {
        return None;
    }
    let verdict = match autonomy {
        Autonomy::Ask => judge(limits, request, cfg!(windows)),
        Autonomy::Workspace => Err("cet agent est réglé sur « Seulement dans son dossier » : rien n’en sort".to_string()),
        _ => Err("cet agent demande un accord à chaque action, et personne ne peut répondre pendant un passage".to_string()),
    };
    if let Err(reason) = &verdict {
        note(state, conversation, &request.shown(), reason);
    }
    Some(verdict.map_err(|reason| {
        format!("Refusé : {reason}. Ne contourne pas ce refus. Dis dans ton compte rendu la commande refusée et cette raison.")
    }))
}

fn judge(limits: &Limits, request: Request<'_>, windows: bool) -> Result<(), String> {
    let closed = |dir: &Path| format!("le dossier {} n’est pas permis à cet agent", dir.display());
    let read_only = |dir: &Path| format!("le dossier {} est en lecture seule pour cet agent", dir.display());
    match request {
        Request::Other(_) => Ok(()),
        Request::Write([]) => Err("le harnais ne dit pas quel fichier il modifie".into()),
        Request::Read(paths) | Request::Write(paths) => {
            let within = |dirs: &[PathBuf]| dirs.iter().find(|dir| paths.iter().any(|path| under(path, dir, windows))).cloned();
            if let Some(dir) = within(&limits.denied) {
                return Err(closed(&dir));
            }
            match within(&limits.read_only).filter(|_| matches!(request, Request::Write(_))) {
                Some(dir) => Err(read_only(&dir)),
                None => Ok(()),
            }
        }
        Request::Command { command, cwd } => {
            let (_, script) = crate::harness_commands::unwrapped(command, shell());
            if let Some(dir) = limits.denied.iter().find(|dir| mentions(&script, dir, cwd, windows)) {
                return Err(closed(dir));
            }
            match limits.read_only.iter().find(|dir| writes_in(&script, dir, cwd, windows)) {
                Some(dir) => Err(read_only(dir)),
                None => Ok(()),
            }
        }
    }
}

/// Chemin écrit d’une seule façon : barres droites et, sous Windows, minuscules et lettre de disque de Git Bash.
fn plain(text: &str, windows: bool) -> String {
    if !windows {
        return text.to_string();
    }
    let text = text.replace('\\', "/").to_lowercase();
    text.strip_prefix("//?/").map(str::to_string).unwrap_or(text)
}

fn under(path: &str, dir: &Path, windows: bool) -> bool {
    let known = |path: &Path| plain(&super::real(path).to_string_lossy(), windows).trim_end_matches('/').to_string();
    // Un fichier à créer n’existe pas encore : son dossier se compare, liens suivis.
    let target = Path::new(path);
    let target = match (target.exists(), target.parent(), target.file_name()) {
        (false, Some(parent), Some(name)) => super::real(parent).join(name),
        _ => target.to_path_buf(),
    };
    let (path, dir) = (known(&target), known(dir));
    path == dir || path.starts_with(&format!("{dir}/"))
}

/// Les façons d’écrire ce dossier dans une commande : absolu, par le dossier de l’utilisateur, relatif au dossier courant.
fn spellings(dir: &Path, cwd: &Path, windows: bool) -> Vec<String> {
    let mut found = Vec::new();
    let home = crate::dispatch::home_dir();
    for dir in [dir.to_path_buf(), super::real(dir)] {
        let absolute = plain(&dir.to_string_lossy(), windows).trim_end_matches('/').to_string();
        if windows && absolute.as_bytes().get(1) == Some(&b':') {
            found.push(format!("/{}{}", &absolute[..1], &absolute[2..]));
        }
        found.push(absolute);
        if let Some(rest) = home.as_ref().and_then(|home| dir.strip_prefix(home).ok()) {
            let rest = plain(&rest.to_string_lossy(), windows);
            let homes: &[&str] = if windows { &["~", "$home", "$env:userprofile", "%userprofile%"] } else { &["~", "$HOME", "${HOME}"] };
            found.extend(homes.iter().map(|home| format!("{home}/{rest}")));
        }
        for cwd in [cwd.to_path_buf(), super::real(cwd)] {
            found.extend(dir.strip_prefix(&cwd).ok().map(|rest| plain(&rest.to_string_lossy(), windows)));
        }
    }
    found.retain(|spelling| !spelling.is_empty());
    found.sort();
    found.dedup();
    found
}

/// `text` cite-t-il ce chemin, comme chemin entier ou comme début d’un chemin ?
fn cites(text: &str, path: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(path).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        // `./modules` et `../espace/modules` citent aussi un chemin relatif.
        let starts = before.is_none_or(|c| !part(c) && c != '.' && (c != '/' || path.starts_with('/') || text[..at].ends_with("./")));
        starts && text[at + path.len()..].chars().next().is_none_or(|c| !part(c))
    })
}

/// La commande cite-t-elle ce dossier, sous une de ses écritures ?
pub fn mentions(command: &str, dir: &Path, cwd: &Path, windows: bool) -> bool {
    let text = plain(command, windows);
    if spellings(dir, cwd, windows).iter().any(|spelling| cites(&text, spelling)) {
        return true;
    }
    // `cd <dossier au-dessus> && cat <dossier>/…`
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else { return false };
    let name = plain(&name.to_string_lossy(), windows);
    ["cd ", "pushd ", "set-location "].iter().any(|word| text.to_lowercase().contains(word))
        && spellings(parent, cwd, windows).iter().any(|spelling| cites(&text, spelling))
        && cites(&text, &name)
}

/// Commandes qui écrivent dans tout chemin qu’elles citent.
const WRITERS: [&str; 24] = [
    "rm", "mv", "tee", "touch", "mkdir", "rmdir", "dd", "truncate", "chmod", "chown", "unlink", "git", "del", "ren", "move", "rd",
    "remove-item", "move-item", "rename-item", "new-item", "set-content", "add-content", "out-file", "clear-content",
];

/// Commandes qui écrivent dans leur dernier chemin seulement : les autres sont lus.
const COPIERS: [&str; 6] = ["cp", "ln", "rsync", "install", "copy", "copy-item"];

fn writes_in(command: &str, dir: &Path, cwd: &Path, windows: bool) -> bool {
    if !mentions(command, dir, cwd, windows) {
        return false;
    }
    let text = plain(command, windows);
    let spelled = spellings(dir, cwd, windows);
    let cited = |text: &str| spelled.iter().any(|spelling| cites(text, spelling));
    let redirected = text.split('>').skip(1).any(|after| {
        let after = after.trim_start_matches('>').trim_start();
        cited(after.split([' ', ';', '|', '&', '\n']).next().unwrap_or_default())
    });
    let moved_in = text.to_lowercase().contains("cd ") || text.contains("set-location ");
    redirected
        || text.split([';', '|', '&', '\n']).any(|part| {
            let words: Vec<&str> = part.split_whitespace().skip_while(|word| matches!(*word, "sudo" | "env" | "command")).collect();
            let Some(program) = words.first().map(|word| word.rsplit('/').next().unwrap_or(word).trim_matches(['"', '\'']).to_lowercase()) else {
                return false;
            };
            let program = program.strip_suffix(".exe").unwrap_or(&program);
            if program == "sed" {
                return words.iter().any(|word| word.starts_with("-i") || *word == "--in-place") && (cited(part) || moved_in);
            }
            if COPIERS.contains(&program) {
                return words.last().is_some_and(|last| cited(last));
            }
            WRITERS.contains(&program) && (cited(part) || moved_in)
        })
}

fn refusals() -> &'static Mutex<HashMap<String, Vec<String>>> {
    static REFUSALS: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    REFUSALS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Garde un refus pour le compte rendu du passage ; celui d’un délégué va au passage qui l’a lancé.
fn note(state: &AppState, conversation: &str, shown: &str, reason: &str) {
    let run = if super::delegation::is_delegate_conversation(state, conversation) {
        super::delegation::coordinator_of(state, conversation).unwrap_or_else(|| conversation.to_string())
    } else {
        conversation.to_string()
    };
    let Ok(mut all) = refusals().lock() else { return };
    let noted = all.entry(run).or_default();
    let line = format!("- {shown} : {reason}");
    if noted.len() < MAX_REFUSALS && !noted.contains(&line) {
        noted.push(line);
    }
}

/// Refus du passage qui finit, à dire dans son compte rendu. `None` : tout est passé.
pub fn take(conversation: &str) -> Option<String> {
    refusals().lock().ok()?.remove(conversation).filter(|lines| !lines.is_empty()).map(|lines| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits { denied: vec!["/espace/skills/secret".into()], read_only: vec!["/espace/modules".into(), "/Users/a/Factures".into()] }
    }

    fn verdict(command: &str) -> Result<(), String> {
        judge(&limits(), Request::Command { command, cwd: Path::new("/espace") }, false)
    }

    /// Ce que le bac à sable bloquait passe : enchaînement, fichier de sortie, `uvx`, script écrit par l’agent, réseau.
    #[test]
    fn a_command_outside_the_limits_passes() {
        for command in [
            "olk list && olk read 12",
            "olk list > /tmp/mails.json",
            "uvx outlook-cli list",
            "python3 /espace/essai.py",
            "/bin/zsh -lc 'curl https://exemple.fr | jq .'",
            "cat /espace/modules/notes/module.json",
            "cp /Users/a/Factures/mars.pdf /espace/mars.pdf",
            "python3 lire.py /Users/a/Factures/mars.pdf 2>&1",
            "ls /espace/modules-anciens && rm /espace/modules-anciens/a",
        ] {
            assert_eq!(verdict(command), Ok(()), "{command}");
        }
    }

    #[test]
    fn a_limit_of_the_user_still_holds_and_says_why() {
        for command in [
            "cat /espace/skills/secret/SKILL.md",
            "cat skills/secret/SKILL.md",
            "cat ./skills/secret/SKILL.md",
            "cd /espace/skills && cat secret/SKILL.md",
        ] {
            assert!(verdict(command).unwrap_err().contains("/espace/skills/secret"), "{command}");
        }
        for command in [
            "echo x > modules/notes/module.json",
            "echo x >> /espace/modules/notes/module.json",
            "rm -rf /espace/modules/notes",
            "cp /tmp/a.pdf /Users/a/Factures/a.pdf",
            "sed -i '' s/a/b/ /espace/modules/notes/module.json",
            "olk list | tee /Users/a/Factures/liste.txt",
            "cd modules && rm -r notes",
        ] {
            assert!(verdict(command).unwrap_err().contains("lecture seule"), "{command}");
        }
        // Un outil de fichier donne un vrai chemin : il se compare avec les règles du poste.
        let limits = limits();
        assert!(judge(&limits, Request::Write(&["/espace/modules/a.json".into()]), cfg!(windows)).is_err());
        assert!(judge(&limits, Request::Read(&["/espace/modules/a.json".into()]), cfg!(windows)).is_ok());
        assert!(judge(&limits, Request::Read(&["/espace/skills/secret/SKILL.md".into()]), cfg!(windows)).is_err());
        assert!(judge(&limits, Request::Write(&["/espace/notes.md".into()]), cfg!(windows)).is_ok());
    }

    #[test]
    fn windows_paths_are_read_in_every_spelling() {
        let limits = Limits { denied: vec![r"C:\espace\skills\secret".into()], read_only: vec![r"C:\espace\modules".into()] };
        let verdict = |command: &str| judge(&limits, Request::Command { command, cwd: Path::new(r"C:\espace") }, true);
        assert!(verdict(r"Get-Content C:\Espace\Skills\Secret\SKILL.md").is_err());
        assert!(verdict("cat /c/espace/skills/secret/SKILL.md").is_err());
        assert!(verdict(r"Set-Content C:\espace\modules\a.json 1").is_err());
        assert!(verdict(r"olk list > C:\espace\mails.json").is_ok());
    }
}
