//! Commandes d’un agent, telles que son harnais les montre, et ce qu’Alfred accepte sans demander : la CLI `alfred`, et
//! les scripts et les commandes des skills permis, lancés seuls (AP-59, AP-67).
//!
//! Codex envoie la commande enveloppée dans son shell : `/bin/zsh -lc '…'` sur un Mac, `'C:\…\powershell.exe' -Command
//! '…'` sous Windows. Sans défaire cette enveloppe, Alfred ne reconnaissait sous Windows ni `alfred memory_search`, ni
//! le script d’un skill autorisé : en « Écrire dans son dossier », il les refusait sans le dire.
//!
//! Une commande ne passe que si elle est comprise en entier. Un enchaînement, une redirection, une substitution ou un
//! interpréteur rangé ailleurs que chez le système ne passent jamais.

use std::path::Path;

/// Shell qui lira la commande : ses guillemets et ses pièges diffèrent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
}

/// Mise en UTF-8 que Codex ajoute devant une commande PowerShell.
const UTF8_PREFIXES: [&str; 2] =
    ["try { [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 } catch {}", "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8"];

/// Nom d’un programme : sans dossier ni `.exe`, en minuscules.
pub fn program_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

/// Découpe une ligne d’arguments citée comme le fait Codex (`shlex`) ; `None` : guillemet non fermé.
fn shell_words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => words.extend(word.take()),
            '\'' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\' | '$' | '`') => word.push(c),
                            c => word.extend(['\\', c]),
                        },
                        c => word.push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(chars.next()?),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

/// La commande sans l’enveloppe de son shell, et le shell qui la lit. `shell` : celui d’une commande sans enveloppe.
pub fn unwrapped(command: &str, shell: Shell) -> (Shell, String) {
    let command = command.trim();
    let plain = || (shell, command.to_string());
    let Some(words) = shell_words(command) else { return plain() };
    let Some((program, rest)) = words.split_first() else { return plain() };
    match program_name(program).as_str() {
        "bash" | "zsh" | "sh" => match rest {
            [flag, script] if matches!(flag.as_str(), "-lc" | "-c") => (Shell::Posix, script.trim().to_string()),
            _ => plain(),
        },
        "powershell" | "pwsh" => {
            let at = rest.iter().position(|word| matches!(word.to_lowercase().as_str(), "-command" | "-c"));
            let Some(at) = at.filter(|at| *at + 2 == rest.len()) else { return plain() };
            let mut script = rest[at + 1].trim();
            for prefix in UTF8_PREFIXES {
                if let Some(rest) = script.strip_prefix(prefix) {
                    script = rest.trim_start_matches(';').trim();
                }
            }
            (Shell::PowerShell, script.to_string())
        }
        _ => plain(),
    }
}

/// Mots qui précèdent un programme sans en être un.
const BEFORE_A_PROGRAM: [&str; 18] =
    ["sudo", "env", "exec", "nohup", "time", "eval", "builtin", "command", "do", "then", "else", "elif", "if", "while", "until", "!", "return", "in"];

/// Toutes les commandes simples d’un script, pour REFUSER l’une d’elles : large, à l’inverse de `commands_of`, qui n’accepte
/// que ce qu’il comprend en entier. Entre aussi dans `$(…)` et dans `bash -c "…"`.
pub fn simple_commands(shell: Shell, script: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    collect_commands(shell, script, 0, &mut found);
    found
}

fn collect_commands(shell: Shell, script: &str, depth: usize, found: &mut Vec<Vec<String>>) {
    if depth > 4 {
        return;
    }
    let power = shell == Shell::PowerShell;
    let mut commands: Vec<Words> = vec![Vec::new()];
    let mut inner: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = script.chars().peekable();
    let push = |commands: &mut Vec<Words>, word: &mut Option<String>| commands.last_mut().into_iter().for_each(|words| words.extend(word.take()));
    while let Some(c) = chars.next() {
        match c {
            '\'' => word.get_or_insert_default().extend(chars.by_ref().take_while(|c| *c != '\'')),
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' if !power => text.extend(chars.next()),
                        c => text.push(c),
                    }
                }
                // Une substitution entre guillemets s’exécute.
                for (at, _) in text.match_indices("$(") {
                    inner.push(text[at + 2..].trim_end_matches(')').to_string());
                }
                if !power {
                    inner.extend(text.split('`').skip(1).step_by(2).map(str::to_string));
                }
                word.get_or_insert_default().push_str(&text);
            }
            '\\' if !power => match chars.next() {
                Some('\n') | None => {}
                Some(c) => word.get_or_insert_default().push(c),
            },
            ' ' | '\t' => push(&mut commands, &mut word),
            '`' if power => word.get_or_insert_default().extend(chars.next()),
            ';' | '|' | '&' | '\n' | '\r' | '(' | ')' | '{' | '}' | '`' => {
                push(&mut commands, &mut word);
                commands.push(Vec::new());
            }
            c => word.get_or_insert_default().push(c),
        }
    }
    push(&mut commands, &mut word);
    for words in commands {
        let start = words
            .iter()
            .position(|word| {
                let assigned = word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
                !assigned && !BEFORE_A_PROGRAM.contains(&word.to_lowercase().as_str())
            })
            .unwrap_or(words.len());
        let mut words = words[start..].to_vec();
        // PowerShell : `$mails = olk list`.
        if power && words.len() > 2 && words[0].starts_with('$') && words[1] == "=" {
            words.drain(..2);
        }
        let Some(program) = words.first() else { continue };
        let nested = match program_name(program).as_str() {
            "bash" | "zsh" | "sh" | "dash" => words.iter().position(|word| word.starts_with('-') && !word.starts_with("--") && word.ends_with('c')).map(|at| (Shell::Posix, at)),
            "powershell" | "pwsh" => words.iter().position(|word| matches!(word.to_lowercase().as_str(), "-command" | "-c")).map(|at| (Shell::PowerShell, at)),
            "cmd" => words.iter().position(|word| matches!(word.to_lowercase().as_str(), "/c" | "/k")).map(|at| (Shell::PowerShell, at)),
            _ => None,
        };
        match nested {
            Some((shell, at)) => collect_commands(shell, &words[at + 1..].join(" "), depth + 1, found),
            None => found.push(words),
        }
    }
    for script in inner {
        collect_commands(shell, &script, depth + 1, found);
    }
}

