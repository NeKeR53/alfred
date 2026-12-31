//! Arrêt complet d’un CLI d’agent (Claude Code, Codex, OpenCode) lancé par `agents`.
//!
//! Tuer le seul processus direct ne suffit pas, surtout par SIGKILL sur macOS. Or `codex` est souvent un script Node qui lance
//! le vrai binaire : SIGKILL ne peut pas être relayé, si bien que `codex app-server`, ses serveurs MCP et ses
//! commandes restaient vivants après l’archivage d’un agent. `terminate_tree` arrête tout l’arbre, en commençant par
//! une demande d’arrêt propre.
use crate::kernel::error::AppError;
use std::collections::{HashMap, HashSet};

/// Délai laissé aux processus pour s’arrêter proprement avant l’arrêt forcé.
#[cfg(not(windows))]
const GRACE_PERIOD: std::time::Duration = std::time::Duration::from_millis(1_500);

#[cfg(windows)]
const TASKKILL_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);
/// Attente commune des arrêts à la fermeture d’Alfred.
const CLOSING_LIMIT: std::time::Duration = std::time::Duration::from_secs(6);

/// Fait tous ces arrêts en même temps, et les attend au plus [`CLOSING_LIMIT`]. L’un après l’autre, dix agents qui
/// tardent à s’arrêter figeaient la fermeture d’Alfred quinze secondes.
pub(crate) fn all_at_once(stops: Vec<Box<dyn FnOnce() + Send>>) {
    let (running, ended) = std::sync::mpsc::channel::<()>();
    for stop in stops {
        let running = running.clone();
        std::thread::spawn(move || {
            stop();
            drop(running);
        });
    }
    drop(running);
    // Rien n’est envoyé : l’attente finit quand le dernier fil a lâché son bout du canal.
    let _ = ended.recv_timeout(CLOSING_LIMIT);
}

fn error() -> AppError {
    AppError::new("Impossible d’arrêter le processus de l’agent.")
}

/// Registre des processus lancés par cette instance d’Alfred, dans ses données : `pid alfred heure` par ligne. Alfred les
/// arrête lui-même (fin de conversation, fermeture). S’il ne se ferme pas normalement (relance après une mise à jour,
/// arrêt de `tauri dev`, plantage), ses processus lui survivaient, surtout sous Windows où ils sont lancés sans Job
/// Object : des serveurs OpenCode orphelins s’accumulaient et gardaient des fichiers ouverts. Au démarrage suivant,
/// `init` arrête ceux d’une instance qui n’est plus là.
static REGISTRY: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
static REGISTRY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Au-delà, le registre est réécrit avec les seuls processus encore vivants.
const REGISTRY_PRUNE: usize = 200;

/// Un processus suivi, l’instance d’Alfred qui l’a lancé, et quand (secondes ; absente d’un registre d’avant).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tracked {
    pid: u32,
    owner: u32,
    at: Option<u64>,
}

/// Écart admis entre le départ d’un processus et son inscription au registre.
const TRACKING_DELAY: u64 = 10;

fn seconds(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

fn read_registry(path: &std::path::Path) -> Vec<Tracked> {
    // Sans registre lisible, les processus d’une instance disparue ne sont pas retrouvés : l’échec est noté.
    let text = crate::kernel::adapters::best_effort::read_if_exists(path).unwrap_or_else(|error| {
        log::warn!("registre des processus illisible ({}) : {error}", path.display());
        None
    });
    text.unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some(Tracked { pid: fields.next()?.parse().ok()?, owner: fields.next()?.parse().ok()?, at: fields.next().and_then(|at| at.parse().ok()) })
        })
        .collect()
}

fn write_registry(path: &std::path::Path, entries: &[Tracked]) {
    let text: String = entries
        .iter()
        .map(|Tracked { pid, owner, at }| at.map_or_else(|| format!("{pid} {owner}\n"), |at| format!("{pid} {owner} {at}\n")))
        .collect();
    // Sans ce registre, les processus d’une instance disparue ne seraient pas retrouvés : l’échec est noté.
    crate::kernel::adapters::best_effort::write(path, text);
}

