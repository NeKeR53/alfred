//! Dossiers accordés à un agent à fiche (AP-16, `docs/agents-et-pastille.md`) : en plus de son espace, l’agent lit ou
//! écrit dans les dossiers du poste que l’utilisateur lui donne.
//!
//! - **Où** : dans la base d’Alfred (table `agent_folders`), propres au poste, comme les dossiers des modules
//!   (`folders.rs`) ; jamais dans l’espace, que l’agent pourrait écrire. Une fiche qui passe d’un poste à l’autre n’emporte
//!   pas ses dossiers.
//! - **Niveau** : lecture seule (par défaut) ou lecture et écriture, dossier par dossier.
//! - **Imposés à chaque harnais** à l’ouverture de la session (`agent_skill_fence::skill_fence` les met dans la clôture) :
//!   Claude (`--add-dir`, `Edit` refusé et `denyWrite` du bac à sable pour la lecture seule), Codex (entrées `read` et
//!   `write` du profil de permissions), OpenCode (`external_directory`, `edit` refusé, bac à sable du serveur).
//! - **Demandés par l’agent** (`request_folder`) : une carte d’accord dans la conversation, doublée dans la pastille ;
//!   l’accord ajoute le dossier à la fiche, en lecture seule sauf demande d’écriture.
//! - **Refusés** avec un message clair : la racine d’un disque, le dossier personnel entier, ce qui contient l’espace ou
//!   les données d’Alfred (`folders::refuse_reserved`), un dossier d’un autre utilisateur du poste, un dossier illisible,
//!   un lecteur réseau sous Windows (le bac à sable des agents ne l’atteint pas).
//! - **Outils du cœur confinés** : `read_document`, `document_pages`, `transcribe_audio` et `look_at_image` lisent, pour
//!   un agent à fiche, seulement son dossier de travail, l’espace, le dossier d’échange de sa conversation et ses
//!   dossiers accordés.
//!
//! Alfred et Builder n’ont pas de fiche : ni dossiers, ni confinement.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent_roster::{ALFRED, BUILDER};
use crate::agent_skill_fence::AgentFolder;
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

/// Dossiers accordés au plus à un agent.
const MAX_FOLDERS: usize = 32;
/// Raison d’une demande de dossier, au plus.
const MAX_REASON: usize = 200;
/// Outils du cœur qui lisent un fichier par son chemin : confinés pour un agent à fiche.
pub const CONFINED_TOOLS: [&str; 5] = ["read_document", "document_pages", "transcribe_audio", "look_at_image", "set_agent_icon"];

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
    /// `user` (fiche, Réglages) ou `request` (accord donné à une demande de l’agent).
    pub granted_by: String,
}

fn lock_db(state: &AppState) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
    let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_folders (
           space TEXT NOT NULL, agent TEXT NOT NULL, path TEXT NOT NULL, label TEXT NOT NULL, writable INTEGER NOT NULL,
           granted_at TEXT NOT NULL, granted_by TEXT NOT NULL, PRIMARY KEY (space, agent, path));",
    )?;
    Ok(db)
}

fn space_key(state: &AppState) -> AppResult<String> {
    Ok(state.space()?.root.to_string_lossy().to_string())
}

/// Un agent à fiche : ni Alfred, ni Builder, et un identifiant valide.
fn checked_agent(agent: &str) -> AppResult<()> {
    if agent == ALFRED || agent == BUILDER {
        return Err(AppError::new("Alfred et Builder n’ont pas de dossiers accordés : ils lisent déjà le poste."));
    }
    if !crate::space::valid_id(agent) {
        return Err(AppError::new("Agent inconnu."));
    }
    Ok(())
}

