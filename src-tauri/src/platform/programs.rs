//! Trouver un programme du poste : le PATH du shell de connexion, et ce qu’il contient.

use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;
use std::sync::OnceLock;

use crate::kernel::error::{AppError, AppResult};

/// Chemin de recherche des programmes. Une application lancée depuis le Finder ou le menu Démarrer n’hérite pas du
/// PATH du terminal, où sont installés les CLI : on y ajoute celui du shell de connexion et les dossiers usuels.
pub fn search_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let separator = if cfg!(windows) { ';' } else { ':' };
        let mut entries: Vec<String> = Vec::new();
        let mut push = |entry: &str| {
            if !entry.is_empty() && !entries.iter().any(|known| known == entry) {
                entries.push(entry.to_string());
            }
        };
        for entry in std::env::var("PATH").unwrap_or_default().split(separator) {
            push(entry);
        }
        #[cfg(unix)]
        {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
            if let Some(path) = login_shell_path(&shell, LOGIN_SHELL_WAIT) {
                for entry in path.split(':') {
                    push(entry.trim());
                }
            }
            let home = std::env::var("HOME").unwrap_or_default();
            for entry in ["/opt/homebrew/bin", "/usr/local/bin"] {
                push(entry);
            }
            for entry in [".local/bin", ".npm-global/bin", ".bun/bin", ".cargo/bin", ".opencode/bin", ".claude/local"] {
                push(&format!("{home}/{entry}"));
            }
        }
        #[cfg(windows)]
        {
            let var = |name: &str| std::env::var(name).ok();
            for registered in crate::platform::windows_env::registered_path() {
                for entry in expand_env(&registered, var).split(';') {
                    push(entry.trim());
                }
            }
            for entry in windows_user_dirs(var) {
                push(&entry);
            }
        }
        entries.join(&separator.to_string())
    })
}

/// Attente du PATH du shell de connexion : au-delà, les chemins connus suffisent.
#[cfg(unix)]
const LOGIN_SHELL_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Le PATH vu par un shell de connexion (`$SHELL -l`), ou `None` s'il ne répond pas à temps.
///
/// `Command::output()` attend la fin de la sortie, pas celle du shell : si le profil laisse un processus qui garde
/// la sortie ouverte, ou si un autre processus lancé au même instant en hérite, la lecture ne finit jamais. Comme
/// `search_path` tient alors son `OnceLock`, toutes les commandes qui en dépendent (`app.info` compris) restaient
/// bloquées, et la fenêtre d'Alfred restait blanche. La lecture se fait donc dans un fil à part, avec un délai ; au
/// délai, le shell est arrêté et la lecture abandonnée.
#[cfg(unix)]
pub fn login_shell_path(shell: &str, wait: std::time::Duration) -> Option<String> {
    use std::io::Read;
    let mut child = Command::new(shell)
        .args(["-l", "-c", "printf %s \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        let _ = sender.send(text);
    });
    let path = receiver.recv_timeout(wait).ok();
    if path.is_none() {
        log::warn!("le shell de connexion n'a pas donné son PATH en {} s : chemins connus seulement", wait.as_secs());
        let _ = child.kill();
    }
    // Le shell est récolté dans un fil : il ne reste pas zombie, sans retenir l'appelant.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    path
}

/// Remplace les `%VARIABLE%` d’une valeur du registre, comme `ExpandEnvironmentStringsW` : une variable inconnue
/// reste écrite telle quelle.
#[cfg(any(windows, test))]
fn expand_env(text: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        expanded.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%').filter(|&end| end > 0).and_then(|end| var(&after[..end]).map(|value| (end, value))) {
            Some((end, value)) => {
                expanded.push_str(&value);
                rest = &after[end + 1..];
            }
            None => {
                expanded.push('%');
                rest = after;
            }
        }
    }
    expanded.push_str(rest);
    expanded
}

