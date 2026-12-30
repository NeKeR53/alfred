//! Un modèle calculé dans son propre processus (Laya, e5) : l’exécutable d’Alfred relancé. Une panne du pilote graphique
//! ne ferme pas Alfred. Une demande JSON par ligne, une réponse par ligne ; la fin de son entrée (Alfred arrêté) le
//! termine.

use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::kernel::error::{AppError, AppResult};

/// Lecture du modèle et préparation de la carte graphique.
const WORKER_READY: std::time::Duration = std::time::Duration::from_secs(120);
const WORKER_REPLY: std::time::Duration = std::time::Duration::from_secs(60);

pub enum Failure {
    /// Le processus est tombé, n’a pas démarré, ou son calcul a échoué : un autre moteur peut y arriver.
    Crashed(String),
    Refused(AppError),
}

impl Failure {
    pub fn into_error(self) -> AppError {
        match self {
            Failure::Crashed(reason) => AppError::new(reason),
            Failure::Refused(error) => error,
        }
    }
}

/// Le processus, modèle chargé. Le lâcher l’arrête.
pub struct Worker {
    pipes: Mutex<Pipes>,
}

struct Pipes {
    child: std::process::Child,
    input: std::process::ChildStdin,
    replies: std::sync::mpsc::Receiver<String>,
    /// Une réponse a manqué ou n’a pas pu être lue : la suivante répondrait peut-être à la demande d’avant.
    lost: bool,
}

impl Drop for Pipes {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    pub fn start(program: &Path, args: &[&str], dir: &Path) -> Result<Self, Failure> {
        use std::io::BufRead;
        use std::process::Stdio;
        let crashed = |what: &str| Failure::Crashed(format!("le processus de calcul {what}"));
        let mut command = std::process::Command::new(program);
        command.args(args).arg(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let mut child = command.spawn().map_err(|error| crashed(&format!("n’a pas démarré ({error})")))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else { return Err(crashed("n’a pas démarré")) };
        let (sender, replies) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(output).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let pipes = Pipes { child, input, replies, lost: false };
        let ready = pipes.replies.recv_timeout(WORKER_READY).map_err(|_| crashed("s’est arrêté au chargement"))?;
        let ready: Value = serde_json::from_str(&ready).map_err(|_| crashed("a mal répondu"))?;
        match ready["device"].as_str() {
            Some(device) => log::info!("Modèle local {} : calcul sur {device}", args.first().copied().unwrap_or_default()),
            None => return Err(Failure::Crashed(ready["error"].as_str().unwrap_or("réponse inattendue").to_string())),
        }
        Ok(Self { pipes: Mutex::new(pipes) })
    }

    pub fn call(&self, args: &Value) -> Result<Value, Failure> {
        self.call_for(args, WORKER_REPLY)
    }

    /// Comme [`Worker::call`], avec un délai de réponse à soi (un calcul long sur le processeur, une image).
    pub fn call_for(&self, args: &Value, timeout: std::time::Duration) -> Result<Value, Failure> {
        use std::io::Write;
        let crashed = || Failure::Crashed("le processus de calcul s’est arrêté".into());
        let mut pipes = self.pipes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if pipes.lost {
            return Err(crashed());
        }
        let asked = writeln!(pipes.input, "{args}").and_then(|()| pipes.input.flush()).is_ok();
        let reply = asked.then(|| pipes.replies.recv_timeout(timeout).ok()).flatten();
        let Some(mut reply) = reply.and_then(|reply| serde_json::from_str::<Value>(&reply).ok()) else {
            // Un autre appel attend peut-être déjà son tour sur ce processus : il s’arrête, et ne répond plus.
            pipes.lost = true;
            let _ = pipes.child.kill();
            return Err(crashed());
        };
        match reply.get_mut("result") {
            Some(result) => Ok(result.take()),
            // Un calcul qui échoue sur la carte (mémoire, résultat invalide) est refait sur le processeur.
            None => Err(Failure::Crashed(reply["error"].as_str().unwrap_or("réponse inattendue").to_string())),
        }
    }
}


/// Le côté processus : annonce le moteur, puis répond aux demandes jusqu’à la fin de l’entrée. Rend le code de sortie.
pub fn serve<M>(load: impl FnOnce() -> AppResult<(M, String)>, answer: impl Fn(&M, &Value) -> AppResult<Value>) -> i32 {
    use std::io::{BufRead, Write};
    crate::platform::isolated::end_on_panic();
    // Faux quand plus personne ne lit : Alfred s’est fermé, ou a abandonné ce calcul. `println!` paniquerait.
    let say = |message: Value| {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{message}").and_then(|()| out.flush()).is_ok()
    };
    let model = match load() {
        Ok((model, device)) => {
            say(json!({ "device": device }));
            model
        }
        Err(error) => {
            say(json!({ "error": error.message }));
            return 1;
        }
    };
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let reply = serde_json::from_str::<Value>(&line).map_err(|error| AppError::new(error.to_string())).and_then(|args| answer(&model, &args));
        if !say(reply.map_or_else(|error| json!({ "error": error.message }), |result| json!({ "result": result }))) {
            break;
        }
    }
    0
}

/// Fils donnés au calcul sur le processeur : la moitié des cœurs logiques, entre 4 et 8 ; au-delà, la mémoire limite.
#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub fn threads() -> usize {
    (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(4, 8)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Réponses, échec, arrêt, chargement refusé (faux processus).
    #[test]
    fn the_worker_answers_and_its_failures_are_told() {
        let dir = tempfile::tempdir().unwrap();
        let start = |script: &str| Worker::start(Path::new("/bin/sh"), &["-c", script, "faux"], dir.path());
        let worker = start(
            r#"echo '{"device":"Vulkan0"}'; while read -r line; do case "$line" in *plante*) exit 1;; *refus*) echo '{"error":"mémoire"}';; *) echo '{"result":{"choice":"a"}}';; esac; done"#,
        )
        .ok()
        .unwrap();
        assert_eq!(worker.call(&json!({ "text": "x" })).ok().unwrap(), json!({ "choice": "a" }));
        assert!(matches!(worker.call(&json!({ "text": "refus" })), Err(Failure::Crashed(reason)) if reason == "mémoire"));
        assert!(matches!(worker.call(&json!({ "text": "plante" })), Err(Failure::Crashed(_))));
        assert!(matches!(start(r#"echo '{"error":"aucune carte"}'"#), Err(Failure::Crashed(reason)) if reason == "aucune carte"));
        assert!(matches!(start("exit 3"), Err(Failure::Crashed(_))));
        assert!(matches!(Worker::start(Path::new("/absent"), &[], dir.path()), Err(Failure::Crashed(_))));
    }

    /// Un calcul trop long : son processus est arrêté. Sa réponse tardive ne sert jamais à la demande suivante.
    #[test]
    fn a_late_reply_never_answers_the_next_call() {
        let dir = tempfile::tempdir().unwrap();
        let script = r#"echo '{"device":"cpu"}'; read -r line; sleep 1; echo '{"result":"ancienne"}'; read -r line; sleep 5"#;
        let worker = Worker::start(Path::new("/bin/sh"), &["-c", script, "faux"], dir.path()).ok().unwrap();
        assert!(worker.call_for(&json!(1), std::time::Duration::from_millis(200)).is_err());
        std::thread::sleep(std::time::Duration::from_millis(1200));
        assert!(worker.call_for(&json!(2), std::time::Duration::from_millis(500)).is_err());
    }
}