/// Dossiers accordés à l’agent dans l’espace ouvert, dans l’ordre des chemins.
pub fn list(state: &AppState, agent: &str) -> AppResult<Vec<GrantedFolder>> {
    let space = space_key(state)?;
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
/// débranché) n’est pas donné au harnais : `--add-dir` refuserait de lancer la session.
pub fn fence_folders(state: &AppState, agent: &str) -> Vec<AgentFolder> {
    list(state, agent)
        .unwrap_or_default()
        .into_iter()
        .filter(|folder| Path::new(&folder.path).is_dir())
        .map(|folder| AgentFolder { path: PathBuf::from(folder.path), writable: folder.writable })
        .collect()
}

/// Lecteur réseau sous Windows : un chemin UNC (`\\serveur\partage`) ou une lettre d’un lecteur distant. Le bac à sable
/// des agents (AppContainer, jeton restreint) ne l’atteint pas. Vérifié avant `canonicalize`, qui peut attendre un
/// partage qui ne répond pas.
#[cfg(windows)]
fn network_drive(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.starts_with(r"\\?\UNC\") || (text.starts_with(r"\\") && !text.starts_with(r"\\?\") && !text.starts_with(r"\\.\")) {
        return true;
    }
    let letter = text.trim_start_matches(r"\\?\");
    let Some(drive) = letter.get(..2).filter(|drive| drive.ends_with(':')) else { return false };
    let root: Vec<u16> = format!("{drive}\\").encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY : chaîne terminée par un zéro, lue seulement.
    let kind = unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) };
    // DRIVE_REMOTE (4) : windows-sys ne l’exporte pas dans `Storage::FileSystem`.
    kind == 4
}

#[cfg(not(windows))]
fn network_drive(_path: &Path) -> bool {
    false
}

/// Dossier appartenant à un autre utilisateur du poste (pas à celui qui lance Alfred).
#[cfg(unix)]
fn owned_by_another(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY : `getuid` ne lit rien et réussit toujours.
    metadata.uid() != unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn owned_by_another(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// Vérifie qu’un dossier peut être accordé à un agent ; rend son chemin résolu, tel que le poste l’écrit.
pub fn grantable(state: &AppState, path: &str) -> AppResult<PathBuf> {
    let path = Path::new(path.trim());
    if !path.is_absolute() {
        return Err(AppError::new(format!("Chemin absolu attendu : « {} ».", path.display())));
    }
    if network_drive(path) {
        return Err(AppError::new(format!(
            "« {} » est sur un lecteur réseau : le bac à sable des agents ne l’atteint pas. Copiez les fichiers dans un dossier de l’ordinateur.",
            path.display()
        )));
    }
    let canonical = path
        .canonicalize()
        .map_err(|_| AppError::new(format!("Le dossier « {} » n’existe pas.", path.display())))?;
    let metadata = std::fs::metadata(&canonical)?;
    if !metadata.is_dir() {
        return Err(AppError::new(format!("« {} » n’est pas un dossier.", path.display())));
    }
    crate::folders::refuse_reserved(state, &canonical, true)?;
    let shown = crate::folders::plain(&canonical);
    if owned_by_another(&metadata) {
        return Err(AppError::new(format!(
            "« {} » appartient à un autre utilisateur de l’ordinateur : Alfred ne l’accorde pas à un agent.",
            shown.display()
        )));
    }
    if let Err(error) = std::fs::read_dir(&canonical) {
        return Err(AppError::new(format!("Alfred ne peut pas lire « {} » : {error}", shown.display())));
    }
    Ok(shown)
}

/// Un dossier voulu par la fiche : chemin et niveau.
#[derive(Debug, Clone, Deserialize)]
pub struct Wanted {
    pub path: String,
    #[serde(default)]
    pub writable: bool,
}

/// Vérifie une liste de dossiers avant d’écrire quoi que ce soit (fiche enregistrée d’un coup) : chemins résolus, sans
/// doublon (un dossier donné deux fois l’est en écriture si l’une des deux le permet).
pub fn checked_all(state: &AppState, wanted: &[Wanted]) -> AppResult<Vec<(PathBuf, bool)>> {
    if wanted.len() > MAX_FOLDERS {
        return Err(AppError::new(format!("{MAX_FOLDERS} dossiers au plus par agent.")));
    }
    let mut checked: Vec<(PathBuf, bool)> = Vec::new();
    for item in wanted {
        let path = grantable(state, &item.path)?;
        match checked.iter_mut().find(|(known, _)| *known == path) {
            Some((_, writable)) => *writable |= item.writable,
            None => checked.push((path, item.writable)),
        }
    }
    Ok(checked)
}

fn label_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string())
}