/// Dossiers où les installateurs usuels posent les CLI sous Windows. Une application ouverte depuis le menu
/// Démarrer garde le PATH de l’ouverture de session : un CLI installé depuis n’y figure pas encore.
#[cfg(any(windows, test))]
fn windows_user_dirs(var: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let mut dirs = Vec::new();
    if let Some(appdata) = var("APPDATA").filter(|value| !value.is_empty()) {
        dirs.push(format!("{appdata}\\npm"));
    }
    // Scoop pose ses raccourcis dans `shims` : celui de `SCOOP`, sinon celui du dossier de l’utilisateur.
    if let Some(scoop) = var("SCOOP").filter(|value| !value.is_empty()) {
        dirs.push(format!("{scoop}\\shims"));
    }
    if let Some(home) = var("USERPROFILE").filter(|value| !value.is_empty()) {
        for entry in [".local\\bin", ".bun\\bin", ".opencode\\bin", ".cargo\\bin", "scoop\\shims"] {
            dirs.push(format!("{home}\\{entry}"));
        }
    }
    if let Some(local) = var("LOCALAPPDATA").filter(|value| !value.is_empty()) {
        for entry in ["pnpm", "Microsoft\\WinGet\\Links"] {
            dirs.push(format!("{local}\\{entry}"));
        }
    }
    dirs
}

/// Fichiers essayés, dans l’ordre. Sous Windows, un vrai exécutable passe avant un script `.cmd` ou `.bat`, quel
/// que soit son dossier : un script est lancé par `cmd.exe`, qui coupe la ligne de commande à 8 191 caractères et
/// pour lequel Rust refuse tout argument contenant un saut de ligne.
fn program_candidates(program: &str, path: &str, windows: bool) -> Vec<PathBuf> {
    let separator = if windows { ';' } else { ':' };
    let names: Vec<String> = if windows {
        ["exe", "cmd", "bat"].iter().map(|extension| format!("{program}.{extension}")).collect()
    } else {
        vec![program.to_string()]
    };
    names
        .iter()
        .flat_map(|name| {
            path.split(separator).filter(|dir| !dir.trim().is_empty()).map(move |dir| Path::new(dir.trim()).join(name))
        })
        .collect()
}

/// Emplacement du programme sur ce poste, ou `None` s’il n’est pas installé.
pub fn resolve_program(program: &str) -> Option<PathBuf> {
    program_candidates(program, search_path(), cfg!(windows)).into_iter().find(|candidate| candidate.is_file())
}