/// Une commande simple : ses mots, sans rien que le shell exécuterait en plus.
type Words = Vec<String>;

/// Sorties d’erreur jointes ou jetées : elles ne touchent à aucun fichier.
const HARMLESS_REDIRECTIONS: [&str; 3] = ["2>&1", "2>/dev/null", "2>$null"];

/// Découpe `script` en commandes qui se suivent (`&&`, `;`), puis les filtres que la dernière traverse (`|`). `None` dès
/// qu’il y a autre chose : redirection vers un fichier, sous-commande, variable autre que le dossier de l’utilisateur.
fn commands_of(shell: Shell, script: &str, home: &str) -> Option<(Vec<Words>, Vec<Words>)> {
    let power = shell == Shell::PowerShell;
    let mut commands: Vec<Words> = vec![Vec::new()];
    // Rang de la première commande après un tube.
    let mut piped: Option<usize> = None;
    let mut word: Option<String> = None;
    let mut rest = script;
    // Le dossier de l’utilisateur est la seule variable lue : `$HOME/.claude/skills/…`.
    let home_at = |text: &str| -> Option<usize> {
        let names: &[&str] = if power { &["$env:USERPROFILE", "$env:HOME", "$HOME"] } else { &["${HOME}", "$HOME"] };
        names
            .iter()
            .find(|name| text.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name)))
            .map(|name| name.len())
            .filter(|len| !text[*len..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        if word.is_none() {
            let harmless = HARMLESS_REDIRECTIONS.iter().find(|known| rest.strip_prefix(**known).is_some_and(|next| next.is_empty() || next.starts_with([' ', '|', ';'])));
            if let Some(known) = harmless {
                rest = &rest[known.len()..];
                continue;
            }
        }
        match c {
            '|' if !after.starts_with('|') => {
                commands.last_mut()?.extend(word.take());
                commands.push(Vec::new());
                piped = piped.or(Some(commands.len() - 1));
                rest = after;
            }
            // Rien ne suit un filtre.
            ';' | '&' if piped.is_some() => return None,
            ' ' | '\t' => {
                commands.last_mut()?.extend(word.take());
                rest = after;
            }
            '\'' => {
                let end = after.find('\'')?;
                word.get_or_insert_default().push_str(&after[..end]);
                rest = &after[end + 1..];
            }
            '"' => {
                let word = word.get_or_insert_default();
                rest = after;
                loop {
                    let c = rest.chars().next()?;
                    let next = &rest[c.len_utf8()..];
                    match c {
                        '"' => {
                            rest = next;
                            break;
                        }
                        '`' => return None,
                        '$' => {
                            let len = home_at(rest)?;
                            word.push_str(home);
                            rest = &rest[len..];
                        }
                        '\\' if !power && next.starts_with(['"', '\\', '$', '`']) => {
                            word.push(next.chars().next()?);
                            rest = &next[1..];
                        }
                        c => {
                            word.push(c);
                            rest = next;
                        }
                    }
                }
            }
            '$' => {
                let len = home_at(rest)?;
                word.get_or_insert_default().push_str(home);
                rest = &rest[len..];
            }
            '~' if word.is_none() && (after.is_empty() || after.starts_with(['/', '\\', ' '])) => {
                word = Some(home.to_string());
                rest = after;
            }
            ';' => {
                commands.last_mut()?.extend(word.take());
                commands.push(Vec::new());
                rest = after;
            }
            '&' if after.starts_with('&') => {
                commands.last_mut()?.extend(word.take());
                commands.push(Vec::new());
                rest = &after[1..];
            }
            // PowerShell : `& "C:\…\run.ps1"` lance le fichier cité.
            '&' if power && word.is_none() && commands.last()?.is_empty() && after.starts_with(' ') => rest = after,
            '\\' if !power => {
                let next = after.chars().next().filter(|next| *next != '\n')?;
                word.get_or_insert_default().push(next);
                rest = &after[next.len_utf8()..];
            }
            '&' | '|' | '<' | '>' | '`' | '(' | ')' | '{' | '}' | '\n' | '\r' => return None,
            '@' if power && word.is_none() => return None,
            c => {
                word.get_or_insert_default().push(c);
                rest = after;
            }
        }
    }
    commands.last_mut()?.extend(word);
    if commands.len() > 1 && commands.last()?.is_empty() {
        commands.pop();
    }
    if commands.iter().any(Vec::is_empty) {
        return None;
    }
    let filters = commands.split_off(piped.unwrap_or(commands.len()));
    Some((commands, filters))
}

