//! Dossiers accordés à un agent à fiche (AP-16, `docs/agents-et-pastille.md`) : en plus de son espace, l’agent lit ou
//! écrit dans les dossiers du poste que l’utilisateur lui donne.
//!
//! - **Où** : dans la base d’Alfred (table `agent_folders`), propres au poste, comme les dossiers des modules
//!   (`folders.rs`) ; jamais dans l’espace, que l’agent pourrait écrire. Une fiche qui passe d’un poste à l’autre n’emporte
//!   pas ses dossiers.
//! - **Niveau** : lecture et écriture (d’office, AP-119) ou lecture seule, dossier par dossier.
//! - **Donnés** sur la fiche, par Alfred ou Builder à la création d’un agent (`propose_agent`, champ `folders`), ou par la
//!   carte de `request_folder` : tous dans la même liste. Un dossier devenu introuvable y reste, et la fiche le dit.
//! - **Imposés à chaque harnais** à l’ouverture de la session (`agent_skill_fence::skill_fence` les met dans la clôture) :
//!   Claude (`--add-dir`, `Edit` refusé et `denyWrite` du bac à sable pour la lecture seule), Codex (entrées `read` et
//!   `write` du profil de permissions), OpenCode (`external_directory`, `edit` refusé, bac à sable du serveur).
//! - **Demandés par l’agent** (`request_folder`) : une carte d’accord dans la conversation, doublée dans la pastille ;
//!   l’accord ajoute le dossier à la fiche, en lecture et écriture sauf `write: false`.
//! - **Refusés** avec un message clair : la racine d’un disque, le dossier personnel entier, ce qui contient les
//!   données d’Alfred (`folders::refuse_reserved`).
//! - **Dossier d’un autre utilisateur** (AP-128) : donné comme un autre. Les droits du système décident ; ce qu’il refuse se
//!   lit sur la ligne du dossier (`roster.folders.check`).
//! - **Lecteur réseau** (AP-123) : donné comme un autre dossier, le partage entier compris. Lent ou éteint, il ne retient
//!   ni la fiche ni l’ouverture d’une session (`reach.rs`) : il reste dans la liste, « Introuvable ».
//! - **Outils du cœur** : aucun confinement (AP-101). `read_document`, `look_at_image` et les autres lisent le chemin
//!   donné ; ce que l’agent atteint, le mode de son harnais le décide.
//!
//! Alfred et Builder n’ont pas de fiche, donc pas de dossiers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agents::agent_roster::{ALFRED, BUILDER};
use crate::agents::agent_skill_fence::AgentFolder;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::reach::{self, Answer};
use crate::kernel::state::AppState;

/// Dossiers accordés au plus à un agent.
const MAX_FOLDERS: usize = 32;
/// Raison d’une demande de dossier, au plus.
const MAX_REASON: usize = 200;

/// Un dossier accordé à un agent, tel que la fiche le montre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantedFolder {
    /// Chemin absolu, tel que le poste l’écrit (sans le préfixe `\\?\` de Windows).
    pub path: String,
    /// Nom montré (le nom du dossier).
    pub label: String,
    /// Lecture et écriture ; sinon lecture seule.
    pub writable: bool,
    pub granted_at: String,
    /// `user` (fiche, Réglages, demande faite à Alfred) ou `request` (accord donné à une demande de l’agent).
    pub granted_by: String,
}

#[track_caller]

fn lock_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Connection>> {
    let db = state.app_db()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_folders (
           space TEXT NOT NULL, agent TEXT NOT NULL, path TEXT NOT NULL, label TEXT NOT NULL, writable INTEGER NOT NULL,
           granted_at TEXT NOT NULL, granted_by TEXT NOT NULL, PRIMARY KEY (space, agent, path));
         -- Le chemin tel que l’utilisateur l’a donné, quand c’est un lien ou un lecteur monté vers `path`.
         CREATE TABLE IF NOT EXISTS agent_folder_links (
           space TEXT NOT NULL, agent TEXT NOT NULL, given TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY (space, agent, given));",
    )?;
    Ok(db)
}

/// Retient le chemin donné par l’utilisateur s’il n’est pas le vrai chemin : l’agent s’en servira aussi.
fn remember_given(state: &AppState, agent: &str, given: &str, path: &Path) -> AppResult<()> {
    let given = Path::new(given.trim());
    if given == path {
        return Ok(());
    }
    let space = state.space()?.key();
    lock_db(state)?.execute(
        "INSERT OR REPLACE INTO agent_folder_links (space, agent, given, path) VALUES (?1, ?2, ?3, ?4)",
        params![space, agent, given.to_string_lossy(), path.to_string_lossy()],
    )?;
    Ok(())
}

/// Les dossiers de la fiche par le chemin que l’utilisateur a donné (lien, jonction, lecteur monté), tant qu’il y mène.
pub fn as_given(state: &AppState, agent: &str) -> Vec<AgentFolder> {
    let links = || -> AppResult<Vec<(String, bool)>> {
        let space = state.space()?.key();
        let db = lock_db(state)?;
        let mut statement = db.prepare(
            "SELECT l.given, f.writable, f.path FROM agent_folder_links l JOIN agent_folders f
             ON f.space = l.space AND f.agent = l.agent AND f.path = l.path WHERE l.space = ?1 AND l.agent = ?2 ORDER BY l.given",
        )?;
        let rows = statement.query_map(params![space, agent], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0, row.get::<_, String>(2)?)))?;
        let rows = rows.collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        drop(db);
        let given: Vec<&Path> = rows.iter().map(|(given, _, _)| Path::new(given)).collect();
        let found = reach::answers(&given, reach::OPENED);
        let leads = |answer: &Answer, path: &str| matches!(answer, Answer::Found { real, .. } if crate::accounts::api::plain(real) == Path::new(path));
        Ok(rows.into_iter().zip(found).filter(|((_, _, path), answer)| leads(answer, path)).map(|((given, writable, _), _)| (given, writable)).collect())
    };
    links().unwrap_or_default().into_iter().map(|(path, writable)| AgentFolder { path: path.into(), writable }).collect()
}