/// Remplace les dossiers de l’agent par `folders` (déjà vérifiés par `checked_all`). Un dossier gardé garde sa date
/// et son origine.
pub fn replace(state: &AppState, agent: &str, folders: &[(PathBuf, bool)]) -> AppResult<Vec<GrantedFolder>> {
    checked_agent(agent)?;
    let previous = list(state, agent)?;
    let space = space_key(state)?;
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
                    kept.map(|folder| folder.granted_at.clone()).unwrap_or_else(crate::app_db::now),
                    kept.map(|folder| folder.granted_by.clone()).unwrap_or_else(|| "user".into()),
                ],
            )?;
        }
        transaction.commit()?;
    }
    state.emit(crate::agent_roster::CHANGED, json!({ "agent": agent, "folders": true }));
    list(state, agent)
}

/// Ajoute un dossier à l’agent (ou relève son niveau) : accord donné à une demande de l’agent.
pub fn grant(state: &AppState, agent: &str, path: &str, writable: bool, by: &str) -> AppResult<GrantedFolder> {
    checked_agent(agent)?;
    let path = grantable(state, path)?;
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
            granted_at: crate::app_db::now(),
            granted_by: by.into(),
        });
    }
    let space = space_key(state)?;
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
    state.emit(crate::agent_roster::CHANGED, json!({ "agent": agent, "folders": true }));
    current.into_iter().find(|folder| folder.path == text).ok_or_else(|| AppError::new("Le dossier n’a pas pu être accordé."))
}

/// Oublie les dossiers d’une fiche supprimée : une fiche créée ensuite sous le même identifiant n’en hérite pas.
pub fn forget_agent(state: &AppState, agent: &str) -> AppResult<()> {
    let space = space_key(state)?;
    lock_db(state)?.execute("DELETE FROM agent_folders WHERE space = ?1 AND agent = ?2", params![space, agent])?;
    Ok(())
}

/// Lignes des consignes de l’agent : ses dossiers, et comment en demander un autre.
pub fn instruction_lines(state: &AppState, agent: &str) -> Vec<String> {
    let folders = fence_folders(state, agent);
    let mut lines = Vec::new();
    if !folders.is_empty() {
        let shown: Vec<String> = folders
            .iter()
            .map(|folder| {
                let level = if folder.writable { "lecture et écriture" } else { "lecture seule" };
                format!("{} ({level})", folder.path.display())
            })
            .collect();
        lines.push(format!("Dossiers de l’ordinateur accordés : {}. Hors de ton espace, tu ne lis que ceux-là.", shown.join(", ")));
    }
    lines.push("Besoin d’un autre dossier de l’ordinateur : `alfred request_folder --path <chemin absolu> --reason \"…\"` (ajoute `--write` pour y écrire) ; l’utilisateur accepte ou refuse, rien n’est lu avant.".into());
    lines
}

// ---------------------------------------------------------------------------------------------------------------
// Outils du cœur confinés
// ---------------------------------------------------------------------------------------------------------------

/// Dossiers où un agent à fiche lit par les outils du cœur : son dossier de travail, l’espace, le dossier d’échange de
/// sa conversation et ses dossiers accordés. Résolus (liens suivis).
fn readable_roots(state: &AppState, conversation: &str, agent: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(cwd) = crate::agents::session::cwd_of(state, conversation) {
        roots.push(PathBuf::from(cwd));
    }
    if let Ok(space) = state.space() {
        roots.push(space.root.clone());
    }
    if let Ok(dir) = crate::conversations::exchange_dir(state, conversation) {
        roots.push(dir);
    }
    roots.extend(fence_folders(state, agent).into_iter().map(|folder| folder.path));
    roots.into_iter().filter_map(|root| root.canonicalize().ok()).collect()
}