/// Un filtre lit seulement ce que la commande lui donne : ni fichier, ni autre programme (AP-67).
fn only_filters(words: &[String], power: bool) -> bool {
    let Some((program, rest)) = words.split_first() else { return false };
    if rest.iter().any(|word| word.contains(['/', '\\']) || word.contains("..")) {
        return false;
    }
    let (flags, values): (Vec<&String>, Vec<&String>) = rest.iter().partition(|word| word.starts_with('-'));
    let short = |known: &str| flags.iter().all(|flag| flag.len() > 1 && flag[1..].chars().all(|c| known.contains(c)));
    let numbers = values.iter().all(|value| value.chars().all(|c| c.is_ascii_digit()));
    match (power, program.to_lowercase().as_str()) {
        (true, "convertfrom-json" | "convertto-json" | "select-object" | "sort-object" | "measure-object" | "format-list" | "format-table" | "out-string") => true,
        (true, "select-string") => flags.iter().all(|flag| matches!(flag.to_lowercase().as_str(), "-pattern" | "-simplematch" | "-casesensitive")) && values.len() == 1,
        (_, "jq") => short("rceMsSa") && values.len() <= 1,
        (false, "grep") => short("ivcEonFw") && values.len() == 1,
        (false, "head" | "tail") => short("nc0123456789") && numbers,
        (false, "wc") => short("lwcm") && values.is_empty(),
        (false, "sort") => short("rnuf") && values.is_empty(),
        (false, "uniq") => short("cdu") && values.is_empty(),
        (false, "cat") => rest.is_empty(),
        _ => false,
    }
}

