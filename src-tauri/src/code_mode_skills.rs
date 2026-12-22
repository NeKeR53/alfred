//! Commandes de skill dans Code Mode (AP-88, `docs/agents-et-pastille.md`).
//!
//! Un script de Code Mode tourne sans disque ni processus. Pour qu’un agent enveloppe un skill générique de ses règles de
//! travail (`scripts/jira-fini.ts` qui passe un ticket à « Done » par `atls`), le cœur lance pour lui la commande du skill :
//! `await api.skills.atls(["jira", "issue", "transition", cle, "Done"])`. Le script ne lance rien lui-même.
//!
//! Une seule règle : la même commande, lancée par l’agent dans son shell, passerait-elle ? Le cœur rejoue donc les gardes de
//! la session (`agents::session::skill_gate`) : commande d’un skill accordé (`harness_commands::is_granted_command`).
//! Rien de plus : ni carte en plus, ni droit en plus. La commande part sans shell, en tableau d’arguments : mêmes
//! mots sous macOS et Windows, quel que soit le harnais.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::agent_outside::Watch;
use crate::harness_commands::{Granted, Shell};

/// Arguments d’une commande, au plus.
const MAX_ARGS: usize = 200;
/// Longueur d’un argument, au plus : la ligne de commande de Windows s’arrête vers 32 000 caractères.
const MAX_ARG: usize = 8_000;
/// Sortie gardée par flux, en octets.
const MAX_STREAM: usize = 1_000_000;

/// Ce que la session sait pour juger une commande : les mêmes gardes que pour son shell.
pub struct Gate {
    pub granted: Granted,
    pub cwd: PathBuf,
    pub shell: Shell,
}

/// La garde d’une session : les commandes de ses skills, son dossier et son shell.
pub fn gate_of(watch: &Watch) -> Gate {
    Gate { granted: watch.granted().clone(), cwd: watch.cwd().to_path_buf(), shell: watch.shell() }
}

/// Commande admise : le programme trouvé, ses arguments et la ligne jugée.
#[derive(Debug, Clone)]
pub struct Checked {
    pub program: String,
    pub path: PathBuf,
    /// Arguments du programme avant ceux de l’agent : le script d’un skill, et les options de son interpréteur.
    pub before: Vec<String>,
    pub args: Vec<String>,
    pub line: String,
}

/// Juge la commande comme si l’agent la lançait seule dans son shell.
pub fn check(gate: &Gate, program: &str, args: &[String]) -> AppResult<Checked> {
    let granted = crate::harness_commands::names_a_program(program) && gate.granted.programs.iter().any(|known| known.eq_ignore_ascii_case(program));
    if !granted {
        let known = if gate.granted.programs.is_empty() { "aucune".to_string() } else { gate.granted.programs.join(", ") };
        return Err(AppError::new(format!(
            "« {program} » n’est pas la commande d’un skill qui t’est permis. Commandes permises : {known}."
        )));
    }
    if args.len() > MAX_ARGS || args.iter().any(|arg| arg.len() > MAX_ARG || arg.contains('\0')) {
        return Err(AppError::new(format!("Arguments refusés : {MAX_ARGS} au plus, de {MAX_ARG} caractères au plus chacun.")));
    }
    let line = command_line(program, args, gate.shell);
    if !crate::harness_commands::is_granted_command(&line, gate.shell, &gate.granted, &gate.cwd) {
        return Err(AppError::new(format!("« {program} » ne se lance pas ainsi depuis ton shell : Code Mode ne le lance pas non plus.")));
    }
    let (path, before) = match resolve(program) {
        Some(path) => (path, Vec::new()),
        None => skill_script(gate, program)?.ok_or_else(|| AppError::new(format!("La commande « {program} » est introuvable sur ce poste.")))?,
    };
    Ok(Checked { program: program.to_string(), path, before, args: args.to_vec(), line })
}

