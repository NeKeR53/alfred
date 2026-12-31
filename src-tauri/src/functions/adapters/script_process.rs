//! Lancer un programme dans son groupe de processus, lire ses sorties au fil de l’eau, et arrêter ce qui tourne.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::functions::scripts::{Process, ProcessOutput, Sink, MAX_STDERR, MAX_STDOUT};
use crate::platform::process_tree;

/// Pourquoi le programme n’a pas rendu de sortie.
pub(in crate::functions) enum ProcessFailure {
    Start(String),
    /// Arrêté par `stop_under`.
    Halted,
    TimedOut,
    Wait(String),
}

/// Programmes en cours et leur dossier courant : un module remplacé ou retiré arrête d’abord les siens. Sous
/// Windows, un processus dont le dossier courant est celui du module en empêche le renommage.
type Running = Mutex<HashMap<u64, (PathBuf, Arc<AtomicBool>)>>;

fn running() -> &'static Running {
    static RUNNING: OnceLock<Running> = OnceLock::new();
    RUNNING.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Inscription d’un programme en cours, retirée à sa fin.
struct Registered(u64);

impl Registered {
    fn new(dir: &Path) -> (Self, Arc<AtomicBool>) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut running) = running().lock() {
            running.insert(id, (dir.to_path_buf(), stop.clone()));
        }
        (Self(id), stop)
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        if let Ok(mut running) = running().lock() {
            running.remove(&self.0);
        }
    }
}

/// Arrête les programmes lancés depuis `dir` ou un de ses sous-dossiers, et attend leur fin jusqu’à `wait`. Rend
/// le nombre de programmes arrêtés.
pub fn stop_under(dir: &Path, wait: Duration) -> usize {
    let concerned: Vec<u64> = running()
        .lock()
        .map(|running| {
            running
                .iter()
                .filter(|(_, (cwd, _))| cwd.starts_with(dir))
                .map(|(id, (_, stop))| {
                    stop.store(true, Ordering::SeqCst);
                    *id
                })
                .collect()
        })
        .unwrap_or_default();
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        let left = running().lock().map(|running| concerned.iter().any(|id| running.contains_key(id))).unwrap_or(false);
        if !left {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    concerned.len()
}

/// Lit tout le flux, n’en garde que `limit` octets (le début, ou la fin avec `tail`), et dit s’il a débordé.
fn drain(mut stream: impl Read, limit: usize, tail: bool) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let mut overflow = false;
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                kept.extend_from_slice(&buffer[..read]);
                if kept.len() > limit {
                    overflow = true;
                    if tail {
                        kept.drain(..kept.len() - limit);
                    } else {
                        kept.truncate(limit);
                    }
                }
            }
        }
    }
    (kept, overflow)
}

/// Lecture d’une sortie qui en donne aussi chaque morceau au lecteur du fil de l’eau, puis un morceau vide à la fin.
struct Tee<'a, R: Read> {
    inner: R,
    sink: &'a mut Sink,
    gone: &'a AtomicBool,
}

impl<R: Read> Read for Tee<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        let open = self.gone.load(Ordering::SeqCst) || (self.sink)(&buffer[..read]);
        if read > 0 && !open {
            self.gone.store(true, Ordering::SeqCst);
        }
        Ok(read)
    }
}

/// `drain`, en donnant chaque morceau à `sink` s’il y en a un ; `gone` passe à vrai quand le lecteur est parti.
fn drain_to(stream: impl Read, limit: usize, tail: bool, sink: Option<Sink>, gone: &AtomicBool) -> (Vec<u8>, bool) {
    match sink {
        Some(mut sink) => drain(Tee { inner: stream, sink: &mut sink, gone }, limit, tail),
        None => drain(stream, limit, tail),
    }
}