/// Chemin absolu tel que le système le compare : liens résolus (`/var` → `/private/var` sous macOS), sans préfixe
/// `\\?\` sous Windows. Un chemin absent reste tel quel.
pub fn real(path: &Path) -> PathBuf {
    let Ok(resolved) = std::fs::canonicalize(path) else { return path.to_path_buf() };
    #[cfg(windows)]
    {
        let text = resolved.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    resolved
}

/// Un nom de programme : lettres, chiffres, `.`, `_`, `+`, `-` ; ni chemin, ni espace, ni rien qu’un shell lirait.
fn valid_program(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['.', '-'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// Chemin du programme dans le PATH du shell de connexion.
pub fn resolve(name: &str) -> AppResult<PathBuf> {
    if !valid_program(name) {
        return Err(AppError::new(format!(
            "Programme invalide : « {name} ». Donne son nom seul (« git », « ffmpeg »), sans chemin ni argument."
        )));
    }
    let separator = if cfg!(windows) { ';' } else { ':' };
    let candidates: Vec<String> = if cfg!(windows) {
        ["exe", "cmd", "bat", "com"].iter().map(|extension| format!("{name}.{extension}")).collect()
    } else {
        vec![name.to_string()]
    };
    search_path()
        .split(separator)
        .filter(|dir| !dir.is_empty())
        .flat_map(|dir| candidates.iter().map(move |file| PathBuf::from(dir).join(file)))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| AppError::new(format!("Le programme « {name} » est introuvable sur cet ordinateur.")))
}

/// uv, cherché dans le PATH de connexion, puis dans les dossiers où l’installateur d’Astral le pose.
pub fn uv() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let extra: Vec<PathBuf> =
        home.map(|home| vec![home.join(".local").join("bin"), home.join(".cargo").join("bin")]).unwrap_or_default();
    find_program("uv", search_path(), cfg!(windows), &extra)
}

/// Comme `resolve_program`, avec le PATH de l’appelant et des dossiers en plus.
pub fn find_program(name: &str, path: &str, windows: bool, extra: &[PathBuf]) -> Option<PathBuf> {
    let file = if windows { format!("{name}.exe") } else { name.to_string() };
    path.split(if windows { ';' } else { ':' })
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .chain(extra.iter().cloned())
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

/// Une commande prête à lancer : le PATH du poste, le dossier demandé, et sous Windows aucune console.
pub(crate) fn command(program: &Path, cwd: Option<&str>) -> Command {
    let mut command = Command::new(program);
    command.env("PATH", search_path());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[cfg(unix)]
    #[test]
    fn login_shell_path_reads_the_path() {
        let path = login_shell_path("/bin/sh", std::time::Duration::from_secs(5)).expect("PATH du shell");
        assert!(!path.is_empty());
    }

    /// Un shell dont la sortie reste ouverte (ici, un processus en arrière-plan qui en hérite) ne bloque plus.
    #[cfg(unix)]
    #[test]
    fn login_shell_path_gives_up_when_the_output_never_closes() {
        let dir = std::env::temp_dir().join(format!("alfred-shell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shell = dir.join("shell-bloque");
        std::fs::write(&shell, "#!/bin/sh\nsleep 30 &\nprintf %s /usr/bin\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let started = std::time::Instant::now();
        let path = login_shell_path(shell.to_str().unwrap(), std::time::Duration::from_millis(500));
        assert!(path.is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_executables_come_before_scripts() {
        let path = "C:\\Users\\camille\\AppData\\Roaming\\npm; ;C:\\Users\\camille\\.local\\bin";
        let names: Vec<String> =
            program_candidates("claude", path, true).iter().map(|path| path.to_string_lossy().replace('/', "\\")).collect();
        assert_eq!(
            names,
            [
                "C:\\Users\\camille\\AppData\\Roaming\\npm\\claude.exe",
                "C:\\Users\\camille\\.local\\bin\\claude.exe",
                "C:\\Users\\camille\\AppData\\Roaming\\npm\\claude.cmd",
                "C:\\Users\\camille\\.local\\bin\\claude.cmd",
                "C:\\Users\\camille\\AppData\\Roaming\\npm\\claude.bat",
                "C:\\Users\\camille\\.local\\bin\\claude.bat",
            ]
        );
        assert_eq!(program_candidates("codex", "/usr/bin::/opt/bin", false), [
            PathBuf::from("/usr/bin/codex"),
            PathBuf::from("/opt/bin/codex")
        ]);
    }

    #[test]
    fn registry_paths_are_expanded_like_windows() {
        let env = HashMap::from([("USERPROFILE", "C:\\Users\\c"), ("SystemRoot", "C:\\Windows")]);
        let var = |name: &str| env.get(name).map(|value| value.to_string());
        assert_eq!(
            expand_env("%USERPROFILE%\\.local\\bin;%SystemRoot%\\system32;%INCONNUE%\\bin;100%", var),
            "C:\\Users\\c\\.local\\bin;C:\\Windows\\system32;%INCONNUE%\\bin;100%"
        );
        assert_eq!(expand_env("%%USERPROFILE%", var), "%C:\\Users\\c");
    }

    #[test]
    fn usual_windows_install_folders_are_searched() {
        let env = HashMap::from([
            ("APPDATA", "C:\\Users\\c\\AppData\\Roaming"),
            ("USERPROFILE", "C:\\Users\\c"),
            ("LOCALAPPDATA", ""),
        ]);
        let dirs = windows_user_dirs(|name| env.get(name).map(|value| value.to_string()));
        assert!(dirs.contains(&"C:\\Users\\c\\AppData\\Roaming\\npm".to_string()));
        assert!(dirs.contains(&"C:\\Users\\c\\.local\\bin".to_string()));
        assert!(dirs.contains(&"C:\\Users\\c\\scoop\\shims".to_string()));
        assert!(!dirs.iter().any(|dir| dir.starts_with('\\')), "une variable vide n’ajoute rien : {dirs:?}");
    }
}