/// Un skill fait de scripts (`scripts/lire.py`) n’installe aucune commande : `lire` désigne alors ce script, que l’agent
/// lance déjà dans son shell. Rend le programme à lancer et ses premiers arguments.
fn skill_script(gate: &Gate, program: &str) -> AppResult<Option<(PathBuf, Vec<String>)>> {
    use crate::scripts::Runtime;
    let named: Vec<&Path> = gate
        .granted
        .scripts
        .iter()
        .map(Path::new)
        .filter(|path| path.is_file() && path.file_stem().and_then(|stem| stem.to_str()).is_some_and(|stem| stem.eq_ignore_ascii_case(program)))
        // Le même skill sous deux chemins (lien) compte une fois.
        .fold(Vec::new(), |mut kept: Vec<&Path>, path| {
            if !kept.iter().any(|known| crate::agents::real(known) == crate::agents::real(path)) {
                kept.push(path);
            }
            kept
        });
    let script = match named.as_slice() {
        [] => return Ok(None),
        [script] => *script,
        several => {
            let paths = several.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ");
            return Err(AppError::new(format!("Plusieurs scripts de tes skills s’appellent « {program} » : {paths}. Lance celui que tu veux dans ton shell.")));
        }
    };
    let file = script.to_string_lossy().to_string();
    let with = |runtime: Runtime| -> AppResult<Option<(PathBuf, Vec<String>)>> {
        let found = crate::scripts::interpreter(runtime).ok_or_else(|| AppError::new(runtime.missing_message()))?;
        Ok(Some((found.program, found.args.iter().cloned().chain([file.clone()]).collect())))
    };
    match script.extension().and_then(|extension| extension.to_str()).unwrap_or_default() {
        "py" => with(Runtime::Python),
        "sh" => with(Runtime::Bash),
        "ps1" => with(Runtime::Pwsh),
        "js" | "mjs" | "cjs" => match crate::agents::resolve_program("node") {
            Some(node) => Ok(Some((node, vec![file]))),
            None => Err(AppError::new("Node.js n’est pas installé sur ce poste : ce script de skill ne se lance pas.")),
        },
        "bat" | "cmd" if cfg!(windows) => Ok(Some((script.to_path_buf(), Vec::new()))),
        _ => Ok(None),
    }
}

/// La ligne que l’agent aurait écrite dans son shell, citée pour lui.
pub fn command_line(program: &str, args: &[String], shell: Shell) -> String {
    std::iter::once(program.to_string()).chain(args.iter().map(|arg| quoted(arg, shell))).collect::<Vec<_>>().join(" ")
}

fn quoted(word: &str, shell: Shell) -> String {
    let plain = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '=' | ',' | '+' | '@' | '%'));
    match (plain, shell) {
        (true, _) => word.to_string(),
        (false, Shell::Posix) => format!("'{}'", word.replace('\'', "'\\''")),
        (false, Shell::PowerShell) => format!("'{}'", word.replace('\'', "''")),
    }
}

/// Le programme du skill : dans le PATH de connexion, puis là où uv, cargo et npm installent les outils.
fn resolve(program: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(found) = TEST_DIRS.lock().ok()?.iter().rev().map(|dir| dir.join(program)).find(|candidate| candidate.is_file()) {
        return Some(found);
    }
    if let Some(found) = crate::agents::resolve_program(program) {
        return Some(found);
    }
    let home = crate::dispatch::home_dir()?;
    let mut dirs = vec![home.join(".local").join("bin"), home.join(".cargo").join("bin")];
    if cfg!(windows) {
        dirs.extend(std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("npm")));
    }
    let names: Vec<String> = if cfg!(windows) { ["exe", "cmd", "bat"].iter().map(|ext| format!("{program}.{ext}")).collect() } else { vec![program.to_string()] };
    names.iter().flat_map(|name| dirs.iter().map(move |dir| dir.join(name))).find(|candidate| candidate.is_file())
}