/// Un agent à fiche : ni Alfred, ni Builder, et un identifiant valide.
fn checked_agent(agent: &str) -> AppResult<()> {
    if agent == ALFRED || agent == BUILDER {
        return Err(AppError::new("Alfred et Builder n’ont pas de dossiers accordés : ils lisent déjà le poste."));
    }
    if !crate::kernel::space::valid_id(agent) {
        return Err(AppError::new("Agent inconnu."));
    }
    Ok(())
}

/// Dossiers accordés à l’agent dans l’espace ouvert, dans l’ordre des chemins.
pub fn list(state: &AppState, agent: &str) -> AppResult<Vec<GrantedFolder>> {
    let space = state.space()?.key();
    let db = lock_db(state)?;
    let mut statement = db.prepare(
        "SELECT path, label, writable, granted_at, granted_by FROM agent_folders WHERE space = ?1 AND agent = ?2 ORDER BY path",
    )?;
    let rows = statement.query_map(params![space, agent], |row| {
        Ok(GrantedFolder {
            path: row.get(0)?,
            label: row.get(1)?,
            writable: row.get::<_, i64>(2)? != 0,
            granted_at: row.get(3)?,
            granted_by: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Dossiers de la clôture de l’agent (`agent_skill_fence`) : ceux qui existent encore. Un dossier absent (disque
/// débranché) n’est pas donné au harnais : `--add-dir` refuserait de lancer la session. Un partage muet non plus : la
/// session s’ouvre sans lui, et le reprend au message suivant s’il finit par répondre.
pub fn fence_folders(state: &AppState, agent: &str) -> Vec<AgentFolder> {
    let folders = list(state, agent).unwrap_or_default();
    let paths: Vec<&Path> = folders.iter().map(|folder| Path::new(&folder.path)).collect();
    let (events, told) = (state.events.clone(), agent.to_string());
    let found = reach::opened(&paths, agent, move || {
        let payload = json!({ "agent": told, "folders": true, "harness": true });
        let _ = events.send(crate::kernel::events::AppEvent { name: crate::agents::agent_roster::CHANGED.to_string(), payload });
    });
    folders
        .into_iter()
        .zip(found)
        .filter(|(_, answer)| answer.is_dir())
        .map(|(folder, _)| AgentFolder { path: PathBuf::from(folder.path), writable: folder.writable })
        .collect()
}

/// Vérifie qu’un dossier peut être accordé à un agent ; rend son chemin résolu, tel que le poste l’écrit. Un partage qui
/// ne répond pas, ou un dossier que le système ferme, est gardé tel que l’utilisateur l’a donné : la fiche le dit, et il sert
/// dès qu’il s’ouvre.
pub fn grantable(state: &AppState, path: &str) -> AppResult<PathBuf> {
    let path = Path::new(path.trim());
    if !path.is_absolute() {
        return Err(AppError::new(format!("Chemin absolu attendu : « {} ».", path.display())));
    }
    let canonical = match reach::answer(path, reach::SHOWN) {
        Answer::Found { real, dir: true, .. } => real,
        Answer::Found { .. } => return Err(AppError::new(format!("« {} » n’est pas un dossier.", path.display()))),
        Answer::Silent | Answer::Refused => path.to_path_buf(),
        Answer::Absent => return Err(AppError::new(format!("Le dossier « {} » n’existe pas.", path.display()))),
    };
    state.port::<dyn crate::accounts::api::Folders>().check_grantable(state, &canonical, true)?;
    Ok(crate::accounts::api::plain(&canonical))
}

/// Un dossier voulu par la fiche : chemin et niveau, lecture et écriture sans précision (AP-119).
#[derive(Debug, Clone, Deserialize)]
pub struct Wanted {
    pub path: String,
    #[serde(default = "yes")]
    pub writable: bool,
}

fn yes() -> bool {
    true
}

/// Vérifie une liste de dossiers avant d’écrire quoi que ce soit (fiche enregistrée d’un coup) : chemins résolus, sans
/// doublon (un dossier donné deux fois l’est en écriture si l’une des deux le permet). Un dossier déjà sur la fiche
/// d’`agent` y reste sans être relu : débranché, il ne fait pas refuser les autres.
pub fn checked_all(state: &AppState, agent: Option<&str>, wanted: &[Wanted]) -> AppResult<Vec<(PathBuf, bool)>> {
    if wanted.len() > MAX_FOLDERS {
        return Err(AppError::new(format!("{MAX_FOLDERS} dossiers au plus par agent.")));
    }
    let known = agent.map(|agent| list(state, agent)).transpose()?.unwrap_or_default();
    let mut checked: Vec<(PathBuf, bool)> = Vec::new();
    for item in wanted {
        let path = match known.iter().find(|folder| folder.path == item.path) {
            Some(folder) => PathBuf::from(&folder.path),
            None => grantable(state, &item.path)?,
        };
        match checked.iter_mut().find(|(known, _)| *known == path) {
            Some((_, writable)) => *writable |= item.writable,
            None => checked.push((path, item.writable)),
        }
    }
    Ok(checked)
}

/// Retient les chemins donnés d’une liste vérifiée par `checked_all`.
pub fn remember_all(state: &AppState, agent: &str, wanted: &[Wanted]) -> AppResult<()> {
    let known = list(state, agent)?;
    for item in wanted.iter().filter(|item| !known.iter().any(|folder| folder.path == item.path)) {
        if let Answer::Found { real, .. } = reach::answer(Path::new(item.path.trim()), reach::SHOWN) {
            remember_given(state, agent, &item.path, &crate::accounts::api::plain(&real))?;
        }
    }
    Ok(())
}

/// Un dossier dit par Alfred ou Builder (`propose_agent`) : ajouté, changé de niveau, ou retiré (`remove`).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Told {
    Path(String),
    Folder {
        path: String,
        #[serde(default = "yes")]
        writable: bool,
        #[serde(default)]
        remove: bool,
    },
}

/// Changements demandés par `propose_agent`, vérifiés, prêts à être gardés par `apply`.
pub struct Changes {
    wanted: Vec<Wanted>,
    folders: Vec<(PathBuf, bool)>,
    /// Ce qui change, pour le Journal ; vide : la fiche a déjà ces dossiers.
    pub lines: Vec<String>,
}

/// Vérifie les `folders` de `propose_agent`. Les dossiers que l’appel ne nomme pas restent sur la fiche.
pub fn told(state: &AppState, agent: &str, args: &Value) -> AppResult<Option<Changes>> {
    let Some(told) = opt_arg::<Vec<Told>>(args, "folders")? else { return Ok(None) };
    let known = list(state, agent)?;
    let mut wanted: Vec<Wanted> = known.iter().map(|folder| Wanted { path: folder.path.clone(), writable: folder.writable }).collect();
    for item in told {
        let (path, writable, remove) = match item {
            Told::Path(path) => (path, true, false),
            Told::Folder { path, writable, remove } => (path, writable, remove),
        };
        // Un lien et son dossier sont le même : le vrai chemin les reconnaît.
        let real = match reach::answer(Path::new(path.trim()), reach::SHOWN) {
            Answer::Found { real, .. } => crate::accounts::api::plain(&real).to_string_lossy().to_string(),
            _ => path.trim().to_string(),
        };
        let place = wanted.iter().position(|folder| folder.path == path || folder.path == real);
        match (place, remove) {
            (Some(place), true) => drop(wanted.remove(place)),
            (Some(place), false) => wanted[place].writable = writable,
            (None, true) => {}
            (None, false) => wanted.push(Wanted { path, writable }),
        }
    }
    let folders = checked_all(state, Some(agent), &wanted)?;
    let shown = |path: &str, writable: bool| {
        let level = if writable { crate::kernel::i18n::fr("lecture et écriture") } else { crate::kernel::i18n::fr("lecture seule") };
        format!("{path} ({level})")
    };
    let given: Vec<String> = folders
        .iter()
        .filter(|(path, writable)| !known.iter().any(|folder| Path::new(&folder.path) == path && folder.writable == *writable))
        .map(|(path, writable)| shown(&path.to_string_lossy(), *writable))
        .collect();
    let removed: Vec<String> =
        known.iter().filter(|folder| !folders.iter().any(|(path, _)| path == Path::new(&folder.path))).map(|folder| folder.path.clone()).collect();
    let mut lines = Vec::new();
    if !given.is_empty() {
        lines.push(crate::kernel::i18n::fr(format!("Dossiers donnés : {}", given.join(", "))));
    }
    if !removed.is_empty() {
        lines.push(crate::kernel::i18n::fr(format!("Dossiers en moins : {}", removed.join(", "))));
    }
    Ok(Some(Changes { wanted, folders, lines }))
}

/// Garde les changements vérifiés par `told`.
pub fn apply(state: &AppState, agent: &str, changes: &Changes) -> AppResult<()> {
    if !changes.lines.is_empty() {
        remember_all(state, agent, &changes.wanted)?;
        replace(state, agent, &changes.folders)?;
    }
    Ok(())
}

fn label_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string())
}

/// Remplace les dossiers de l’agent par `folders` (déjà vérifiés par `checked_all`). Un dossier gardé garde sa date
/// et son origine.
pub fn replace(state: &AppState, agent: &str, folders: &[(PathBuf, bool)]) -> AppResult<Vec<GrantedFolder>> {
    checked_agent(agent)?;
    let before = crate::agents::agent_roster::undo::snapshot(state, agent)?;
    let previous = list(state, agent)?;
    let space = state.space()?.key();
    {
        let mut db = lock_db(state)?;
        let transaction = db.transaction()?;
        transaction.execute("DELETE FROM agent_folders WHERE space = ?1 AND agent = ?2", params![space, agent])?;
        for (path, writable) in folders {
            let text = path.to_string_lossy().to_string();
            let kept = previous.iter().find(|folder| folder.path == text);
            transaction.execute(
                "INSERT INTO agent_folders (space, agent, path, label, writable, granted_at, granted_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    space,
                    agent,
                    text,
                    label_of(path),
                    *writable as i64,
                    kept.map(|folder| folder.granted_at.clone()).unwrap_or_else(crate::kernel::app_db::now),
                    kept.map(|folder| folder.granted_by.clone()).unwrap_or_else(|| "user".into()),
                ],
            )?;
        }
        transaction.commit()?;
    }
    crate::agents::agent_roster::undo::record(state, agent, before)?;
    let current = list(state, agent)?;
    let levels = |folders: &[GrantedFolder]| folders.iter().map(|folder| (folder.path.clone(), folder.writable)).collect::<Vec<_>>();
    // `harness` : la session ouverte reprend avec ces dossiers au message suivant (`agent/store.ts`).
    state.emit(crate::agents::agent_roster::CHANGED, json!({ "agent": agent, "folders": true, "harness": levels(&previous) != levels(&current) }));
    Ok(current)
}

/// Ajoute un dossier à l’agent (ou relève son niveau) : accord donné à une demande de l’agent.
pub fn grant(state: &AppState, agent: &str, path: &str, writable: bool, by: &str) -> AppResult<GrantedFolder> {
    checked_agent(agent)?;
    let before = crate::agents::agent_roster::undo::snapshot(state, agent)?;
    let given = path;
    let path = grantable(state, given)?;
    remember_given(state, agent, given, &path)?;
    let text = path.to_string_lossy().to_string();
    let mut current = list(state, agent)?;
    if let Some(found) = current.iter_mut().find(|folder| folder.path == text) {
        if found.writable || !writable {
            return Ok(found.clone());
        }
        found.writable = true;
    } else {
        if current.len() >= MAX_FOLDERS {
            return Err(AppError::new(format!("{MAX_FOLDERS} dossiers au plus par agent.")));
        }
        current.push(GrantedFolder {
            path: text.clone(),
            label: label_of(&path),
            writable,
            granted_at: crate::kernel::app_db::now(),
            granted_by: by.into(),
        });
    }
    let space = state.space()?.key();
    {
        let db = lock_db(state)?;
        for folder in current.iter().filter(|folder| folder.path == text) {
            db.execute(
                "INSERT INTO agent_folders (space, agent, path, label, writable, granted_at, granted_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (space, agent, path) DO UPDATE SET writable = excluded.writable",
                params![space, agent, folder.path, folder.label, folder.writable as i64, folder.granted_at, folder.granted_by],
            )?;
        }
    }
    crate::agents::agent_roster::undo::record(state, agent, before)?;
    state.emit(crate::agents::agent_roster::CHANGED, json!({ "agent": agent, "folders": true, "harness": true }));
    current.into_iter().find(|folder| folder.path == text).ok_or_else(|| AppError::new("Le dossier n’a pas pu être accordé."))
}

/// Oublie les dossiers d’une fiche supprimée : une fiche créée ensuite sous le même identifiant n’en hérite pas.
pub fn forget_agent(state: &AppState, agent: &str) -> AppResult<()> {
    let space = state.space()?.key();
    let db = lock_db(state)?;
    db.execute("DELETE FROM agent_folders WHERE space = ?1 AND agent = ?2", params![space, agent])?;
    db.execute("DELETE FROM agent_folder_links WHERE space = ?1 AND agent = ?2", params![space, agent])?;
    Ok(())
}

/// Les dossiers accordés, en une phrase pour l’agent ; `None` : aucun.
pub fn granted_line(folders: &[AgentFolder]) -> Option<String> {
    let shown: Vec<String> = folders
        .iter()
        .map(|folder| {
            let level = if folder.writable { "lecture et écriture" } else { "lecture seule" };
            format!("{} ({level})", folder.path.display())
        })
        .collect();
    (!shown.is_empty()).then(|| format!("Dossiers de l’ordinateur accordés sur ta fiche : {}.", shown.join(", ")))
}

/// Lignes des consignes de l’agent : ses dossiers, et comment en demander un autre.
pub fn instruction_lines(state: &AppState, agent: &str) -> Vec<String> {
    let mut lines: Vec<String> = granted_line(&fence_folders(state, agent)).into_iter().collect();
    lines.push("Si ton harnais te refuse un dossier de l’ordinateur, demande-le : `alfred request_folder --path <chemin absolu> --reason \"…\"` (`--write false` pour le lire seulement). L’accord l’ajoute à ta fiche.".into());
    lines
}

// ---------------------------------------------------------------------------------------------------------------
// Demande d’un dossier par l’agent
// ---------------------------------------------------------------------------------------------------------------

/// Chemin court pour la carte : relatif au dossier personnel (« Documents/Factures »), sinon entier.
fn short_path(path: &Path) -> String {
    let home = crate::kernel::layout::home_dir().and_then(|home| home.canonicalize().ok());
    match home.as_ref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(relative) if !relative.as_os_str().is_empty() => relative.to_string_lossy().replace('\\', "/"),
        _ => path.to_string_lossy().to_string(),
    }
}

/// `request_folder` : l’agent demande un dossier ; une carte d’accord le dit dans sa conversation et dans la pastille.
/// L’accord l’ajoute à sa fiche (lecture et écriture, sauf `write: false`).
async fn request_folder(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let agent = crate::agents::agent_roster::agent_of(state, conversation);
    if agent == ALFRED || agent == BUILDER {
        return Ok(json!({ "already": true, "next": "Tu n’as pas de fiche, donc pas de dossier à demander : lis ce dossier, ton harnais décide." }));
    }
    checked_agent(&agent)?;
    let found = crate::agents::agent_roster::usable(state, &agent)?;
    let wanted: String = arg(args, "path")?;
    let asked = opt_arg::<bool>(args, "write")?;
    let write = asked.unwrap_or(true);
    let reason = opt_arg::<String>(args, "reason")?.map(|reason| reason.trim().to_string()).unwrap_or_default();
    if reason.chars().count() > MAX_REASON {
        return Err(AppError::new("La raison d’une demande de dossier compte 200 caractères au plus."));
    }
    // Disque, peut-être un partage lent : le fil d’exécution est cédé aux autres tâches.
    // L’espace est à lui, et un dossier rangé dans un dossier de sa fiche est déjà accordé : pas de carte.
    let already = "Ce dossier t’est déjà accordé : sers-t’en.";
    let inside = |dir: &Path| {
        let found = reach::answer(Path::new(wanted.trim()), reach::SHOWN);
        matches!(found, Answer::Found { real, .. } if dir.canonicalize().is_ok_and(|dir| real.starts_with(dir)))
    };
    if crate::kernel::blocking::run(|| state.space().is_ok_and(|space| inside(&space.root))) {
        return Ok(json!({ "already": true, "next": already }));
    }
    let path = crate::kernel::blocking::run(|| grantable(state, &wanted))?;
    let text = path.to_string_lossy().to_string();
    let closest = list(state, &agent)?.into_iter().filter(|folder| path.starts_with(&folder.path)).max_by_key(|folder| folder.path.len());
    // Sans précision, un dossier que l’utilisateur a mis en lecture seule le reste : l’écriture se demande.
    if let Some(known) = closest.filter(|folder| folder.writable || asked != Some(true)) {
        let next = if known.writable { already } else { "Ce dossier t’est déjà accordé en lecture seule : ajoute `--write true` pour demander à y écrire." };
        return Ok(json!({ "folder": known, "already": true, "next": next }));
    }
    let shown = short_path(&path);
    let title = if write {
        crate::kernel::i18n::tr(&format!("J’ai besoin de lire et d’écrire dans {shown}. J’y accède ?"))
    } else {
        crate::kernel::i18n::tr(&format!("J’ai besoin de lire {shown}. J’y accède ?"))
    };
    let mut detail = crate::kernel::i18n::tr(&format!("{} demande ce dossier : {}", found.definition.name, path.display()));
    if !reason.is_empty() {
        detail.push_str(&format!("\n{reason}"));
    }
    match crate::agents::consents::ask(state, conversation, &title, &detail).await.as_deref() {
        Some("once") => {
            let granted = grant(state, &agent, &wanted, write, "request")?;
            crate::agents::consents::record(state, conversation, "request_folder", &format!("Dossier accordé par l’utilisateur : {text}"));
            Ok(json!({
                "folder": granted,
                "next": "Dossier accordé. Les outils d’Alfred le lisent dès maintenant ; ton harnais le reçoit au plus tard au prochain message, dans la même conversation.",
            }))
        }
        Some(_) => Err(AppError::new("L’utilisateur a refusé ce dossier : dis-le si ta tâche en dépend.")),
        None => Err(AppError::new("Pas de réponse à la demande de dossier : rien n’est accordé. Le dire à l’utilisateur.")),
    }
}

/// Outils des dossiers : `request_folder`.
pub fn tools() -> Vec<Value> {
    vec![json!({
        "name": "request_folder",
        "group": "agents",
        "description": "Demande à l’utilisateur un dossier de l’ordinateur que ton harnais te refuse (chemin absolu). Une carte d’accord s’affiche dans la conversation et dans la pastille ; l’accord l’ajoute à ta fiche, en lecture et écriture (`write: false` pour le lire seulement).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Chemin absolu du dossier." },
                "reason": { "type": "string", "description": "Pourquoi, en une phrase (200 caractères au plus)." },
                "write": { "type": "boolean", "description": "`false` : lecture seule. Absent : lecture et écriture." },
            },
            "required": ["path"],
        },
    })]
}

