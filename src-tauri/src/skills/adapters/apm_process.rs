//! Les processus d’APM et d’uv : sans entrée, avec un délai, et arrêtés avec tout leur arbre sur « Annuler ».

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Après un arrêt, attente au plus des sorties restées ouvertes.
const DRAIN: Duration = Duration::from_secs(2);

/// Annulations demandées : chaque « Annuler » l’avance d’un cran. Une commande partie avant un « Annuler » s’arrête,
/// qu’elle tourne déjà ou qu’elle attende son tour.
/// Compté par dossier de données d’Alfred (une instance ; plusieurs en test).
static CANCELS: std::sync::Mutex<BTreeMap<PathBuf, u64>> = std::sync::Mutex::new(BTreeMap::new());
/// Processus d’APM et d’uv en cours, par numéro : « Annuler » arrête chacun avec tout son arbre.
pub(in crate::skills) static RUNNING: std::sync::Mutex<Vec<(u64, PathBuf, crate::platform::process_tree::OwnedProcess)>> = std::sync::Mutex::new(Vec::new());

thread_local! {
    /// Compte des annulations au moment où la demande de la page est arrivée. Hors d’une demande, le compte est pris au
    /// lancement du processus.
    static ASKED_AT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// La demande en cours sur ce fil, jusqu’à ce que cette garde tombe.
pub(in crate::skills) struct Asked;

impl Drop for Asked {
    fn drop(&mut self) {
        ASKED_AT.with(|cell| cell.set(None));
    }
}

pub(in crate::skills) fn asked(at: u64) -> Asked {
    ASKED_AT.with(|cell| cell.set(Some(at)));
    Asked
}

pub(in crate::skills) fn cancels(data_dir: &Path) -> u64 {
    CANCELS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(data_dir).copied().unwrap_or(0)
}

/// Arrête toute commande d’APM ou d’uv en cours ou en attente, avec ses descendants.
pub(in crate::skills) fn cancel(data_dir: &Path) -> usize {
    *CANCELS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).entry(data_dir.to_path_buf()).or_default() += 1;
    let stopped: Vec<_> = {
        let mut running = RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mine, others) = std::mem::take(&mut *running).into_iter().partition(|(_, dir, _)| dir == data_dir);
        *running = others;
        mine
    };
    for (_, _, process) in &stopped {
        let _ = process.terminate();
    }
    stopped.len()
}

/// Ce qui part.
pub(in crate::skills) struct Tool<'a> {
    pub program: &'a Path,
    pub args: Vec<String>,
    pub cwd: Option<&'a Path>,
    pub env: Vec<(&'static str, OsString)>,
    pub env_remove: Vec<&'static str>,
}

/// Pourquoi il n’a pas fini de lui-même.
pub(in crate::skills) enum Stopped {
    Cancelled,
    Start(std::io::Error),
    Lost(std::io::Error),
    Late,
}

pub(in crate::skills) struct Output {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Lance l’outil sans entrée (aucune question ne peut l’attendre), lit ses sorties et l’arrête, avec tout son arbre,
/// passé `limit` ou sur « Annuler ». La réponse n’attend jamais un descendant resté en vie.
pub(in crate::skills) fn run(data_dir: &Path, tool: Tool, limit: Duration) -> Result<Output, Stopped> {
    let asked_at = ASKED_AT.with(|cell| cell.get()).unwrap_or_else(|| cancels(data_dir));
    if cancels(data_dir) != asked_at {
        return Err(Stopped::Cancelled);
    }
    let mut command = Command::new(tool.program);
    command.args(&tool.args).envs(tool.env.iter().map(|(name, value)| (name, value)));
    for name in &tool.env_remove {
        command.env_remove(name);
    }
    if let Some(cwd) = tool.cwd {
        command.current_dir(cwd);
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let (mut child, process) = crate::platform::process_tree::spawn(&mut command).map_err(Stopped::Start)?;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((id, data_dir.to_path_buf(), process));
    let take = |id: u64| {
        let mut running = RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        running.iter().position(|(entry, ..)| *entry == id).map(|index| running.remove(index).2)
    };
    let (sender, receiver) = std::sync::mpsc::channel::<(usize, String)>();
    for (index, stream) in [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)]
        .into_iter()
        .enumerate()
    {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut stream = stream;
            let _ = sender.send((index, read_all(stream.as_mut())));
        });
    }
    drop(sender);
    let started = Instant::now();
    let ended = loop {
        match child.try_wait() {
            // Arrêté par « Annuler » : c’est une annulation, pas un échec d’APM.
            Ok(Some(_)) if cancels(data_dir) != asked_at => break Err(Stopped::Cancelled),
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => break Err(Stopped::Lost(error)),
        }
        let stop = if cancels(data_dir) != asked_at {
            Some(Stopped::Cancelled)
        } else if started.elapsed() > limit {
            Some(Stopped::Late)
        } else {
            None
        };
        if let Some(why) = stop {
            if let Some(process) = take(id) {
                let _ = process.terminate();
            }
            let _ = child.kill();
            let _ = child.wait();
            break Err(why);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    take(id);
    let mut texts = [String::new(), String::new()];
    let deadline = Instant::now() + if ended.is_ok() { Duration::from_secs(10) } else { DRAIN };
    for _ in 0..2 {
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((index, text)) => texts[index] = text,
            Err(_) => break,
        }
    }
    let [stdout, stderr] = texts;
    Ok(Output { ok: ended?.success(), stdout, stderr })
}

fn read_all(stream: Option<&mut impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(stream) = stream {
        let _ = stream.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
