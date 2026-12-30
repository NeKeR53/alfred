//! Dossiers déjà donnés à une session : le dossier principal, l’espace, ses skills et les dossiers de la fiche, lus à
//! l’instant (AP-118, `docs/agents-et-pastille.md`). Le harnais demande parfois un accord dedans : un lien, un dossier
//! ajouté depuis l’ouverture, une commande qu’il ne connaît pas. L’accord est déjà donné : Alfred le transmet, sans carte.
//! Il ne refuse jamais rien ici : dans le doute, la carte reste.

use std::path::{Path, PathBuf};

use super::opencode::enclosure::{covers, real};
use super::session::{Autonomy, StartOptions};
use crate::agents::agent_skill_fence::AgentFolder;
use crate::kernel::state::AppState;

/// Au-delà, une commande n’est pas lue : la carte reste.
const MAX_WORDS: usize = 2000;

#[derive(Debug, Clone, Default)]
pub struct OwnFolders {
    cwd: PathBuf,
    autonomy: Autonomy,
    /// Dossier principal, espace et dossiers du module (écriture), skills (lecture).
    base: Vec<AgentFolder>,
    /// Skills non cochés : jamais « déjà donnés », même dans l’espace.
    closed: Vec<PathBuf>,
    agent: Option<String>,
}

impl OwnFolders {
    pub fn of(options: &StartOptions) -> Self {
        let folder = |writable: bool| move |path: String| AgentFolder { path: path.into(), writable };
        let mut base: Vec<AgentFolder> = options.roots().into_iter().map(folder(true)).collect();
        base.extend(options.skill_dirs.iter().cloned().map(folder(false)));
        Self {
            cwd: PathBuf::from(&options.cwd),
            autonomy: options.autonomy,
            base,
            closed: options.closed_dirs.iter().map(PathBuf::from).collect(),
            agent: options.fenced_agent.clone().filter(|_| !options.one_shot),
        }
    }

    fn now(&self, state: &AppState) -> Vec<AgentFolder> {
        let card = self.agent.iter().flat_map(|agent| crate::agents::agent_folders::fence_folders(state, agent));
        self.base.iter().cloned().chain(card).collect()
    }

    /// Tous ces chemins sont-ils déjà donnés ? Aucun chemin : inconnu, donc non.
    pub fn hold(&self, state: &AppState, paths: &[String], write: bool) -> bool {
        let folders = self.now(state);
        !paths.is_empty() && paths.iter().all(|path| self.holds(&folders, &self.cwd.join(path), write))
    }

    fn holds(&self, folders: &[AgentFolder], path: &Path, write: bool) -> bool {
        let closed = self.closed.iter().any(|dir| path.starts_with(dir) || real(path).starts_with(real(dir)));
        !closed && covers(folders, path, write)
    }

    /// Cette commande ne cite-t-elle que des chemins où l’agent écrit déjà ? Un dossier en lecture seule cité garde sa
    /// carte : rien ne dit si la commande y écrit.
    pub fn keep(&self, state: &AppState, command: &str, windows: bool) -> bool {
        let Some(cited) = cited_paths(command, &self.cwd, windows) else { return false };
        let folders = self.now(state);
        self.holds(&folders, &self.cwd, true) && cited.iter().all(|path| self.holds(&folders, path, true))
    }

    /// Une carte ou un refus se lit d’un coup d’œil dans le journal : quoi, où, quel mode, quels dossiers.
    pub fn log(&self, state: &AppState, harness: &str, decision: &str, what: &str) {
        let level = |folder: AgentFolder| format!("{} ({})", folder.path.display(), if folder.writable { "écriture" } else { "lecture" });
        let folders: Vec<String> = self.now(state).into_iter().map(level).collect();
        log::warn!(
            "{harness}, {decision} : {} | mode {:?} | dossiers donnés : {}",
            what.chars().take(400).collect::<String>(),
            self.autonomy,
            folders.join(", ")
        );
    }
}

/// Un mot d’une commande ; `head` : il est à la place du programme.
struct Word {
    text: String,
    head: bool,
}