/// Processus d’une instance d’Alfred disparue, encore vivants : son parent est cette instance (Windows garde le
/// parent d’origine) ou le système (`1`, macOS et Linux rattachent les orphelins), jamais une instance vivante.
fn orphans(entries: &[Tracked], parents: &HashMap<u32, u32>, me: u32) -> Vec<Tracked> {
    entries
        .iter()
        .copied()
        .filter(|Tracked { pid, owner, .. }| {
            *owner != me
                && *pid != me
                && !parents.contains_key(owner)
                && parents.get(pid).is_some_and(|parent| parent == owner || *parent == 1)
        })
        .collect()
}

/// Le processus qui porte ce numéro aujourd’hui est-il celui du registre ? Le système réutilise les numéros, surtout
/// après un redémarrage : sans cette question, Alfred arrêterait un programme de l’utilisateur. `written` : dernière
/// écriture du registre, après laquelle aucun processus suivi n’a pu partir.
fn is_the_tracked_one(entry: &Tracked, started: Option<u64>, written: u64) -> bool {
    match (started, entry.at) {
        (Some(started), Some(at)) => started.abs_diff(at) <= TRACKING_DELAY,
        (Some(started), None) => started <= written + 1,
        (None, _) => false,
    }
}

/// À appeler une fois au démarrage, avec le dossier des données d’Alfred : tient le registre de cette instance tout de
/// suite, et arrête en arrière-plan les processus orphelins d’une instance précédente (jusqu’à `GRACE_PERIOD` chacun :
/// la fenêtre ne les attend pas).
pub(crate) fn start(data_dir: &std::path::Path) {
    let path = data_dir.join("agent-processes.txt");
    let previous = read_registry(&path);
    let written = std::fs::metadata(&path).and_then(|file| file.modified()).map_or(0, seconds);
    let _ = REGISTRY.set(path.clone());
    if !previous.is_empty() {
        std::thread::spawn(move || clean(&path, &previous, written));
    }
}

/// Arrête les orphelins de `previous` (le registre lu au démarrage) et retire les entrées mortes. Le registre n’est
/// verrouillé que pour son écriture : un agent lancé entre-temps n’attend pas, et son entrée reste.
fn clean(path: &std::path::Path, previous: &[Tracked], written: u64) {
    let me = std::process::id();
    let Ok(parents) = parent_map() else { return };
    for entry in orphans(previous, &parents, me) {
        if is_the_tracked_one(&entry, started_at(entry.pid), written) {
            let _ = terminate_orphan(entry.pid, &parents);
        }
    }
    let _guard = REGISTRY_LOCK.lock();
    let kept: Vec<Tracked> = read_registry(path)
        .into_iter()
        // Ceux d’une autre instance encore ouverte restent à elle ; ceux lancés depuis le démarrage restent à celle-ci.
        .filter(|entry| {
            let Tracked { pid, owner, .. } = *entry;
            !previous.contains(entry) || (owner != me && parents.contains_key(&owner) && parents.contains_key(&pid))
        })
        .collect();
    write_registry(path, &kept);
}

/// Ceux de `pids` qui sont Alfred ou un de ses descendants. Liste des processus illisible : Alfred seul.
pub(crate) fn ours(pids: &[u32]) -> HashSet<u32> {
    let parents = parent_map().unwrap_or_default();
    descendants_of(std::process::id(), pids, &parents)
}

fn descendants_of(me: u32, pids: &[u32], parents: &HashMap<u32, u32>) -> HashSet<u32> {
    // Windows réutilise les numéros : la remontée est bornée, une boucle ne la retient pas.
    let is_ours = |pid: u32| std::iter::successors(Some(pid), |pid| parents.get(pid).copied()).take(32).any(|pid| pid == me);
    pids.iter().copied().filter(|pid| is_ours(*pid)).collect()
}