/// Programmes généraux : le nom d’un skill ou d’un script ne les ouvre jamais.
const GENERAL_PROGRAMS: [&str; 62] = [
    "alfred", "awk", "bash", "bun", "bunx", "cat", "chmod", "chown", "cmd", "cp", "curl", "dash", "dd", "del", "deno", "docker", "echo", "env",
    "eval", "exec", "find", "fish", "install", "kill", "ln", "make", "mkdir", "mv", "nc", "node", "npm", "npx", "open", "osascript", "perl", "php",
    "pip", "pip3", "pnpm", "powershell", "pwsh", "py", "python", "python3", "rd", "reg", "rm", "rmdir", "rsync", "ruby", "scp", "sed", "sh",
    "ssh", "start", "sudo", "tar", "tee", "test", "uv", "wget", "zsh",
];

/// Un nom qui peut désigner la commande propre à un skill (`olk`) : jamais un interpréteur ni un outil du système.
pub fn names_a_program(name: &str) -> bool {
    let plain = !name.is_empty() && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    let lower = name.to_lowercase();
    plain && !GENERAL_PROGRAMS.contains(&lower.as_str()) && !lower.starts_with("python")
}

/// Ce qu’un agent lance sans demande, hors de son bac à sable (AP-67).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Granted {
    /// Scripts (chemins absolus) des skills cochés, et de l’espace là où l’agent n’écrit pas.
    pub scripts: Vec<String>,
    /// Commandes propres aux skills cochés, par leur nom (`olk`).
    pub programs: Vec<String>,
    /// Dossiers de ces skills : `uv run --project <dossier> olk`.
    pub homes: Vec<String>,
}

/// La commande simple est-elle celle d’un skill coché : `olk …`, `olk.cmd …`, `uv run [--project <skill>] olk …` ?
fn runs_program(words: &[String], granted: &Granted, cwd: &str, windows: bool) -> bool {
    let named = |word: &str| -> bool {
        let folder = word.rfind(['/', '\\']).map(|at| &word[..at]);
        // Un programme cité par son chemin vient du système, de l’installation de l’utilisateur ou du skill, jamais d’un
        // dossier où l’agent aurait pu le poser.
        let installed = folder.is_none_or(|_| {
            let path = comparable(word, cwd, windows).to_lowercase();
            trusted_program(word, windows)
                || ["/.local/bin/", "\\.local\\bin\\", "\\appdata\\roaming\\npm\\", "/.cargo/bin/", "\\.cargo\\bin\\"].iter().any(|known| path.contains(known))
        });
        let name = program_name(word);
        let name = [".cmd", ".bat", ".ps1"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(&name);
        installed && names_a_program(name) && granted.programs.iter().any(|program| program.eq_ignore_ascii_case(name))
    };
    let Some((program, rest)) = words.split_first() else { return false };
    if named(program) {
        return true;
    }
    if program_name(program) != "uv" || !trusted_program(program, windows) && !program.contains(".local") {
        return false;
    }
    let Some(("run", rest)) = rest.split_first().map(|(first, rest)| (first.as_str(), rest)) else { return false };
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--quiet" | "-q" | "--no-sync" | "--frozen" | "--locked" | "--offline" => {}
            // Le projet est celui du skill : ailleurs, l’agent choisirait lui-même ce qui se lance.
            "--project" | "--directory" => {
                let Some(folder) = rest.next().map(|folder| comparable(folder, cwd, windows)) else { return false };
                let within = granted.homes.iter().any(|home| {
                    let home = comparable(home, "", windows);
                    folder == home || folder.starts_with(&format!("{home}{}", if windows { '\\' } else { '/' }))
                });
                if !within {
                    return false;
                }
            }
            word => {
                return if word.contains(['/', '\\']) || word.ends_with(".py") {
                    runs_script(&[program.clone(), "run".into(), word.to_string()], &granted.scripts, cwd, windows)
                } else {
                    named(word)
                }
            }
        }
    }
    false
}