/// Appel de `request_folder` ; `None` si ce n’est pas lui.
pub async fn call(state: &AppState, conversation: &str, name: &str, args: &Value) -> Option<AppResult<Value>> {
    (name == "request_folder").then_some(())?;
    Some(request_folder(state, conversation, args).await)
}

// ---------------------------------------------------------------------------------------------------------------
// Commandes de la coquille
// ---------------------------------------------------------------------------------------------------------------

const COMMANDS: [&str; 3] = ["roster.folders.check", "roster.folders.list", "roster.folders.set"];

/// Ce qui gêne un dossier de la fiche, par chemin : `missing` (débranché, déplacé, supprimé, ou sur un partage qui ne répond
/// pas), `refused` (le système en ferme la lecture), `unwritable` (donné en écriture, le système ne permet que la lecture).
/// Cherchés ensemble : un partage muet ne retient pas les autres.
fn check(state: &AppState, agent: &str) -> AppResult<Value> {
    let folders = list(state, agent)?;
    let paths: Vec<&Path> = folders.iter().map(|folder| Path::new(&folder.path)).collect();
    let trouble = |folder: &GrantedFolder, answer: &Answer| match answer {
        Answer::Absent | Answer::Silent | Answer::Found { dir: false, .. } => Some("missing"),
        Answer::Refused | Answer::Found { read: false, .. } => Some("refused"),
        Answer::Found { write: false, .. } if folder.writable => Some("unwritable"),
        Answer::Found { .. } => None,
    };
    let found = reach::answers(&paths, reach::SHOWN);
    let troubles = folders.iter().zip(&found).filter_map(|(folder, answer)| Some((folder.path.clone(), json!(trouble(folder, answer)?))));
    Ok(Value::Object(troubles.collect()))
}