fn track(pid: u32) {
    let Some(path) = REGISTRY.get() else { return };
    let _guard = REGISTRY_LOCK.lock();
    let mut entries = read_registry(path);
    entries.push(Tracked { pid, owner: std::process::id(), at: Some(seconds(std::time::SystemTime::now())) });
    if entries.len() > REGISTRY_PRUNE {
        if let Ok(parents) = parent_map() {
            entries.retain(|entry| parents.contains_key(&entry.pid));
        }
    }
    write_registry(path, &entries);
}

fn untrack(pid: u32) {
    let Some(path) = REGISTRY.get() else { return };
    let _guard = REGISTRY_LOCK.lock();
    let mut entries = read_registry(path);
    entries.retain(|entry| entry.pid != pid);
    write_registry(path, &entries);
}

/// Processus vivants et leur parent.
#[cfg(not(windows))]
fn parent_map() -> Result<HashMap<u32, u32>, AppError> {
    let output = std::process::Command::new("/bin/ps")
        .args(["-Ao", "pid=,ppid="])
        .output()
        .map_err(|_| error())?;
    if !output.status.success() {
        return Err(error());
    }
    Ok(parse_parent_map(&String::from_utf8_lossy(&output.stdout)))
}

#[cfg(not(windows))]
fn parse_parent_map(text: &str) -> HashMap<u32, u32> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let ppid = fields.next()?.parse().ok()?;
            Some((pid, ppid))
        })
        .collect()
}

/// Heure de départ d’un processus, en secondes. `None` s’il est parti ou illisible.
#[cfg(not(windows))]
fn started_at(pid: u32) -> Option<u64> {
    let output = std::process::Command::new("/bin/ps").args(["-o", "etime=", "-p", &pid.to_string()]).output().ok()?;
    let elapsed = parse_elapsed(&String::from_utf8_lossy(&output.stdout))?;
    seconds(std::time::SystemTime::now()).checked_sub(elapsed)
}

/// `[[jours-]heures:]minutes:secondes`, comme `ps` l’écrit.
#[cfg(not(windows))]
fn parse_elapsed(text: &str) -> Option<u64> {
    let text = text.trim();
    let (days, clock) = text.split_once('-').unwrap_or(("0", text));
    let clock = clock.split(':').map(|part| part.parse::<u64>().ok()).collect::<Option<Vec<_>>>()?;
    let clock = (clock.len() >= 2).then(|| clock.iter().fold(0, |total, part| total * 60 + part))?;
    Some(days.parse::<u64>().ok()? * 86_400 + clock)
}

#[cfg(windows)]
fn started_at(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: Read-only handle on a process id; closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: The handle is open and the four structures are valid for writing.
    let read = unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
    // SAFETY: The handle is owned by this function.
    unsafe { CloseHandle(process) };
    // Dixièmes de microseconde depuis 1601, ramenés à 1970.
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    (read != 0).then(|| (ticks / 10_000_000).saturating_sub(11_644_473_600))
}

#[cfg(windows)]
fn parent_map() -> Result<HashMap<u32, u32>, AppError> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
    };
    // SAFETY: Read-only snapshot of the process table; the handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(error());
    }
    let mut parents = HashMap::new();
    // SAFETY: PROCESSENTRY32W accepts zero-initialization with dwSize filled below.
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: Snapshot and entry are valid for the enumeration calls.
    let mut available = unsafe { Process32FirstW(snapshot, &mut entry) };
    while available != 0 {
        parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        // SAFETY: Same valid snapshot and entry used by Process32FirstW.
        available = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    // SAFETY: The snapshot handle is owned by this function.
    unsafe { CloseHandle(snapshot) };
    Ok(parents)
}