/// Chemin comparable : absolu depuis `cwd`, sans `.` ni `..`. Sous Windows : barres inverses, minuscules, sans `\\?\`,
/// et `/c/Users` de Git Bash devient `c:\users`.
fn comparable(path: &str, cwd: &str, windows: bool) -> String {
    let separator = if windows { '\\' } else { '/' };
    let native = |text: &str| {
        if !windows {
            return text.to_string();
        }
        let text = text.replace('/', "\\").to_lowercase();
        let text = text.strip_prefix("\\\\?\\").unwrap_or(&text).to_string();
        let bytes = text.as_bytes();
        let drive = bytes.len() >= 3 && bytes[0] == b'\\' && bytes[1].is_ascii_alphabetic() && bytes[2] == b'\\';
        if drive { format!("{}:{}", &text[1..2], &text[2..]) } else { text }
    };
    let path = native(path);
    let absolute = path.starts_with(separator) || (windows && path.as_bytes().get(1) == Some(&b':'));
    let whole = if absolute { path } else { format!("{}{separator}{path}", native(cwd)) };
    let root = whole.starts_with(separator);
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split(separator) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("{}{}", if root { separator.to_string() } else { String::new() }, parts.join(&separator.to_string()))
}

/// Un interpréteur se donne par son nom, ou par son chemin chez le système : un agent ne peut pas y déposer le sien.
fn trusted_program(program: &str, windows: bool) -> bool {
    if !program.contains(['/', '\\']) {
        return true;
    }
    let path = comparable(program, "", windows);
    if windows {
        let user = path.split_once("\\appdata\\local\\programs\\python\\").is_some_and(|(before, _)| before.matches('\\').count() == 2);
        return path.starts_with("c:\\program files") || path.starts_with("c:\\windows\\") || user;
    }
    ["/usr/bin/", "/bin/", "/usr/local/bin/", "/opt/homebrew/bin/"].iter().any(|root| path.starts_with(root))
}

/// Options permises entre l’interpréteur et le script, et si elles prennent une valeur. `None` : cet interpréteur ne
/// lance pas ce genre de fichier.
fn interpreter_flags(program: &str, extension: &str) -> Option<&'static [(&'static str, bool)]> {
    let python = program == "python" || program.strip_prefix("python").is_some_and(|version| version.chars().all(|c| c.is_ascii_digit() || c == '.'));
    Some(match extension {
        "py" if python || program == "py" => {
            &[("-u", false), ("-b", false), ("-e", false), ("-s", false), ("-i", false), ("-3", false), ("-x", true), ("-w", true)]
        }
        // `uv run [python] script.py` : `run` et `python` sont lus comme des options sans valeur.
        "py" if program == "uv" => &[("run", false), ("--script", false), ("--quiet", false), ("-q", false), ("--no-project", false), ("python", false), ("python3", false)],
        "sh" if matches!(program, "bash" | "sh" | "zsh") => &[("-e", false), ("-x", false)],
        "ps1" if matches!(program, "pwsh" | "powershell") => &[
            ("-noprofile", false),
            ("-nologo", false),
            ("-noninteractive", false),
            ("-executionpolicy", true),
            ("-ep", true),
            ("-file", false),
            ("-f", false),
        ],
        "js" | "mjs" | "cjs" if matches!(program, "node" | "bun") => &[("--no-warnings", false)],
        "bat" | "cmd" if program == "cmd" => &[("/d", false), ("/s", false), ("/c", false)],
        _ => return None,
    })
}

/// Extensions des fichiers d’un skill qui se lancent.
pub const SCRIPT_EXTENSIONS: [&str; 8] = ["py", "sh", "ps1", "js", "mjs", "cjs", "bat", "cmd"];

