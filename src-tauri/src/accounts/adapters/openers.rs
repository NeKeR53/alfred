//! Les programmes du poste qui ouvrent un dossier : éditeur, explorateur, terminal.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// L’éditeur que désigne la commande des Réglages, prêt à ouvrir un chemin.
pub(in crate::accounts) struct Editor {
    pub name: String,
    command: Command,
}

/// `None` : une commande que ce poste ne sait pas lancer.
pub(in crate::accounts) fn editor(command: &str, path: &Path) -> Option<Editor> {
    let command = crate::platform::editor_command::text_editor_command(command, path).ok()?;
    let name = Path::new(command.get_program()).file_stem()?.to_string_lossy().to_string();
    Some(Editor { name, command })
}

impl Editor {
    pub fn open_from(&mut self, dir: &Path) -> std::io::Result<()> {
        quiet(&mut self.command, dir).spawn().map(drop)
    }
}

fn quiet<'a>(command: &'a mut Command, dir: &Path) -> &'a mut Command {
    command.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

/// Le programme de ce nom dans le PATH.
pub(in crate::accounts) fn program(name: &str) -> Option<PathBuf> {
    crate::platform::programs::resolve(name).ok()
}

pub(in crate::accounts) fn launch(program: &Path, args: &[&OsStr], dir: &Path) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command.args(args);
    quiet(&mut command, dir).spawn().map(drop)
}

/// Ouvre avec le système ; `reveal` montre le fichier dans le Finder ou l’Explorateur au lieu de le lancer.
pub(in crate::accounts) fn with_system(path: &Path, reveal: bool) -> crate::kernel::error::AppResult<()> {
    crate::platform::host_open::open_with_system(path, reveal)
}

/// Pourquoi aucun terminal ne s’est ouvert.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
pub(in crate::accounts) enum TerminalError {
    Program(PathBuf, std::io::Error),
    Prompt(std::io::Error),
    Missing,
}

/// Ouvre un terminal dans `dir` : Terminal sur Mac ; Windows Terminal, à défaut Git Bash, à défaut l’invite de
/// commandes sous Windows ; l’émulateur par défaut sous Linux.
pub(in crate::accounts) fn terminal(dir: &Path) -> Result<(), TerminalError> {
    let run = |program: &Path, args: &[&OsStr]| {
        launch(program, args, dir).map_err(|error| TerminalError::Program(program.to_path_buf(), error))
    };
    #[cfg(target_os = "macos")]
    {
        run(Path::new("open"), &["-a".as_ref(), "Terminal".as_ref(), dir.as_os_str()])
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(wt) = program("wt") {
            return run(&wt, &["-d".as_ref(), dir.as_os_str()]);
        }
        // Git Bash est à côté de `cmd\git.exe` dans le dossier de Git for Windows (jamais le git de WSL).
        if let Some(git) = program("git") {
            if let Some(bash) = git.parent().and_then(Path::parent).map(|root| root.join("git-bash.exe")).filter(|bash| bash.is_file()) {
                let cd = std::ffi::OsString::from(format!("--cd={}", dir.display()));
                return run(&bash, &[cd.as_os_str()]);
            }
        }
        let mut command = Command::new("cmd.exe");
        command.args(["/c", "start", "", "/D"]).arg(dir).arg("cmd.exe").current_dir(dir);
        command.spawn().map(drop).map_err(TerminalError::Prompt)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        for terminal in ["x-terminal-emulator", "gnome-terminal", "konsole", "xterm"] {
            if let Some(found) = program(terminal) {
                return run(&found, &[]);
            }
        }
        Err(TerminalError::Missing)
    }
}