/// Le processus et tous ses descendants, parents d’abord.
fn process_tree(root: u32, parents: &HashMap<u32, u32>) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, &ppid) in parents {
        if pid != ppid {
            children.entry(ppid).or_default().push(pid);
        }
    }
    let mut tree = vec![root];
    let mut seen = HashSet::from([root]);
    let mut index = 0;
    while index < tree.len() {
        for &child in children.get(&tree[index]).into_iter().flatten() {
            if seen.insert(child) {
                tree.push(child);
            }
        }
        index += 1;
    }
    tree
}

/// Seul un enfant direct de Alfred peut être arrêté : un identifiant recyclé ou étranger est ignoré.
fn owned_tree(pid: u32, parents: &HashMap<u32, u32>) -> Option<Vec<u32>> {
    (parents.get(&pid) == Some(&std::process::id())).then(|| process_tree(pid, parents))
}

#[cfg(not(windows))]
pub(crate) fn terminate_tree(pid: u32) -> Result<(), AppError> {
    let Some(tree) = owned_tree(pid, &parent_map()?) else {
        return Ok(());
    };
    stop_tree(&tree)
}

/// Arrête un orphelin d’une instance disparue et ses descendants.
#[cfg(not(windows))]
fn terminate_orphan(pid: u32, parents: &HashMap<u32, u32>) -> Result<(), AppError> {
    stop_tree(&process_tree(pid, parents))
}

/// Arrêt propre de tout l’arbre, puis forcé passé `GRACE_PERIOD`.
#[cfg(not(windows))]
fn stop_tree(tree: &[u32]) -> Result<(), AppError> {
    let tree = tree.to_vec();
    let signal = |pids: &[u32], signal: i32| {
        for &pid in pids {
            // SAFETY: kill(2) only sends a signal; every pid belongs to the verified agent tree.
            unsafe { libc::kill(pid as libc::pid_t, signal) };
        }
    };
    signal(&tree, libc::SIGTERM);
    let started = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let alive = parent_map()?;
        let survivors: Vec<u32> = tree
            .iter()
            .copied()
            .filter(|pid| alive.contains_key(pid))
            .collect();
        if survivors.is_empty() {
            return Ok(());
        }
        if started.elapsed() >= GRACE_PERIOD {
            signal(&survivors, libc::SIGKILL);
            return Ok(());
        }
    }
}