/// Cette commande simple lance-t-elle un de ces scripts ?
fn runs_script(words: &[String], scripts: &[String], cwd: &str, windows: bool) -> bool {
    let known = |word: &str| -> Option<String> {
        let path = comparable(word, cwd, windows);
        scripts.iter().any(|script| comparable(script, "", windows) == path).then_some(path)
    };
    let Some((program, rest)) = words.split_first() else { return false };
    // Un nom seul se cherche dans le PATH : seul un chemin désigne le script lui-même.
    if program.contains(['/', '\\']) && known(program).is_some() {
        return true;
    }
    if !trusted_program(program, windows) {
        return false;
    }
    let name = program_name(program);
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        if let Some(path) = known(word) {
            let extension = path.rsplit('.').next().unwrap_or_default();
            return interpreter_flags(&name, extension).is_some();
        }
        let lower = word.to_lowercase();
        let flag = SCRIPT_EXTENSIONS
            .iter()
            .filter_map(|extension| interpreter_flags(&name, extension))
            .flatten()
            .find(|(flag, _)| *flag == lower);
        match flag {
            Some((_, true)) => {
                rest.next();
            }
            Some((_, false)) => {}
            None => return false,
        }
    }
    false
}

/// `cd <dossier>` devant la commande : le dossier où elle se lance.
fn changes_folder(words: &[String]) -> Option<&str> {
    let (program, rest) = words.split_first()?;
    if !matches!(program.to_lowercase().as_str(), "cd" | "set-location" | "pushd") {
        return None;
    }
    match rest {
        [folder] => Some(folder),
        [flag, folder] if matches!(flag.to_lowercase().as_str(), "/d" | "-path" | "-literalpath") => Some(folder),
        _ => None,
    }
}

fn runs_granted_in(shell: Shell, script: &str, granted: &Granted, cwd: &str, home: &str, windows: bool) -> bool {
    let Some((commands, filters)) = commands_of(shell, script, home) else { return false };
    // Un filtre n’a qu’un nom : sa sortie revient à l’agent, comme celle de la commande.
    if !filters.iter().all(|filter| only_filters(filter, shell == Shell::PowerShell)) {
        return false;
    }
    let Some((last, before)) = commands.split_last() else { return false };
    let mut cwd = comparable(cwd, "", windows);
    for command in before {
        let Some(folder) = changes_folder(command) else { return false };
        cwd = comparable(folder, &cwd, windows);
    }
    runs_script(last, &granted.scripts, &cwd, windows) || runs_program(last, granted, &cwd, windows)
}

/// La commande lance un script ou un programme accordé, seule, après un `cd`, ou suivie de filtres. `cwd` : le dossier où le
/// harnais la lance.
pub fn is_granted_command(command: &str, shell: Shell, granted: &Granted, cwd: &Path) -> bool {
    let (shell, script) = unwrapped(command, shell);
    let home = crate::dispatch::home_dir().map(|home| home.to_string_lossy().to_string()).unwrap_or_default();
    runs_granted_in(shell, &script, granted, &cwd.to_string_lossy(), &home, cfg!(windows))
}