/// Chemins cités par une commande ; `None` : elle calcule ses chemins (variable, substitution), ou sort de son dossier
/// d’une façon qui ne se lit pas.
fn cited_paths(command: &str, cwd: &Path, windows: bool) -> Option<Vec<PathBuf>> {
    if command.contains(['$', '`']) || (windows && command.contains('%')) {
        return None;
    }
    let mut words = Vec::new();
    split(command, windows, true, &mut words);
    let named = |names: &[&str]| words.iter().any(|word| names.contains(&word.text.to_lowercase().as_str()));
    let climbs = words.iter().any(|word| word.text.split(['/', '\\']).any(|part| part == ".."));
    if words.len() > MAX_WORDS || named(&["sudo", "doas", "runas"]) || (climbs && named(&["cd", "pushd", "chdir", "set-location", "sl"])) {
        return None;
    }
    let mut found = Vec::new();
    for word in &words {
        // `-I/chemin`, `@/chemin` : le chemin est collé à l’option.
        let text = match word.text.chars().next() {
            Some('-') => word.text.find(['/', '~']).map_or("", |at| &word.text[at..]),
            Some('@') => &word.text[1..],
            _ => word.text.as_str(),
        };
        if text.starts_with('~') {
            let rest = text[1..].strip_prefix(['/', '\\']).or(text[1..].is_empty().then_some(""))?;
            found.push(crate::kernel::layout::home_dir()?.join(rest));
        } else if absolute(text, windows) {
            if !(word.head && system_program(text)) && !text.starts_with("/dev/std") && !["/dev/null", "/dev/tty"].contains(&text) {
                // Git Bash : `/c/Users` est `C:/Users`.
                let bash = windows && text.starts_with('/') && text.as_bytes().get(2) == Some(&b'/');
                found.push(if bash { PathBuf::from(format!("{}:{}", &text[1..2], &text[2..])) } else { PathBuf::from(text) });
            }
        } else if !text.is_empty() {
            let path = cwd.join(text);
            // Un nom qui existe peut être un lien vers l’extérieur, même pour un fichier à y créer ; un autre mot n’est
            // pas un chemin.
            let mut parts = text.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".");
            let known = parts.next().is_some_and(|first| cwd.join(first).symlink_metadata().is_ok());
            if known || parts.any(|part| part == "..") {
                found.push(path);
            }
        }
    }
    Some(found)
}

/// Un programme du système, à la place du programme : le lancer ne lit aucun fichier de l’utilisateur.
fn system_program(path: &str) -> bool {
    !path.contains("..") && ["/bin/", "/sbin/", "/usr/", "/opt/homebrew/"].iter().any(|dir| path.starts_with(dir))
}

/// `https://…` (coupé en `//…`) et `</div>` ne sont pas des chemins : rien ne se crée à la racine d’un disque.
fn absolute(text: &str, windows: bool) -> bool {
    if windows {
        let bytes = text.as_bytes();
        let drive = bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        // `/i` est une option ; `/c/Users` est un chemin de Git Bash.
        return drive || text.starts_with(r"\\") || (text.starts_with('/') && text[1..].contains('/') && !text.starts_with("//"));
    }
    let Some(rest) = text.strip_prefix('/') else { return false };
    if rest.starts_with('/') && !rest.starts_with("//") {
        return false;
    }
    let first = rest.trim_start_matches('/').split('/').next().unwrap_or_default();
    first.is_empty() || Path::new("/").join(first).symlink_metadata().is_ok()
}