/// Refus d’un outil du cœur qui lirait, pour un agent à fiche, hors de ses dossiers (`CONFINED_TOOLS`). `None` : permis
/// (Alfred, Builder, autre outil, image passée en données).
pub fn confine(state: &AppState, conversation: &str, name: &str, args: &Value) -> Option<AppError> {
    if !CONFINED_TOOLS.contains(&name) {
        return None;
    }
    let agent = crate::agent_roster::agent_of(state, conversation);
    if agent == ALFRED || agent == BUILDER {
        return None;
    }
    let path = args.get("path").and_then(Value::as_str)?;
    let path = Path::new(path.trim());
    if !path.is_absolute() {
        return Some(AppError::new("Donne le chemin absolu du fichier."));
    }
    let Ok(canonical) = path.canonicalize() else {
        return Some(AppError::new(format!("Fichier introuvable : {}", path.display())));
    };
    if readable_roots(state, conversation, &agent).iter().any(|root| canonical.starts_with(root)) {
        return None;
    }
    Some(AppError::new(format!(
        "« {} » est hors de tes dossiers : tu lis ton espace et les dossiers que l’utilisateur t’a accordés. Demande ce dossier par `alfred request_folder`.",
        path.display()
    )))
}

// ---------------------------------------------------------------------------------------------------------------
// Demande d’un dossier par l’agent
// ---------------------------------------------------------------------------------------------------------------

/// Chemin court pour la carte : relatif au dossier personnel (« Documents/Factures »), sinon entier.
fn short_path(path: &Path) -> String {
    let home = crate::dispatch::home_dir().and_then(|home| home.canonicalize().ok());
    match home.as_ref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(relative) if !relative.as_os_str().is_empty() => relative.to_string_lossy().replace('\\', "/"),
        _ => path.to_string_lossy().to_string(),
    }
}

/// `request_folder` : l’agent demande un dossier ; une carte d’accord le dit dans sa conversation et dans la pastille.
/// L’accord l’ajoute à sa fiche (lecture seule, sauf `write`).
async fn request_folder(state: &AppState, conversation: &str, args: &Value) -> AppResult<Value> {
    let agent = crate::agent_roster::agent_of(state, conversation);
    checked_agent(&agent)?;
    if crate::agents::delegation::runs_for_another(state, conversation) {
        return Err(AppError::new(
            "Une tâche déléguée ne demande pas de dossier à l’utilisateur : rends `needs_information` avec le dossier voulu.",
        ));
    }
    let found = crate::agent_roster::usable(state, &agent)?;
    let wanted: String = arg(args, "path")?;
    let write = opt_arg::<bool>(args, "write")?.unwrap_or(false);
    let reason = opt_arg::<String>(args, "reason")?.map(|reason| reason.trim().to_string()).unwrap_or_default();
    if reason.chars().count() > MAX_REASON {
        return Err(AppError::new("La raison d’une demande de dossier compte 200 caractères au plus."));
    }
    // Disque, peut-être un partage lent : le fil d’exécution est cédé aux autres tâches.
    let path = crate::blocking::run(|| grantable(state, &wanted))?;
    let text = path.to_string_lossy().to_string();
    if let Some(known) = list(state, &agent)?.into_iter().find(|folder| folder.path == text && (folder.writable || !write)) {
        return Ok(json!({ "folder": known, "already": true, "next": "Ce dossier t’est déjà accordé : lis-le." }));
    }
    let shown = short_path(&path);
    let title = if write {
        crate::i18n::tr(&format!("J’ai besoin de lire et d’écrire dans {shown}. J’y accède ?"))
    } else {
        crate::i18n::tr(&format!("J’ai besoin de lire {shown}. J’y accède ?"))
    };
    let mut detail = crate::i18n::tr(&format!("{} demande ce dossier : {}", found.definition.name, path.display()));
    if !reason.is_empty() {
        detail.push_str(&format!("\n{reason}"));
    }
    match crate::consents::ask(state, conversation, &title, &detail).await.as_deref() {
        Some("once") => {
            let granted = grant(state, &agent, &text, write, "request")?;
            crate::consents::record(state, conversation, "request_folder", &format!("Dossier accordé par l’utilisateur : {text}"));
            Ok(json!({
                "folder": granted,
                "next": "Dossier accordé. Les outils d’Alfred le lisent dès maintenant ; ton harnais le reçoit à ta prochaine session (`alfred fresh_start` si tu en as besoin tout de suite).",
            }))
        }
        Some(_) => Err(AppError::new("L’utilisateur a refusé ce dossier : ne le lis pas, et dis-le si ta tâche en dépend.")),
        None => Err(AppError::new("Pas de réponse à la demande de dossier : rien n’est accordé. Le dire à l’utilisateur.")),
    }
}

