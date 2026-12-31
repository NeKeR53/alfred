//! Le processus Python d’un noyau : son lancement, ses tubes et son arrêt.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Un processus Python lancé. Ses tubes se prennent à part.
pub(in crate::functions) struct PythonProcess(Child);

pub(in crate::functions) struct Spawned {
    pub process: PythonProcess,
    pub pid: u32,
    pub stdin: Option<Box<dyn Write + Send>>,
    pub stdout: Option<Box<dyn Read + Send>>,
    pub stderr: Option<Box<dyn Read + Send>>,
}

/// Lance le programme dans son propre groupe de processus : l’arrêt emporte aussi ce que le code a lancé. `base` :
/// l’environnement réduit, avant les variables de `env`.
pub(in crate::functions) fn spawn(
    program: &Path,
    args: &[String],
    dir: &Path,
    base: Vec<(String, String)>,
    env: &[(String, String)],
) -> std::io::Result<Spawned> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(dir)
        .env_clear()
        .envs(base)
        .envs(env.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let (mut child, _owned) = crate::platform::process_tree::spawn(&mut command)?;
    Ok(Spawned {
        pid: child.id(),
        stdin: child.stdin.take().map(|pipe| Box::new(pipe) as Box<dyn Write + Send>),
        stdout: child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
        stderr: child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
        process: PythonProcess(child),
    })
}

impl PythonProcess {
    /// Le code de sortie, si le processus est fini.
    pub(in crate::functions) fn exit_code(&mut self) -> Option<i32> {
        self.0.try_wait().ok().flatten().and_then(|status| status.code())
    }
}

/// Arrête le groupe du processus, puis l’attend hors du fil.
pub(in crate::functions) fn end(pid: u32, process: Option<PythonProcess>) {
    // Tout de suite, pas dans le fil : quand Alfred se ferme, le fil n’aurait pas le temps de partir.
    #[cfg(unix)]
    crate::functions::adapters::script_process::kill_group(pid);
    std::thread::spawn(move || {
        #[cfg(windows)]
        let _ = crate::platform::process_tree::terminate_tree(pid);
        if let Some(PythonProcess(mut child)) = process {
            let _ = child.kill();
            let _ = child.wait();
        }
    });
}