/// Coupe une commande en mots. Un texte entre guillemets qui n’est pas un chemin (`python -c "…"`) se coupe à son tour.
fn split(command: &str, windows: bool, mut head: bool, words: &mut Vec<Word>) {
    fn push(text: &mut String, head: &mut bool, words: &mut Vec<Word>) {
        if !text.is_empty() {
            words.push(Word { text: std::mem::take(text), head: *head });
            *head = false;
        }
    }
    let mut word = String::new();
    let mut chars = command.chars().peekable();
    while let Some(next) = chars.next() {
        match next {
            '\\' if !windows => word.extend(chars.next()),
            '"' | '\'' => {
                let mut inner = String::new();
                while let Some(quoted) = chars.next() {
                    match quoted {
                        end if end == next => break,
                        '\\' if !windows && next == '"' => inner.extend(chars.next()),
                        other => inner.push(other),
                    }
                }
                let path = inner.starts_with(['/', '~', '.', '\\']) || inner.as_bytes().get(1) == Some(&b':');
                let several = inner.contains(" /") || inner.contains(" ~") || inner.contains(['\'', '"', '(']);
                if !word.is_empty() || (path && !several) || !inner.contains(|c: char| !c.is_alphanumeric()) {
                    word.push_str(&inner);
                } else {
                    split(&inner, windows, false, words);
                    head = false;
                }
            }
            ';' | '|' | '&' | '(' | '\n' => {
                push(&mut word, &mut head, words);
                head = true;
            }
            ':' if !windows => push(&mut word, &mut head, words),
            ')' | '<' | '>' | '{' | '}' | '[' | ']' | ',' | '=' => push(&mut word, &mut head, words),
            space if space.is_whitespace() => push(&mut word, &mut head, words),
            other => word.push(other),
        }
        if words.len() > MAX_WORDS {
            return;
        }
    }
    push(&mut word, &mut head, words);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_command_is_already_agreed_only_inside_the_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["projet/src", "Mes rapports", "Factures", "Ailleurs"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        std::os::unix::fs::symlink(root.join("Ailleurs"), root.join("projet/sortie")).unwrap();
        std::os::unix::fs::symlink(root.join("Mes rapports"), root.join("lien")).unwrap();
        let state = AppState::new(&root.join("data")).unwrap();
        let folder = |name: &str, writable| AgentFolder { path: root.join(name), writable };
        let own = OwnFolders {
            cwd: root.join("projet"),
            base: vec![folder("projet", true), folder("Mes rapports", true), folder("Factures", false)],
            closed: vec![root.join("projet/ferme")],
            ..OwnFolders::default()
        };
        let at = |command: &str| command.replace("@", &root.to_string_lossy());
        for command in [
            "npm test",
            "python3 src/a.py --out=resultat.txt 2>/dev/null",
            "/usr/bin/python3 a.py",
            "python3 '@/Mes rapports/a.py'",
            r"cp a.txt @/Mes\ rapports/a.txt",
            "python3 -c \"open('@/Mes rapports/p.txt','w').write('</div>')\"",
            "cd '@/Mes rapports' && python3 a.py",
            "cat @/lien/a.txt; curl https://exemple.fr/a/b",
            "sed -i '' s/a/b/ src/a.py",
            "git status && ls src/../src",
        ] {
            assert!(own.keep(&state, &at(command), false), "déjà accordé : {command}");
        }
        for command in [
            "cat @/Ailleurs/a.txt",
            "rm -rf '@/Ailleurs'",
            "python3 -c \"open('@/Ailleurs/p.txt','w')\"",
            "echo x >@/Ailleurs/a.txt",
            "gcc -I@/Ailleurs a.c",
            "cat sortie/a.txt",
            "echo x > ./sortie/neuf.txt",
            "cat ../Ailleurs/a.txt",
            "cd src && cat ../../Ailleurs/a.txt",
            "cat ~/.ssh/config",
            "cat $HOME/a",
            "cat `echo /etc/hosts`",
            "sudo ls",
            "ls /",
            "cat /etc/hosts",
            "python3 @/Factures/a.py",
            "cat ferme/SKILL.md @/projet/ferme/a",
        ] {
            assert!(!own.keep(&state, &at(command), false), "la carte reste : {command}");
        }
        let text = |path: PathBuf| vec![path.to_string_lossy().to_string()];
        assert!(own.hold(&state, &text(root.join("lien/neuf.txt")), true) && own.hold(&state, &text(root.join("Factures/a")), false));
        assert!(!own.hold(&state, &text(root.join("Factures/a")), true) && !own.hold(&state, &[], false));
    }

    #[test]
    fn windows_commands_name_their_paths() {
        let cited = |command: &str| {
            cited_paths(command, Path::new("espace"), true).map(|paths| paths.iter().map(|path| path.to_string_lossy().to_string()).collect::<Vec<_>>())
        };
        assert_eq!(cited(r"Get-Content 'C:\Users\a\Mes rapports\lu.txt'"), Some(vec![r"C:\Users\a\Mes rapports\lu.txt".to_string()]));
        assert_eq!(cited(r"findstr /i mot D:\x\y.txt"), Some(vec![r"D:\x\y.txt".to_string()]));
        assert_eq!(cited("cat /c/Users/a/lu.txt"), Some(vec!["c:/Users/a/lu.txt".to_string()]));
        assert_eq!(cited(r"type \\serveur\partage\a.txt"), Some(vec![r"\\serveur\partage\a.txt".to_string()]));
        assert_eq!(cited(r"Get-Content $env:USERPROFILE\a.txt"), None);
        assert_eq!(cited(r"type %USERPROFILE%\a.txt"), None);
        assert_eq!(cited(r"cd src; type ..\..\a.txt"), None);
    }
}