#[cfg(unix)]
pub(in crate::functions) fn kill_group(pid: u32) {
    // SAFETY: kill(2) on our own process group; a stale id only fails with ESRCH.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

/// `base` : l’environnement réduit, avant les variables de `process`.
pub(in crate::functions) fn run(
    process: &Process,
    base: Vec<(String, String)>,
    stop_after: Option<Duration>,
    sink: Option<Sink>,
    err_sink: Option<Sink>,
    alive: Option<Box<dyn Fn() -> bool + Send>>,
) -> Result<ProcessOutput, ProcessFailure> {
    let mut command = Command::new(&process.program);
    command
        .args(&process.args)
        .current_dir(&process.dir)
        .env_clear()
        .envs(base)
        .envs(process.env.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Un groupe de processus à lui : on arrête aussi ce que le programme a lancé en arrière-plan.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let (mut child, owned) = process_tree::spawn(&mut command)
        .map_err(|error| ProcessFailure::Start(error.to_string()))?;
    let pid = child.id();
    #[cfg(not(unix))]
    let _ = pid;
    let (_registered, halted) = Registered::new(&process.dir);
    let stop = || {
        let _ = owned.terminate();
        #[cfg(unix)]
        kill_group(pid);
    };

    let input = process.input.clone();
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || {
            // Un programme qui ne lit pas son entrée ferme le tube : l’erreur d’écriture est sans importance.
            let _ = stdin.write_all(&input);
        });
    }
    let (out_tx, out_rx) = mpsc::channel();
    let gone = Arc::new(AtomicBool::new(false));
    if let Some(stdout) = child.stdout.take() {
        let gone = gone.clone();
        std::thread::spawn(move || {
            let _ = out_tx.send(drain_to(stdout, MAX_STDOUT, false, sink, &gone));
        });
    }
    let (err_tx, err_rx) = mpsc::channel();
    if let Some(stderr) = child.stderr.take() {
        let gone = gone.clone();
        std::thread::spawn(move || {
            let _ = err_tx.send(drain_to(stderr, MAX_STDERR, true, err_sink, &gone));
        });
    }

    let started = Instant::now();
    let deadline = started + process.timeout;
    let stop_at = stop_after.map(|after| started + after);
    let mut stopped = false;
    let mut checked = Instant::now();
    // La sortie, dès que le programme la ferme : il finit presque toujours à cet instant.
    let mut closed = None;
    let status = loop {
        if let Some(alive) = &alive {
            if checked.elapsed() >= Duration::from_millis(100) {
                checked = Instant::now();
                if !alive() {
                    gone.store(true, Ordering::SeqCst);
                }
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if halted.load(Ordering::SeqCst) => {
                stop();
                let _ = child.wait();
                return Err(ProcessFailure::Halted);
            }
            Ok(None) if stop_at.is_some_and(|at| Instant::now() >= at) || gone.load(Ordering::SeqCst) => {
                stop();
                stopped = true;
                match child.wait() {
                    Ok(status) => break status,
                    Err(error) => return Err(ProcessFailure::Wait(error.to_string())),
                }
            }
            Ok(None) if Instant::now() >= deadline => {
                stop();
                let _ = child.wait();
                return Err(ProcessFailure::TimedOut);
            }
            // Un programme qui attend ne réveille Alfred que dix fois par seconde ; sa fin se voit tout de suite.
            Ok(None) if closed.is_none() => {
                let next = stop_at.map_or(deadline, |at| at.min(deadline)).saturating_duration_since(Instant::now());
                closed = out_rx.recv_timeout(next.min(Duration::from_millis(100))).ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                stop();
                return Err(ProcessFailure::Wait(error.to_string()));
            }
        }
    };
    // Un processus resté en arrière-plan garde les tubes ouverts : on lui laisse un instant, puis on l’arrête.
    let collect = |rx: &mpsc::Receiver<(Vec<u8>, bool)>| {
        rx.recv_timeout(Duration::from_secs(2)).ok().or_else(|| {
            stop();
            rx.recv_timeout(Duration::from_secs(2)).ok()
        })
    };
    let (stdout, overflow) = closed.or_else(|| collect(&out_rx)).unwrap_or_default();
    let (stderr, _) = collect(&err_rx).unwrap_or_default();
    #[cfg(unix)]
    kill_group(pid);
    Ok(ProcessOutput {
        success: status.success() && !stopped,
        code: status.code().filter(|_| !stopped),
        stdout: String::from_utf8_lossy(&stdout).to_string(),
        stderr: String::from_utf8_lossy(&stderr).to_string(),
        overflow,
        stopped,
    })
}