/// `taskkill` peut rester sans réponse (antivirus, poste surchargé) : passé [`TASKKILL_LIMIT`], il est abandonné.
#[cfg(windows)]
fn taskkill(pid: u32) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let mut child = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| error())?;
    let started = std::time::Instant::now();
    while child.try_wait().map_err(|_| error())?.is_none() {
        if started.elapsed() >= TASKKILL_LIMIT {
            let _ = child.kill();
            return Err(error());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn terminate_tree(pid: u32) -> Result<(), AppError> {
    if owned_tree(pid, &parent_map()?).is_none() {
        return Ok(());
    }
    // taskkill /T parcourt lui-même l’arbre tant que la racine est vivante.
    taskkill(pid)
}

/// Arrête un orphelin d’une instance disparue et ses descendants.
#[cfg(windows)]
fn terminate_orphan(pid: u32, _parents: &HashMap<u32, u32>) -> Result<(), AppError> {
    taskkill(pid)
}

/// Processus d’agent lancé par Alfred. Comme dans OneApp, il est lancé directement, sans Job Object ; son arrêt
/// parcourt tout son arbre (`taskkill /T` sous Windows).
pub(crate) struct OwnedProcess {
    pid: u32,
}

impl OwnedProcess {
    /// Arrête le processus et tous ses descendants.
    pub(crate) fn terminate(&self) -> Result<(), AppError> {
        let result = terminate_tree(self.pid);
        untrack(self.pid);
        result
    }
}

/// Processus lancé sans `Command` (conteneur Windows des agents, `CreateProcessW`) : suivi et arrêté comme les autres.
#[cfg(windows)]
pub(crate) fn adopt(pid: u32) -> OwnedProcess {
    track(pid);
    OwnedProcess { pid }
}

/// Lance `command` en gardant de quoi arrêter tout son arbre.
pub(crate) fn spawn(command: &mut std::process::Command) -> std::io::Result<(std::process::Child, OwnedProcess)> {
    // Sous Windows, un programme en mode console (script, interpréteur, outil du poste) ouvrirait sa propre
    // fenêtre noire à chaque lancement : il tourne sans fenêtre, sa sortie est lue par Alfred.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let child = command.spawn()?;
    let pid = child.id();
    track(pid);
    Ok((child, OwnedProcess { pid }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbre_complet_et_limite_aux_enfants_de_alfred() {
        let me = std::process::id();
        // Alfred → wrapper Node (10) → binaire codex (11) → serveurs MCP (12, 13) ; 20 n’appartient pas à Alfred.
        let parents = HashMap::from([(10, me), (11, 10), (12, 11), (13, 11), (20, 1), (21, 20)]);
        let mut tree = owned_tree(10, &parents).expect("enfant de Alfred");
        assert_eq!(tree.remove(0), 10);
        tree.sort_unstable();
        assert_eq!(tree, vec![11, 12, 13]);
        assert_eq!(owned_tree(20, &parents), None);
        assert_eq!(owned_tree(99, &parents), None);
    }

    #[test]
    fn alfred_et_ses_descendants_sont_a_lui() {
        // 30 et 31 se renvoient l’un à l’autre (numéro réutilisé sous Windows).
        let parents = HashMap::from([(5, 1), (10, 5), (11, 10), (20, 1), (30, 31), (31, 30)]);
        assert_eq!(descendants_of(5, &[5, 11, 20, 30, 99], &parents), HashSet::from([5, 11]));
    }

    #[cfg(not(windows))]
    #[test]
    fn arrete_un_enfant_et_ses_descendants() {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 30 & wait"])
            .spawn()
            .expect("processus de test");
        std::thread::sleep(std::time::Duration::from_millis(200));
        let grandchildren = process_tree(child.id(), &parent_map().unwrap());
        assert!(grandchildren.len() >= 2, "le shell doit avoir lancé sleep");
        terminate_tree(child.id()).unwrap();
        child.wait().unwrap();
        let alive = parent_map().unwrap();
        assert!(grandchildren.iter().all(|pid| !alive.contains_key(pid)));
    }

    fn tracked(pid: u32, owner: u32) -> Tracked {
        Tracked { pid, owner, at: None }
    }

    #[test]
    fn seuls_les_orphelins_d_une_instance_disparue_sont_arretes() {
        let me = 500;
        // 100 : ancienne instance morte ; 300 : autre instance vivante.
        let parents = HashMap::from([(10, 100), (11, 1), (12, 300), (13, me), (14, 42), (300, 1), (42, 1), (me, 1)]);
        // Le dernier : un numéro d’avant, porté aujourd’hui par Alfred lui-même.
        let entries = [(10, 100), (11, 100), (12, 300), (13, me), (14, 100), (15, 100), (me, 100)].map(|(pid, owner)| tracked(pid, owner));
        let mut found: Vec<u32> = orphans(&entries, &parents, me).iter().map(|entry| entry.pid).collect();
        found.sort_unstable();
        // 12 : instance vivante ; 13 : à moi ; 14 : identifiant recyclé (autre parent vivant) ; 15 : déjà arrêté.
        assert_eq!(found, vec![10, 11]);
    }

    #[test]
    fn un_numero_reutilise_n_est_pas_l_agent_du_registre() {
        let known = Tracked { pid: 10, owner: 100, at: Some(5_000) };
        assert!(is_the_tracked_one(&known, Some(4_999), 9_000));
        assert!(!is_the_tracked_one(&known, Some(8_000), 9_000), "parti plus tard : un autre programme");
        assert!(!is_the_tracked_one(&known, None, 9_000), "heure illisible : on n’y touche pas");
        // Registre d’avant, sans heure : un processus parti après sa dernière écriture n’y est pas.
        assert!(is_the_tracked_one(&tracked(10, 100), Some(8_000), 9_000));
        assert!(!is_the_tracked_one(&tracked(10, 100), Some(9_500), 9_000));
        let me = started_at(std::process::id()).unwrap();
        assert!(seconds(std::time::SystemTime::now()) - me < 3_600, "{me}");
    }

    #[cfg(not(windows))]
    #[test]
    fn lit_l_age_d_un_processus() {
        assert_eq!(parse_elapsed("   01:05\n"), Some(65));
        assert_eq!(parse_elapsed("02:01:05"), Some(7_265));
        assert_eq!(parse_elapsed("3-02:01:05"), Some(266_465));
        assert_eq!(parse_elapsed(""), None);
    }

    /// Cinq agents sourds à la demande d’arrêt : la fermeture dure le délai d’un seul.
    #[cfg(not(windows))]
    #[test]
    fn la_fermeture_arrete_tous_les_agents_en_meme_temps() {
        let mut agents: Vec<_> = (0..5)
            .map(|_| spawn(std::process::Command::new("/bin/sh").args(["-c", "trap '' TERM; while :; do sleep 1; done"])).unwrap())
            .collect();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut children = Vec::new();
        let mut stops: Vec<Box<dyn FnOnce() + Send>> = Vec::new();
        for (child, owned) in agents.drain(..) {
            children.push(child);
            stops.push(Box::new(move || owned.terminate().unwrap()));
        }
        let started = std::time::Instant::now();
        all_at_once(stops);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
        for mut child in children {
            assert!(child.wait().unwrap().code().is_none(), "arrêté de force");
        }
    }

    #[test]
    fn le_registre_garde_pid_instance_et_heure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("registre.txt");
        let entries = [tracked(10, 100), Tracked { pid: 11, owner: 100, at: Some(1_797_900_000) }];
        write_registry(&path, &entries);
        assert_eq!(read_registry(&path), entries);
        std::fs::write(&path, "10 100\nabîmé\n12 7\n").unwrap();
        assert_eq!(read_registry(&path), vec![tracked(10, 100), tracked(12, 7)]);
    }

    /// Un vrai orphelin (rattaché au système) d’une instance disparue est arrêté au démarrage ; le registre est vidé.
    #[cfg(not(windows))]
    #[test]
    fn le_demarrage_arrete_un_vrai_orphelin() {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 60 >/dev/null 2>&1 & echo $!"])
            .output()
            .expect("orphelin de test");
        let orphan: u32 = String::from_utf8_lossy(&output.stdout).trim().parse().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(parent_map().unwrap().contains_key(&orphan), "l’orphelin tourne");
        let dir = tempfile::tempdir().unwrap();
        // Instance disparue : un identifiant qui ne tourne pas.
        let gone = (4_000_000..4_100_000).find(|pid| !parent_map().unwrap().contains_key(pid)).unwrap();
        write_registry(&dir.path().join("agent-processes.txt"), &[Tracked { pid: orphan, owner: gone, at: Some(seconds(std::time::SystemTime::now())) }]);
        let started = std::time::Instant::now();
        start(dir.path());
        assert!(started.elapsed() < std::time::Duration::from_millis(50), "le démarrage n’attend pas l’arrêt");
        let deadline = started + std::time::Duration::from_secs(10);
        let registry = dir.path().join("agent-processes.txt");
        while (parent_map().unwrap().contains_key(&orphan) || !read_registry(&registry).is_empty())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(!parent_map().unwrap().contains_key(&orphan), "l’orphelin est arrêté");
        assert!(read_registry(&registry).is_empty());
    }

    #[cfg(not(windows))]
    #[test]
    fn lit_la_table_des_processus() {
        let parents = parse_parent_map("  1     0\n 42 1\nligne invalide\n");
        assert_eq!(parents.get(&42), Some(&1));
        assert_eq!(parents.len(), 2);
    }
}
