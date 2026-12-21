//! Arrêt complet d’un CLI d’agent (Claude Code, Codex, OpenCode) lancé par `agents`.
//!
//! Tuer le seul processus direct ne suffit pas, surtout par SIGKILL sur macOS. Or `codex` est souvent un script Node qui lance
//! le vrai binaire : SIGKILL ne peut pas être relayé, si bien que `codex app-server`, ses serveurs MCP et ses
//! commandes restaient vivants après l’archivage d’un agent. `terminate_tree` arrête tout l’arbre, en commençant par
//! une demande d’arrêt propre.
use crate::error::AppError;
use std::collections::{HashMap, HashSet};

/// Délai laissé aux processus pour s’arrêter proprement avant l’arrêt forcé.
#[cfg(not(windows))]
const GRACE_PERIOD: std::time::Duration = std::time::Duration::from_millis(1_500);

fn error() -> AppError {
    AppError::new("Impossible d’arrêter le processus de l’agent.")
}

/// Registre des processus lancés par cette instance d’Alfred, dans ses données : `pid alfred` par ligne. Alfred les
/// arrête lui-même (fin de conversation, fermeture). S’il ne se ferme pas normalement (relance après une mise à jour,
/// arrêt de `tauri dev`, plantage), ses processus lui survivaient, surtout sous Windows où ils sont lancés sans Job
/// Object : des serveurs OpenCode orphelins s’accumulaient et gardaient des fichiers ouverts. Au démarrage suivant,
/// `init` arrête ceux d’une instance qui n’est plus là.
static REGISTRY: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
static REGISTRY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Au-delà, le registre est réécrit avec les seuls processus encore vivants.
const REGISTRY_PRUNE: usize = 200;

fn read_registry(path: &std::path::Path) -> Vec<(u32, u32)> {
    // Sans registre lisible, les processus d’une instance disparue ne sont pas retrouvés : l’échec est noté.
    let text = crate::best_effort::read_if_exists(path).unwrap_or_else(|error| {
        log::warn!("registre des processus illisible ({}) : {error}", path.display());
        None
    });
    text.unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (pid, owner) = line.trim().split_once(' ')?;
            Some((pid.parse().ok()?, owner.parse().ok()?))
        })
        .collect()
}

fn write_registry(path: &std::path::Path, entries: &[(u32, u32)]) {
    let text: String = entries.iter().map(|(pid, owner)| format!("{pid} {owner}\n")).collect();
    // Sans ce registre, les processus d’une instance disparue ne seraient pas retrouvés : l’échec est noté.
    crate::best_effort::write(path, text);
}

/// Processus d’une instance d’Alfred disparue, encore vivants : son parent est cette instance (Windows garde le
/// parent d’origine) ou le système (`1`, macOS et Linux rattachent les orphelins), jamais une instance vivante.
fn orphans(entries: &[(u32, u32)], parents: &HashMap<u32, u32>, me: u32) -> Vec<u32> {
    entries
        .iter()
        .filter(|(pid, owner)| {
            *owner != me
                && !parents.contains_key(owner)
                && parents.get(pid).is_some_and(|parent| parent == owner || *parent == 1)
        })
        .map(|(pid, _)| *pid)
        .collect()
}

/// À appeler une fois au démarrage, avec le dossier des données d’Alfred : tient le registre de cette instance tout de
/// suite, et arrête en arrière-plan les processus orphelins d’une instance précédente (jusqu’à `GRACE_PERIOD` chacun :
/// la fenêtre ne les attend pas).
pub(crate) fn start(data_dir: &std::path::Path) {
    let path = data_dir.join("agent-processes.txt");
    let previous = read_registry(&path);
    let _ = REGISTRY.set(path.clone());
    if !previous.is_empty() {
        std::thread::spawn(move || clean(&path, &previous));
    }
}

/// Arrête les orphelins de `previous` (le registre lu au démarrage) et retire les entrées mortes. Le registre n’est
/// verrouillé que pour son écriture : un agent lancé entre-temps n’attend pas, et son entrée reste.
fn clean(path: &std::path::Path, previous: &[(u32, u32)]) {
    let me = std::process::id();
    let Ok(parents) = parent_map() else { return };
    for pid in orphans(previous, &parents, me) {
        let _ = terminate_orphan(pid, &parents);
    }
    let _guard = REGISTRY_LOCK.lock();
    let kept: Vec<(u32, u32)> = read_registry(path)
        .into_iter()
        // Ceux d’une autre instance encore ouverte restent à elle ; ceux lancés depuis le démarrage restent à celle-ci.
        .filter(|entry| {
            let (pid, owner) = *entry;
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
    entries.push((pid, std::process::id()));
    if entries.len() > REGISTRY_PRUNE {
        if let Ok(parents) = parent_map() {
            entries.retain(|(pid, _)| parents.contains_key(pid));
        }
    }
    write_registry(path, &entries);
}

fn untrack(pid: u32) {
    let Some(path) = REGISTRY.get() else { return };
    let _guard = REGISTRY_LOCK.lock();
    let mut entries = read_registry(path);
    entries.retain(|(known, _)| *known != pid);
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

#[cfg(windows)]
pub(crate) fn terminate_tree(pid: u32) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    if owned_tree(pid, &parent_map()?).is_none() {
        return Ok(());
    }
    // taskkill /T parcourt lui-même l’arbre tant que la racine est vivante.
    std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|_| error())?;
    Ok(())
}

/// Arrête un orphelin d’une instance disparue et ses descendants.
#[cfg(windows)]
fn terminate_orphan(pid: u32, _parents: &HashMap<u32, u32>) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|_| error())?;
    Ok(())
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

    #[test]
    fn seuls_les_orphelins_d_une_instance_disparue_sont_arretes() {
        let me = 500;
        // 100 : ancienne instance morte ; 300 : autre instance vivante.
        let parents = HashMap::from([(10, 100), (11, 1), (12, 300), (13, me), (14, 42), (300, 1), (42, 1)]);
        let entries = [(10, 100), (11, 100), (12, 300), (13, me), (14, 100), (15, 100)];
        let mut found = orphans(&entries, &parents, me);
        found.sort_unstable();
        // 12 : instance vivante ; 13 : à moi ; 14 : identifiant recyclé (autre parent vivant) ; 15 : déjà arrêté.
        assert_eq!(found, vec![10, 11]);
    }

    #[test]
    fn le_registre_garde_pid_et_instance() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("registre.txt");
        write_registry(&path, &[(10, 100), (11, 100)]);
        assert_eq!(read_registry(&path), vec![(10, 100), (11, 100)]);
        std::fs::write(&path, "10 100\nabîmé\n12 7\n").unwrap();
        assert_eq!(read_registry(&path), vec![(10, 100), (12, 7)]);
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
        write_registry(&dir.path().join("agent-processes.txt"), &[(orphan, gone)]);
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