/// Outils des dossiers : `request_folder`, pour un agent à fiche (pas un délégué).
pub fn tools(state: &AppState, conversation: &str) -> Vec<Value> {
    let agent = crate::agent_roster::agent_of(state, conversation);
    if agent == ALFRED || agent == BUILDER || crate::agents::delegation::runs_for_another(state, conversation) {
        return Vec::new();
    }
    vec![json!({
        "name": "request_folder",
        "group": "agents",
        "description": "Demande à l’utilisateur un dossier de l’ordinateur hors de ton espace (chemin absolu). Une carte d’accord s’affiche dans la conversation et dans la pastille ; l’accord l’ajoute à ta fiche, en lecture seule (`write: true` pour y écrire). Attends l’accord avant de lire.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Chemin absolu du dossier." },
                "reason": { "type": "string", "description": "Pourquoi, en une phrase (200 caractères au plus)." },
                "write": { "type": "boolean", "description": "Besoin d’y écrire (sinon lecture seule)." },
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

const COMMANDS: [&str; 2] = ["roster.folders.list", "roster.folders.set"];

/// Disque et base : hors des fils d’exécution. Une lecture isolée des autres (`roster.list`) : un dossier sur un partage
/// qui ne répond pas ne retient que la rubrique Dossiers.
pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if !COMMANDS.contains(&command) {
        return None;
    }
    let (worker, command, args) = (state.clone(), command.to_string(), args.clone());
    Some(crate::vault::blocking(move || run(&worker, &command, &args)).await)
}

fn run(state: &AppState, command: &str, args: &Value) -> AppResult<Value> {
    let agent: String = arg(args, "agent")?;
    checked_agent(&agent)?;
    match command {
        "roster.folders.list" => Ok(json!(list(state, &agent)?)),
        _ => {
            let wanted: Vec<Wanted> = arg(args, "folders")?;
            if crate::agent_roster::find(state, &agent)?.is_none() {
                return Err(AppError::new(format!("L’agent « {agent} » n’existe pas : `alfred agents` les liste.")));
            }
            let checked = checked_all(state, &wanted)?;
            Ok(json!(replace(state, &agent, &checked)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::testing::test_state;

    fn veille(state: &AppState) -> String {
        let saved = crate::agent_roster::save_by_user(
            state,
            &json!({ "name": "Veille", "mission": "Suit les relances clients.", "capabilities": ["documents", "vision", "meetings"] }),
        )
        .unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        crate::agent_roster::bind(state, "c-veille", &id).unwrap();
        id
    }

    fn answer(conversation: &'static str, value: Option<&'static str>) {
        let mut answers = crate::code_mode::TEST_ANSWERS.lock().unwrap();
        answers.retain(|(asked, _)| *asked != conversation);
        if let Some(value) = value {
            answers.push((conversation, value));
        }
    }

    /// Ce qui ne s’accorde pas est refusé avec sa raison : chemin relatif, absent, fichier, dossier personnel, espace,
    /// données d’Alfred, dossier d’un autre utilisateur. Alfred et Builder n’ont pas de dossiers.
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
        assert!(refused(&state.space().unwrap().root.join("agents").to_string_lossy()).contains("à un agent"));
        assert!(refused(&state.data_dir.to_string_lossy()).contains("données d’Alfred"));
        if let Some(home) = crate::dispatch::home_dir() {
            assert!(refused(&home.to_string_lossy()).contains("dossier personnel"));
        }
        #[cfg(unix)]
        if unsafe { libc::getuid() } != 0 {
            assert!(refused("/usr").contains("autre utilisateur"), "{}", refused("/usr"));
        }
        assert!(replace(&state, ALFRED, &[]).is_err() && replace(&state, BUILDER, &[]).is_err());
        // Une fiche enregistrée avec un dossier refusé n’écrit rien : ni la fiche modifiée, ni les dossiers.
        let saved = crate::agent_roster::save_by_user(
            &state,
            &json!({ "id": id, "existing": true, "name": "Veille 2", "mission": "Suit les relances.", "folders": [{ "path": "relatif" }] }),
        );
        assert!(saved.is_err());
        assert_eq!(crate::agent_roster::find(&state, &id).unwrap().unwrap().definition.name, "Veille");
        assert!(list(&state, &id).unwrap().is_empty());
    }

    /// `request_folder` : sans réponse ou refusé, rien n’est accordé ; accepté, le dossier entre dans la fiche en lecture
    /// seule ; `write` le demande en écriture. Un dossier déjà accordé ne redemande pas.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_asks_for_a_folder_and_the_agreement_adds_it_read_only() {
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
        answer("c-veille", Some("once"));
        assert_eq!(ask(true).await.unwrap()["folder"]["writable"], true);
        assert_eq!(list(&state, &id).unwrap().len(), 1);
        answer("c-veille", None);
        // Un dossier non accordable : le message dit pourquoi, sans carte.
        let reserved = request_folder(&state, "c-veille", &json!({ "path": state.data_dir })).await.unwrap_err();
        assert!(reserved.message.contains("données d’Alfred"), "{}", reserved.message);
        // Alfred n’a ni l’outil, ni de dossiers à demander.
        assert!(tools(&state, "c-alfred").is_empty());
        assert_eq!(tools(&state, "c-veille")[0]["name"], "request_folder");
        assert!(request_folder(&state, "c-alfred", &json!({ "path": factures })).await.is_err());
    }

    /// `read_document`, `transcribe_audio` et `look_at_image` : un agent à fiche lit son espace et ses dossiers
    /// accordés, rien d’autre ; Alfred lit tout chemin, comme avant.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_core_tools_of_an_agent_read_only_its_folders() {
        let (state, dir) = test_state();
        let id = veille(&state);
        let dehors = dir.path().join("Dehors");
        std::fs::create_dir_all(&dehors).unwrap();
        let secret = dehors.join("secret.txt");
        std::fs::write(&secret, "confidentiel").unwrap();
        let dans_l_espace = state.space().unwrap().root.join("note.txt");
        std::fs::write(&dans_l_espace, "note").unwrap();
        let path = |path: &Path| json!({ "path": path });
        for tool in CONFINED_TOOLS {
            let refused = confine(&state, "c-veille", tool, &path(&secret)).expect("hors des dossiers");
            assert!(refused.message.contains("hors de tes dossiers"), "{tool} : {}", refused.message);
            assert!(confine(&state, "c-veille", tool, &path(&dans_l_espace)).is_none(), "{tool} : l’espace se lit");
            assert!(confine(&state, "c-alfred", tool, &path(&secret)).is_none(), "{tool} : Alfred lit tout");
        }
        assert!(confine(&state, "c-veille", "read_document", &json!({ "path": "secret.txt" })).unwrap().message.contains("chemin absolu"));
        // Un lien dans l’espace qui mène dehors reste dehors.
        #[cfg(unix)]
        {
            let link = state.space().unwrap().root.join("lien.txt");
            std::os::unix::fs::symlink(&secret, &link).unwrap();
            assert!(confine(&state, "c-veille", "read_document", &path(&link)).is_some(), "le lien est suivi");
        }
        // Image passée en données : rien à confiner.
        assert!(confine(&state, "c-veille", "look_at_image", &json!({ "data": "aGVsbG8=" })).is_none());
        // Par l’outil lui-même : le refus passe avant la lecture.
        let through = crate::agent_tools::run_tool(&state, "c-veille", "read_document", &path(&secret)).await.unwrap_err();
        assert!(through.message.contains("hors de tes dossiers"), "{}", through.message);
        // Le dossier accordé (lecture seule suffit) se lit dès l’accord.
        replace(&state, &id, &[(dehors.canonicalize().unwrap(), false)]).unwrap();
        for tool in CONFINED_TOOLS {
            assert!(confine(&state, "c-veille", tool, &path(&secret)).is_none(), "{tool} : dossier accordé");
        }
        let read = crate::agent_tools::run_tool(&state, "c-veille", "read_document", &path(&secret)).await;
        assert!(read.is_ok_and(|read| read["text"].as_str().unwrap_or_default().contains("confidentiel")));
    }
}