/// Dossiers où les tests posent leurs faux programmes, cherchés d’abord.
#[cfg(test)]
pub static TEST_DIRS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Lance la commande admise, sans shell, dans le dossier de l’agent : `{ code, stdout, stderr, json? }`. Un code de sortie
/// non nul n’est pas une panne : le script le lit.
pub async fn execute(checked: &Checked, cwd: &Path, stdin: Option<&str>, timeout: Duration) -> AppResult<Value> {
    use tokio::io::AsyncWriteExt;
    let cwd = cwd.is_dir().then(|| cwd.to_string_lossy().to_string());
    let mut command = tokio::process::Command::from(crate::agents::command(&checked.path, cwd.as_deref()));
    command
        // Un script Python écrit ses accents en UTF-8, sous Windows aussi.
        .env("PYTHONUTF8", "1")
        .args(&checked.before)
        .args(&checked.args)
        .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| AppError::new(format!("« {} » ne se lance pas : {error}", checked.program)))?;
    // L’entrée s’écrit pendant que la sortie se lit : un programme qui répond avant de tout lire ne bloque pas.
    let input = child.stdin.take();
    let feed = async move {
        if let (Some(text), Some(mut input)) = (stdin, input) {
            let _ = input.write_all(text.as_bytes()).await;
        }
    };
    let output = tokio::time::timeout(timeout, async { tokio::join!(feed, child.wait_with_output()).1 })
        .await
        .map_err(|_| AppError::new(format!("« {} » n’a pas fini à temps : arrêtée.", checked.program)))??;
    let text = |bytes: &[u8]| String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_STREAM)]).to_string();
    let stdout = text(&output.stdout);
    let mut shown = json!({ "code": output.status.code(), "stdout": stdout, "stderr": text(&output.stderr) });
    if let Ok(parsed) = serde_json::from_str::<Value>(stdout.trim()) {
        shown["json"] = parsed;
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(programs: &[&str]) -> Gate {
        Gate {
            granted: Granted { programs: programs.iter().map(|name| name.to_string()).collect(), ..Default::default() },
            cwd: std::env::temp_dir(),
            shell: if cfg!(windows) { Shell::PowerShell } else { Shell::Posix },
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| word.to_string()).collect()
    }

    /// La ligne jugée est celle que l’agent aurait écrite : chaque argument reste un seul mot, quel que soit le shell.
    #[test]
    fn the_judged_line_keeps_each_argument_whole() {
        assert_eq!(command_line("atls", &words(&["jira", "issue", "get", "ABC-1"]), Shell::Posix), "atls jira issue get ABC-1");
        assert_eq!(command_line("atls", &words(&["c'est fini; rm -rf /"]), Shell::Posix), "atls 'c'\\''est fini; rm -rf /'");
        assert_eq!(command_line("atls", &words(&["c'est fini"]), Shell::PowerShell), "atls 'c''est fini'");
        for shell in [Shell::Posix, Shell::PowerShell] {
            let line = command_line("atls", &words(&["comment", "add", "ABC-1", "Fait ; `whoami` $(id) && echo"]), shell);
            let (parsed, piped) = crate::harness_commands::commands_of(shell, &line, "/u/a").unwrap_or_else(|| panic!("{line}"));
            assert!(parsed.len() == 1 && piped.is_empty(), "{line}");
            assert_eq!(parsed[0].last().map(String::as_str), Some("Fait ; `whoami` $(id) && echo"), "{line}");
        }
    }

    /// Seule la commande d’un skill permis passe ; les limites de la session valent ici aussi.
    #[test]
    fn only_a_granted_skill_command_passes_with_the_session_guards() {
        let gate = gate(&["atlsfaux"]);
        assert!(check(&gate, "curl", &words(&["https://exemple.org"])).unwrap_err().message.contains("n’est pas la commande d’un skill"));
        assert!(check(&gate, "bash", &words(&["-c", "id"])).is_err());
        // Admise, mais absente du poste : le cœur le dit, il ne lance rien d’autre.
        assert!(check(&gate, "atlsfaux", &words(&["jira", "issue", "get", "A-1"])).unwrap_err().message.contains("introuvable sur ce poste"));
        let long = vec!["x".repeat(MAX_ARG + 1)];
        assert!(check(&gate, "atlsfaux", &long).unwrap_err().message.contains("Arguments refusés"));
    }

    /// Un vrai programme du poste, lancé sans shell : sa sortie, son code, son JSON ; l’entrée standard lui parvient.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_skill_command_runs_without_a_shell() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("atlsfaux");
        std::fs::write(&program, "#!/bin/sh\nread line\nprintf '{\"args\":\"%s\",\"stdin\":\"%s\"}' \"$*\" \"$line\"\necho erreur >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let checked = Checked {
            program: "atlsfaux".into(),
            path: program,
            before: Vec::new(),
            args: words(&["issue", "transition", "A-1", "Done ; id"]),
            line: String::new(),
        };
        let out = execute(&checked, dir.path(), Some("bonjour\n"), Duration::from_secs(10)).await.unwrap();
        assert_eq!(out["code"], 3);
        assert_eq!(out["json"]["args"], "issue transition A-1 Done ; id");
        assert_eq!(out["json"]["stdin"], "bonjour");
        assert_eq!(out["stderr"], "erreur\n");
    }

    /// Une commande qui ne finit pas s’arrête à l’échéance de l’exécution.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_skill_command_stops_at_the_deadline() {
        let checked = Checked { program: "sleep".into(), path: "/bin/sleep".into(), before: Vec::new(), args: words(&["30"]), line: String::new() };
        let started = std::time::Instant::now();
        let refused = execute(&checked, Path::new("/"), None, Duration::from_millis(300)).await.unwrap_err();
        assert!(refused.message.contains("n’a pas fini à temps") && started.elapsed() < Duration::from_secs(5));
    }
}