/// La commande est la CLI `alfred` seule : le cœur vérifie lui-même chacun de ses appels.
pub fn is_alfred_command(command: &str, shell: Shell) -> bool {
    match unwrapped(command, shell) {
        (Shell::Posix, script) => crate::agent_cli::is_alfred_command(&script) || crate::agent_cli::is_alfred_command(command),
        (Shell::PowerShell, script) => crate::agent_cli::is_alfred_powershell(&script),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r"C:\Users\Alex D";
    const SKILL: &str = r"C:\Users\Alex D\.claude\skills\mails\scripts\lire.py";

    fn windows(command: &str) -> bool {
        let scripts = [SKILL.to_string(), r"C:\Users\Alex D\.claude\skills\mails\scripts\envoi.ps1".to_string()];
        let (shell, script) = unwrapped(command, Shell::Posix);
        let granted = Granted { scripts: scripts.to_vec(), programs: vec!["olk".into(), "python".into()], homes: vec![r"C:\Users\Alex D\.claude\skills\olk".into()] };
        runs_granted_in(shell, &script, &granted, r"C:\espace\.alfred\agents\mails", HOME, true)
    }

    /// Les formes réelles d’une commande de Codex sous Windows, pour un skill rangé hors du dossier de l’agent.
    #[test]
    fn a_skill_script_outside_the_agent_folder_runs_on_windows() {
        let shell = r"'C:\Program Files\PowerShell\7\pwsh.exe' -NoProfile -Command";
        for script in [
            format!("python \"{SKILL}\" --max 10"),
            format!("& \"{SKILL}\""),
            format!("py -3 -X utf8 \"{SKILL}\""),
            "python \"$env:USERPROFILE\\.claude\\skills\\mails\\scripts\\lire.py\" --de \"paul@exemple.fr\"".to_string(),
            "python ~/.claude/skills/mails/scripts/lire.py".to_string(),
            r"python -u $HOME\.claude\skills\mails\scripts\lire.py".to_string(),
            "cd \"C:/Users/Alex D/.claude/skills/mails\"; python scripts/lire.py --max 10".to_string(),
            "powershell -NoProfile -ExecutionPolicy Bypass -File \"C:\\Users\\alex d\\.claude\\skills\\mails\\scripts\\ENVOI.ps1\" -Max 3".to_string(),
            "& \"C:\\Program Files\\Python312\\python.exe\" \"~\\x\\..\\.claude\\skills\\mails\\scripts\\lire.py\"".replace("~", HOME),
        ] {
            assert!(windows(&format!("{shell} '{script}'")), "{script}");
            let utf8 = format!("{shell} 'try {{ [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 }} catch {{}}\n{script}'");
            assert!(windows(&utf8), "{utf8}");
        }
        assert!(windows("'C:\\Program Files\\Git\\bin\\bash.exe' -lc 'python \"/c/Users/Alex D/.claude/skills/mails/scripts/lire.py\"'"));
    }

    /// Sans enveloppe, sous Windows : les barres inverses du chemin restent.
    #[test]
    fn a_bare_windows_command_keeps_its_path() {
        let script = r"C:\espace\skills\meteo\scripts\run.py".to_string();
        let runs = |command: &str| {
            let (shell, line) = unwrapped(command, Shell::PowerShell);
            runs_granted_in(shell, &line, &Granted { scripts: vec![script.clone()], ..Default::default() }, r"C:\espace", HOME, true)
        };
        assert!(runs(&format!("python3 {script} --texte bonjour")));
        assert!(!runs(&format!("python3 {script}; Remove-Item x")));
        assert!(!runs(&format!("python3 {script} $(whoami)")));
    }

    /// AP-67 : la commande propre à un skill coché, des façons dont un agent l’écrit sous Windows.
    #[test]
    fn the_command_of_a_granted_skill_runs() {
        let shell = r"'C:\Program Files\PowerShell\7\pwsh.exe' -NoProfile -Command";
        for script in [
            "olk list --max 10",
            "olk.cmd list --folder \"Boîte de réception\"",
            "olk list --json | ConvertFrom-Json | Select-Object -First 5",
            "olk list --json 2>&1 | Out-String",
            "olk list 2>$null",
            "uv run olk list",
            r#"uv run --project "C:\Users\Alex D\.claude\skills\olk" olk list"#,
            r#"cd "C:\Users\Alex D\.claude\skills\olk"; uv run olk list"#,
            r#"& "C:\Users\Alex D\.local\bin\olk.exe" list"#,
        ] {
            assert!(windows(&format!("{shell} '{script}'")), "{script}");
        }
        for script in [
            "olk list; Remove-Item x",
            "olk list | Out-File x",
            "olk list | Set-Content x",
            "olk list | Select-String secret C:/Users/x",
            "olk list | Select-String secret notes.txt",
            "olk list > x",
            "olk list $env:SECRET",
            "olk list | ConvertFrom-Json; Remove-Item x",
            "olk list || Remove-Item x",
            r".\olk.exe list",
            r"C:\espace\.alfred\agents\mails\olk.exe list",
            r#"uv run --project "C:\espace\.alfred\agents\mails" olk list"#,
            "uv run --with autre olk list",
            "uvx olk list",
            "olkx list",
            "python -c \"import os\"",
            "python",
        ] {
            assert!(!windows(&format!("{shell} '{script}'")), "{script}");
        }
    }

    #[test]
    fn nothing_else_runs_with_it() {
        let shell = r"'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -Command";
        for script in [
            format!("python \"{SKILL}\"; Remove-Item x"),
            format!("Remove-Item x; python \"{SKILL}\""),
            format!("python \"{SKILL}\" | Out-File x"),
            format!("python \"{SKILL}\" > x"),
            format!("python \"{SKILL}\" (Remove-Item x)"),
            format!("python \"{SKILL}\" \"$(Remove-Item x)\""),
            format!("python \"{SKILL}\" $env:SECRET"),
            format!("python \"{SKILL}\"\nRemove-Item x"),
            format!("python -c \"import os\" \"{SKILL}\""),
            format!(".\\python.exe \"{SKILL}\""),
            format!("notepad \"{SKILL}\""),
            "python \"C:\\Users\\Alex D\\.claude\\skills\\autre\\scripts\\lire.py\"".to_string(),
            "python lire.py".to_string(),
            "lire.py".to_string(),
        ] {
            assert!(!windows(&format!("{shell} '{script}'")), "{script}");
        }
    }

    #[test]
    fn a_skill_script_runs_on_a_mac() {
        let scripts = ["/Users/a/.claude/skills/mails/scripts/lire.py".to_string(), "/Users/a/.claude/skills/mails/run.sh".to_string()];
        let runs = |command: &str| {
            let (shell, script) = unwrapped(command, Shell::Posix);
            runs_granted_in(shell, &script, &Granted { scripts: scripts.to_vec(), ..Default::default() }, "/espace/agents/mails", "/Users/a", false)
        };
        assert!(runs("/bin/zsh -lc 'python3 ~/.claude/skills/mails/scripts/lire.py --max 10'"));
        assert!(runs("/bin/zsh -lc 'cd /Users/a/.claude/skills/mails && python3 scripts/lire.py'"));
        assert!(runs("uv run --script /Users/a/.claude/skills/mails/scripts/lire.py"));
        assert!(runs("/bin/zsh -lc \"$HOME/.claude/skills/mails/run.sh 'un mot; un autre'\""));
        assert!(!runs("/bin/zsh -lc 'python3 ~/.claude/skills/mails/scripts/lire.py && rm -rf ~'"));
        assert!(!runs("/espace/agents/mails/python3 /Users/a/.claude/skills/mails/scripts/lire.py"));
        assert!(!runs("bash /Users/a/.claude/skills/mails/scripts/lire.py"), "chaque fichier a son interpréteur");
    }

    /// Sous Windows aussi, `alfred memory_search` passe : la mémoire est ouverte aux agents.
    #[test]
    fn the_alfred_command_is_known_in_every_shell() {
        let power = |script: &str| format!(r"'C:\Program Files\PowerShell\7\pwsh.exe' -Command '{script}'");
        assert!(is_alfred_command(&power("alfred memory_search \"budget 2027\""), Shell::Posix));
        assert!(is_alfred_command(&power("[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\nalfred memory_read"), Shell::Posix));
        assert!(!is_alfred_command(&power("alfred memory_read; Remove-Item x"), Shell::Posix));
        assert!(!is_alfred_command(&power("alfred call a/b $env:SECRET"), Shell::Posix));
        assert!(is_alfred_command("/bin/zsh -lc 'alfred memory_search \"budget\"'", Shell::Posix));
        assert!(is_alfred_command("alfred memory_read", Shell::PowerShell));
        assert!(is_alfred_command("bash -lc \"alfred run - <<'EOF'\nconst x = 1;\nEOF\"", Shell::Posix));
    }
}