/// Disque et base : hors des fils d’exécution. Une lecture isolée des autres (`roster.list`) : un dossier sur un partage
/// qui ne répond pas ne retient que la rubrique Dossiers.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let (worker, command, args) = (state.clone(), command.to_string(), args.clone());
    Some(crate::accounts::api::blocking(move || run(&worker, &command, &args)).await)
}

fn run(state: &AppState, command: &str, args: &Value) -> AppResult<Value> {
    let agent: String = arg(args, "agent")?;
    checked_agent(&agent)?;
    match command {
        "roster.folders.list" => Ok(json!(list(state, &agent)?)),
        "roster.folders.check" => check(state, &agent),
        _ => {
            let wanted: Vec<Wanted> = arg(args, "folders")?;
            if crate::agents::agent_roster::find(state, &agent)?.is_none() {
                return Err(AppError::new(format!("L’agent « {agent} » n’existe pas : `alfred agents` les liste.")));
            }
            let checked = checked_all(state, Some(&agent), &wanted)?;
            remember_all(state, &agent, &wanted)?;
            Ok(json!(replace(state, &agent, &checked)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::clients::testing::test_state;

    fn veille(state: &AppState) -> String {
        let saved = crate::agents::agent_roster::save_by_user(
            state,
            &json!({ "name": "Veille", "mission": "Suit les relances clients.", "capabilities": ["documents", "vision", "meetings"] }),
        )
        .unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        crate::agents::agent_roster::bind(state, "c-veille", &id).unwrap();
        id
    }

    fn answer(conversation: &'static str, value: Option<&'static str>) {
        let mut answers = crate::skills::code_mode::TEST_ANSWERS.lock().unwrap();
        answers.retain(|(asked, _)| *asked != conversation);
        if let Some(value) = value {
            answers.push((conversation, value));
        }
    }

    /// Ce qui ne s’accorde pas est refusé avec sa raison : chemin relatif, absent, fichier, dossier personnel,
    /// données d’Alfred. Alfred et Builder n’ont pas de dossiers.
    #[test]
    fn a_folder_that_cannot_be_granted_is_refused_with_its_reason() {
        let (state, dir) = test_state();
        let id = veille(&state);
        let file = dir.path().join("note.txt");
        std::fs::write(&file, "x").unwrap();
        let refused = |path: &str| grantable(&state, path).unwrap_err().message;
        assert!(refused("Documents").contains("Chemin absolu attendu"));
        assert!(refused(&dir.path().join("absent").to_string_lossy()).contains("n’existe pas"));
        assert!(refused(&file.to_string_lossy()).contains("n’est pas un dossier"));
        assert!(refused(&state.data_dir.to_string_lossy()).contains("données d’Alfred"));
        if let Some(home) = crate::kernel::layout::home_dir() {
            assert!(refused(&home.to_string_lossy()).contains("dossier personnel"));
        }
        assert!(replace(&state, ALFRED, &[]).is_err() && replace(&state, BUILDER, &[]).is_err());
        // Une fiche enregistrée avec un dossier refusé n’écrit rien : ni la fiche modifiée, ni les dossiers.
        let saved = crate::agents::agent_roster::save_by_user(
            &state,
            &json!({ "id": id, "existing": true, "name": "Veille 2", "mission": "Suit les relances.", "folders": [{ "path": "relatif" }] }),
        );
        assert!(saved.is_err());
        assert_eq!(crate::agents::agent_roster::find(&state, &id).unwrap().unwrap().definition.name, "Veille");
        assert!(list(&state, &id).unwrap().is_empty());
    }

    /// `request_folder` : sans réponse ou refusé, rien n’est accordé ; accepté, le dossier entre dans la fiche en
    /// lecture seule si l’agent ne demande que cela, sinon en écriture. Un dossier déjà accordé ne redemande pas.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_asks_for_a_folder_and_the_agreement_adds_it() {
        let (state, dir) = test_state();
        let id = veille(&state);
        let factures = dir.path().join("Factures");
        std::fs::create_dir_all(&factures).unwrap();
        let ask = |write: bool| {
            let (state, path) = (state.clone(), factures.to_string_lossy().to_string());
            async move { request_folder(&state, "c-veille", &json!({ "path": path, "reason": "Relire les devis.", "write": write })).await }
        };
        answer("c-veille", None);
        assert!(ask(false).await.unwrap_err().message.contains("Pas de réponse"));
        answer("c-veille", Some("deny"));
        assert!(ask(false).await.unwrap_err().message.contains("a refusé"));
        assert!(list(&state, &id).unwrap().is_empty());
        answer("c-veille", Some("once"));
        let granted = ask(false).await.unwrap();
        assert_eq!(granted["folder"]["writable"], false);
        assert_eq!(granted["folder"]["grantedBy"], "request");
        answer("c-veille", None);
        assert_eq!(ask(false).await.unwrap()["already"], true, "déjà accordé : pas de seconde carte");
        let unsaid = request_folder(&state, "c-veille", &json!({ "path": factures })).await.unwrap();
        assert_eq!((&unsaid["already"], &unsaid["folder"]["writable"]), (&json!(true), &json!(false)), "la lecture seule choisie reste");
        answer("c-veille", Some("once"));
        assert_eq!(ask(true).await.unwrap()["folder"]["writable"], true);
        assert_eq!(list(&state, &id).unwrap().len(), 1);
        let notes = dir.path().join("Notes");
        std::fs::create_dir_all(&notes).unwrap();
        let unsaid = request_folder(&state, "c-veille", &json!({ "path": notes })).await.unwrap();
        assert_eq!(unsaid["folder"]["writable"], true, "sans précision : lecture et écriture");
        answer("c-veille", None);
        // Un sous-dossier et l’espace sont déjà à lui : pas de carte, même pour y écrire.
        std::fs::create_dir_all(factures.join("2026")).unwrap();
        for inside in [factures.join("2026"), state.space().unwrap().root.join("agents")] {
            let answered = request_folder(&state, "c-veille", &json!({ "path": inside, "write": true })).await.unwrap();
            assert_eq!(answered["already"], true, "{} : {answered}", inside.display());
        }
        // Un dossier non accordable : le message dit pourquoi, sans carte.
        let reserved = request_folder(&state, "c-veille", &json!({ "path": state.data_dir })).await.unwrap_err();
        assert!(reserved.message.contains("données d’Alfred"), "{}", reserved.message);
        // Alfred n’a pas de fiche : rien à demander, et aucun refus.
        assert_eq!(tools()[0]["name"], "request_folder");
        assert_eq!(request_folder(&state, "c-alfred", &json!({ "path": factures })).await.unwrap()["already"], true);
    }

    /// Tout dossier donné est dans la liste, d’où qu’il vienne, en lecture et écriture si rien n’est précisé : par Alfred
    /// à la création de l’agent, rangé dans l’espace, à côté d’un dossier débranché.
    #[test]
    fn every_given_folder_is_in_the_list_and_writable() {
        let (state, dir) = test_state();
        // Enregistré, un chemin de Windows perd son préfixe `\\?\`.
        let root = crate::accounts::api::plain(&dir.path().canonicalize().unwrap());
        let space = crate::accounts::api::plain(&state.space().unwrap().root.canonicalize().unwrap());
        for folder in [root.join("Factures"), root.join("Disque"), root.join("Notes"), space.join("dossiers/compta")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let given = |agent: &str| list(&state, agent).unwrap().into_iter().map(|folder| (PathBuf::from(folder.path), folder.writable)).collect::<Vec<_>>();
        let mut problems = Vec::new();

        let card = json!({ "name": "Compta", "mission": "Range.", "instructions": "Range.", "skills": [], "folders": [{ "path": root.join("Factures") }] });
        crate::agents::agent_roster::propose(&state, "c-alfred", &card).unwrap();
        if given("compta") != [(root.join("Factures"), true)] {
            problems.push(format!("créé par Alfred : {:?}", given("compta")));
        }

        let id = veille(&state);
        let set = |folders: Value| run(&state, "roster.folders.set", &json!({ "agent": id, "folders": folders }));
        if let Err(error) = set(json!([{ "path": space.join("dossiers/compta") }])) {
            problems.push(format!("dans l’espace : {}", error.message));
        }

        set(json!([{ "path": root.join("Disque") }])).unwrap();
        if given(&id) != [(root.join("Disque"), true)] {
            problems.push(format!("sans niveau : {:?}", given(&id)));
        }
        std::fs::remove_dir(root.join("Disque")).unwrap();
        if let Err(error) = set(json!([{ "path": root.join("Disque"), "writable": true }, { "path": root.join("Notes"), "writable": true }])) {
            problems.push(format!("à côté d’un dossier débranché : {}", error.message));
        }
        assert!(problems.is_empty(), "\n{}", problems.join("\n"));

        // Alfred ajoute, change le niveau, retire : ce qu’il ne nomme pas reste, et la fiche seule ne touche à rien.
        std::fs::create_dir_all(root.join("Plans")).unwrap();
        let extend = |folders: Value| {
            let mut card = json!({ "id": "compta", "name": "Compta", "mission": "Range." });
            card["folders"] = folders;
            crate::agents::agent_roster::propose(&state, "c-alfred", &card).unwrap()["status"].clone()
        };
        assert_eq!(extend(json!([{ "path": root.join("Plans"), "writable": false }])), "active");
        assert_eq!(given("compta"), [(root.join("Factures"), true), (root.join("Plans"), false)]);
        assert_eq!(extend(json!([root.join("Plans")])), "active");
        assert_eq!(given("compta"), [(root.join("Factures"), true), (root.join("Plans"), true)]);
        assert_eq!(extend(Value::Null), "unchanged");
        assert_eq!(extend(json!([{ "path": root.join("Factures"), "remove": true }])), "active");
        assert_eq!(given("compta"), [(root.join("Plans"), true)]);
        // Un agent ne se donne pas un dossier lui-même : la carte de `request_folder` reste à l’utilisateur.
        let card = json!({ "id": id, "name": "Veille", "mission": "Suit tout.", "folders": [root.join("Factures")] });
        let answered = crate::agents::agent_roster::propose(&state, "c-veille", &card).unwrap();
        assert!(answered["hint"].as_str().unwrap().contains("request_folder"), "{answered}");
        assert_eq!(given(&id).len(), 2);
    }

    /// Un dossier débranché est dit introuvable ; les autres non.
    #[test]
    fn a_missing_folder_is_told() {
        let (state, dir) = test_state();
        let id = veille(&state);
        let root = dir.path().canonicalize().unwrap();
        for name in ["Disque", "Notes"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        replace(&state, &id, &[(root.join("Disque"), true), (root.join("Notes"), true)]).unwrap();
        std::fs::remove_dir(root.join("Disque")).unwrap();
        assert_eq!(check(&state, &id).unwrap(), json!({ root.join("Disque").to_string_lossy(): "missing" }));
        assert_eq!(list(&state, &id).unwrap().len(), 2, "il reste dans la liste");
    }

    /// Un dossier d’un autre utilisateur se donne : la session le reçoit, et la ligne dit ce que le système refuse. Un dossier
    /// fermé se donne aussi, même quand le système refuse de dire ce qu’il est.
    #[cfg(unix)]
    #[test]
    fn the_system_decides_for_a_folder_of_another_user() {
        use std::os::unix::fs::PermissionsExt;
        // L’administrateur ouvre tout : rien à essayer sous son compte.
        if unsafe { libc::getuid() } == 0 {
            return;
        }
        let (state, dir) = test_state();
        let id = veille(&state);
        let root = dir.path().canonicalize().unwrap();
        for name in ["Ferme/Dedans", "Notes"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        let mode = |mode: u32| std::fs::set_permissions(root.join("Ferme"), std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o000);
        // `/usr/share` est à l’administrateur : lisible par tous, écrit par lui seul.
        let given = json!([
            { "path": "/usr/share" }, { "path": root.join("Ferme") }, { "path": root.join("Ferme/Dedans") }, { "path": root.join("Notes") }
        ]);
        let saved = run(&state, "roster.folders.set", &json!({ "agent": id, "folders": given }));
        let checked = check(&state, &id);
        let fence = fence_folders(&state, &id);
        let read_only = replace(&state, &id, &[("/usr/share".into(), false)]).and_then(|_| check(&state, &id));
        // Rendu avant toute vérification : le dossier temporaire doit pouvoir s’effacer.
        mode(0o700);
        assert_eq!(saved.unwrap().as_array().unwrap().len(), 4);
        let shown = |name: &str| root.join(name).to_string_lossy().to_string();
        assert_eq!(checked.unwrap(), json!({ "/usr/share": "unwritable", shown("Ferme"): "refused", shown("Ferme/Dedans"): "refused" }));
        assert!(fence.contains(&AgentFolder { path: "/usr/share".into(), writable: true }), "{fence:?}");
        assert_eq!(read_only.unwrap(), json!({}), "en lecture seule, rien ne lui manque");
    }

    /// Un partage qui ne répond jamais se donne quand même : la fiche s’enregistre, la ligne le dit introuvable, le dossier
    /// d’à côté reste donné, et la session s’ouvre sans attendre.
    #[test]
    fn a_silent_share_holds_neither_the_card_nor_the_session() {
        let (state, dir) = test_state();
        let id = veille(&state);
        let root = dir.path().canonicalize().unwrap();
        let share = root.join("Partage");
        for name in ["Partage/Factures", "Notes"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        reach::testing::slow(&share, std::time::Duration::from_secs(60));
        let within = |seconds: f32, what: &str, start: std::time::Instant| {
            assert!(start.elapsed().as_secs_f32() < seconds, "{what} : {:?}", start.elapsed());
        };
        let start = std::time::Instant::now();
        let given = json!({ "agent": id, "folders": [{ "path": share.join("Factures") }, { "path": root.join("Notes") }] });
        let saved = run(&state, "roster.folders.set", &given).unwrap();
        within(5.0, "enregistrement", start);
        assert_eq!(saved.as_array().unwrap().len(), 2);
        assert_eq!(saved[1]["writable"], true);

        let start = std::time::Instant::now();
        assert_eq!(list(&state, &id).unwrap().len(), 2);
        within(0.5, "liste de la fiche", start);

        // Une recherche neuve : l’ouverture paie l’attente entière, une seule fois.
        let other = share.join("Contrats");
        replace(&state, &id, &[(other.clone(), true), (root.join("Notes"), true)]).unwrap();
        let start = std::time::Instant::now();
        let fence = crate::agents::agent_skill_fence::skill_fence_of(&state, &id).unwrap();
        assert_eq!(fence.folders, [AgentFolder { path: root.join("Notes"), writable: true }]);
        assert!(instruction_lines(&state, &id)[0].contains("Notes") && as_given(&state, &id).is_empty());
        within(2.5, "ouverture de la session", start);
        assert_eq!(run(&state, "roster.folders.check", &json!({ "agent": id })).unwrap(), json!({ other.to_string_lossy(): "missing" }));
    }

    /// Un partage lent manque l’ouverture ; quand il répond, la session est reprise avec lui au message suivant.
    #[test]
    fn a_slow_share_comes_back_by_itself() {
        let (state, dir) = test_state();
        let id = veille(&state);
        let share = dir.path().canonicalize().unwrap().join("Partage");
        std::fs::create_dir_all(&share).unwrap();
        replace(&state, &id, &[(share.clone(), true)]).unwrap();
        reach::testing::slow(&share, std::time::Duration::from_millis(1800));
        let mut events = state.events.subscribe();
        assert!(fence_folders(&state, &id).is_empty());
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let told = loop {
            if let Ok(event) = events.try_recv() {
                break event;
            }
            assert!(std::time::Instant::now() < limit, "rien n’est annoncé");
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!((told.name.as_str(), &told.payload), (crate::agents::agent_roster::CHANGED, &json!({ "agent": id, "folders": true, "harness": true })));
        assert_eq!(fence_folders(&state, &id), [AgentFolder { path: share, writable: true }]);
    }

    /// Un dossier donné par un lien garde les deux chemins, et la session n’est reprise que si un niveau change.
    #[cfg(unix)]
    #[test]
    fn a_folder_given_by_a_link_keeps_both_paths() {
        let (state, dir) = test_state();
        let id = veille(&state);
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("Rapports")).unwrap();
        std::os::unix::fs::symlink(root.join("Rapports"), root.join("Lien")).unwrap();
        let mut events = state.events.subscribe();
        let mut set = |path: PathBuf, writable: bool| {
            run(&state, "roster.folders.set", &json!({ "agent": id, "folders": [{ "path": path, "writable": writable }] })).unwrap();
            events.try_recv().unwrap().payload["harness"].clone()
        };
        assert_eq!(set(root.join("Lien"), true), true);
        // La fiche renvoie le vrai chemin à l’enregistrement suivant : le lien reste connu.
        assert_eq!(set(root.join("Rapports"), true), false, "rien n’a changé");
        assert_eq!(as_given(&state, &id), [AgentFolder { path: root.join("Lien"), writable: true }]);
        assert_eq!(set(root.join("Rapports"), false), true);
        assert!(!as_given(&state, &id)[0].writable);
        // Le lien mène ailleurs : il n’ouvre plus rien.
        std::fs::remove_file(root.join("Lien")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("Lien")).unwrap();
        assert!(as_given(&state, &id).is_empty());
    }

    /// `read_document` lit tout chemin pour tout agent (AP-101) : ce qu’il atteint, le mode de son harnais le décide.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_core_tools_of_an_agent_read_any_path() {
        let (state, dir) = test_state();
        veille(&state);
        let secret = dir.path().join("Dehors").join("secret.txt");
        std::fs::create_dir_all(secret.parent().unwrap()).unwrap();
        std::fs::write(&secret, "confidentiel").unwrap();
        let path = |path: &Path| json!({ "path": path });
        let read = crate::entry::agent_tools::run_tool(&state, "c-veille", "read_document", &path(&secret)).await;
        assert!(read.is_ok_and(|read| read["text"].as_str().unwrap_or_default().contains("confidentiel")));
    }
}
