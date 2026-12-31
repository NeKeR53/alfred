//! Lancer le programme d’une commande de skill, sans shell, et l’arrêter avec tout ce qu’il a lancé.

use std::path::Path;
use std::time::Duration;

/// Ce qui part.
pub(in crate::skills) struct Command<'a> {
    pub path: &'a Path,
    /// Arguments avant ceux de l’appelant, puis ceux-ci.
    pub before: &'a [String],
    pub args: &'a [String],
    pub cwd: &'a Path,
    /// Variables ajoutées à l’environnement de ce processus seul.
    pub env: &'a [(String, String)],
}

/// Pourquoi il n’a rien rendu.
pub(in crate::skills) enum Failed {
    Start(std::io::Error),
    /// Pas fini dans le temps donné : arrêté.
    Late,
    Lost(std::io::Error),
}

/// Le programme d’une commande. Abandonné avant sa fin (script coupé, durée dépassée), il s’arrête avec tout ce qu’il a
/// lancé. Fini de lui-même, il laisse vivre ce qu’il a mis en arrière-plan.
struct Tree {
    pid: Option<u32>,
    program: Option<crate::kernel::listening_pass::Program>,
}

impl Drop for Tree {
    fn drop(&mut self) {
        let program = self.program.take();
        let Some(pid) = self.pid.take() else { return };
        #[cfg(unix)]
        {
            // SAFETY: kill(2) on the command’s own process group; a stale id only fails with ESRCH.
            unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
            drop(program);
        }
        // `taskkill` répond en quelques dixièmes de seconde : l’abandon ne l’attend pas.
        #[cfg(not(unix))]
        std::thread::spawn(move || {
            if let Err(error) = crate::platform::process_tree::terminate_tree(pid) {
                log::warn!("commande d’un script non arrêtée : {}", error.message);
            }
            drop(program);
        });
    }
}

pub(in crate::skills) async fn run(asked: Command<'_>, stdin: Option<&str>, timeout: Duration) -> Result<std::process::Output, Failed> {
    use tokio::io::AsyncWriteExt;
    let cwd = asked.cwd.is_dir().then(|| asked.cwd.to_string_lossy().to_string());
    let mut command = tokio::process::Command::from(crate::platform::programs::command(asked.path, cwd.as_deref()));
    command
        // Un script Python écrit ses accents en UTF-8, sous Windows aussi.
        .env("PYTHONUTF8", "1")
        .envs(asked.env.iter().map(|(name, value)| (name, value)))
        .args(asked.before)
        .args(asked.args)
        .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(cfg!(unix));
    // Un groupe à lui : arrêté, il emporte ce qu’il a lancé.
    #[cfg(unix)]
    command.process_group(0);
    let program = crate::kernel::listening_pass::program();
    let mut child = command.spawn().map_err(Failed::Start)?;
    let mut tree = Tree { pid: child.id(), program: Some(program) };
    // L’entrée s’écrit pendant que la sortie se lit : un programme qui répond avant de tout lire ne bloque pas.
    let input = child.stdin.take();
    let feed = async move {
        if let (Some(text), Some(mut input)) = (stdin, input) {
            let _ = input.write_all(text.as_bytes()).await;
        }
    };
    let output = tokio::time::timeout(timeout, async { tokio::join!(feed, child.wait_with_output()).1 }).await.map_err(|_| Failed::Late)?.map_err(Failed::Lost)?;
    tree.pid = None;
    Ok(output)
}
