//! Lecture d’un fichier reçu (PDF, classeur, son) dans un processus à part. Les bibliothèques de lecture peuvent
//! paniquer, déborder la pile ou épuiser la mémoire sur un fichier abîmé ; en production une panique arrête Alfred
//! (`panic = "abort"`, `catch_unwind` n’y rattrape rien). Ici, seul le processus tombe : l’appelant rend une erreur.
//!
//! Alfred relance son exécutable avec une option (`documents::EXTRACT_PDF_FLAG`…, voir `main.rs`), écrit la demande sur
//! son entrée et lit la réponse sur sa sortie. Code 1 : une erreur dite sur la sortie d’erreur ; tout autre échec est
//! une panne du lecteur.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};

use crate::kernel::error::AppResult;

/// Côté processus : une panique le termine sans SIGABRT. macOS annoncerait sinon qu’Alfred a quitté inopinément.
pub fn end_on_panic() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        #[cfg(unix)]
        // SAFETY : termine le processus, sans destructeur ni verrou.
        unsafe {
            libc::_exit(101)
        }
        #[cfg(not(unix))]
        std::process::exit(101)
    }));
}

/// Côté processus : écrit la réponse, ou l’erreur, et rend le code de sortie. Alfred a pu se fermer entre-temps :
/// `println!` paniquerait.
pub fn answer(result: AppResult<Vec<u8>>) -> i32 {
    match result {
        Ok(bytes) => {
            let mut out = std::io::stdout();
            i32::from(out.write_all(&bytes).and_then(|()| out.flush()).is_err()) * 2
        }
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{}", error.message);
            1
        }
    }
}

/// Côté processus : la demande, lue jusqu’au bout.
pub fn request() -> AppResult<Vec<u8>> {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Lance l’exécutable d’Alfred avec `args`, sans fenêtre de console sous Windows.
pub fn spawn(args: &[&std::ffi::OsStr], stdin: Stdio) -> std::io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(args).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command.spawn()
}

/// Pourquoi une lecture n’a rien rendu.
#[derive(Debug)]
pub enum Failure {
    /// Le lecteur est tombé, ou n’a pas démarré.
    Crashed,
    /// Arrêté au bout du délai.
    TooLong,
    /// L’erreur dite par le lecteur.
    Told(String),
}

/// Le reste d’une sortie, lu dans son fil : un tube plein bloquerait le processus.
fn drain(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = from.read_to_end(&mut out);
        out
    })
}

/// Attend la fin de `child`, `timeout` au plus ; le code 0 est un succès.
fn outcome(mut child: Child, errors: std::thread::JoinHandle<Vec<u8>>, timeout: std::time::Duration) -> Result<(), Failure> {
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|_| Failure::Crashed)? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failure::TooLong);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let told = String::from_utf8_lossy(&errors.join().unwrap_or_default()).trim().to_string();
    match status.code() {
        Some(0) => Ok(()),
        Some(1) if !told.is_empty() => Err(Failure::Told(told)),
        _ => {
            log::warn!("Lecteur de fichier tombé ({status}) : {told}");
            Err(Failure::Crashed)
        }
    }
}

/// Une demande, une réponse.
#[cfg_attr(test, allow(dead_code))] // les essais lisent dans leur propre processus
pub fn read(flag: &str, input: Vec<u8>, timeout: std::time::Duration) -> Result<Vec<u8>, Failure> {
    let mut child = spawn(&[flag.as_ref()], Stdio::piped()).map_err(|error| Failure::Told(error.to_string()))?;
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        return Err(Failure::Crashed);
    };
    std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let (reply, errors) = (drain(stdout), drain(stderr));
    outcome(child, errors, timeout)?;
    Ok(reply.join().unwrap_or_default())
}

/// Une sortie lue au fil de l’eau par `each`, qui rend `false` pour arrêter le processus. `Ok(false)` : arrêté.
#[cfg_attr(test, allow(dead_code))] // les essais lisent dans leur propre processus
pub fn stream(args: &[&std::ffi::OsStr], mut each: impl FnMut(&[u8]) -> bool) -> Result<bool, Failure> {
    let mut child = spawn(args, Stdio::null()).map_err(|error| Failure::Told(error.to_string()))?;
    let (Some(mut stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else { return Err(Failure::Crashed) };
    let errors = drain(stderr);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match stdout.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) if each(&buffer[..count]) => {}
            Ok(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(false);
            }
        }
    }
    // Sa sortie est finie : il n’a plus rien à calculer.
    outcome(child, errors, std::time::Duration::from_secs(30)).map(|()| true)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(script: &str) -> Result<(), Failure> {
        let mut child = Command::new("/bin/sh").args(["-c", script]).stderr(Stdio::piped()).spawn().unwrap();
        let errors = drain(child.stderr.take().unwrap());
        outcome(child, errors, Duration::from_millis(500))
    }

    /// Une panne du lecteur ne montre jamais son texte de panique ; son erreur, si.
    #[test]
    fn a_reader_that_falls_is_an_error_not_a_crash() {
        assert!(run("exit 0").is_ok());
        assert!(matches!(run("echo 'Feuille illisible' >&2; exit 1"), Err(Failure::Told(message)) if message == "Feuille illisible"));
        assert!(matches!(run("echo 'thread main panicked' >&2; exit 101"), Err(Failure::Crashed)));
        assert!(matches!(run("kill -ABRT $$"), Err(Failure::Crashed)));
        assert!(matches!(run("exec sleep 30"), Err(Failure::TooLong)));
    }
}

#[cfg(all(test, windows))]
mod tests_windows {
    use super::*;

    /// Sous Windows aussi, l’erreur du lecteur se dit, et sa panne ne montre pas son texte.
    #[test]
    fn a_reader_says_its_error_not_its_panic() {
        let run = |script: &str| {
            let mut child = Command::new("cmd").args(["/d", "/c", script]).stderr(Stdio::piped()).spawn().unwrap();
            let errors = drain(child.stderr.take().unwrap());
            outcome(child, errors, std::time::Duration::from_secs(10))
        };
        assert!(run("exit 0").is_ok());
        let told = run("echo Feuille illisible>&2& exit 1");
        assert!(matches!(&told, Err(Failure::Told(message)) if message == "Feuille illisible"), "{told:?}");
        assert!(matches!(run("echo thread main panicked>&2& exit 101"), Err(Failure::Crashed)));
    }
}
