//! Les dossiers accordés à un agent à fiche, et ce qu’on en lit (`agent_folders.rs` les donne et les retire).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::agents::adapters::agent_folders_store as store;
use crate::agents::adapters::folders;
use crate::agents::adapters::programs::real;
use crate::agents::api::CHANGED;
use crate::kernel::error::AppResult;
use crate::kernel::reach::{self, Answer};
use crate::kernel::state::AppState;
use crate::kernel::Base;

/// Dossier accordé à un agent : lecture seule ou lecture-écriture. La liste vient de la fiche (AP-16, `agent_folders.rs`) ;
/// chaque harnais la traduit (Claude : `--add-dir` et refus d’`Edit` ; Codex : profil de permissions ; OpenCode :
/// `agents::opencode::enclosure::folder_rules` et le bac à sable).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct AgentFolder {
    pub path: PathBuf,
    pub writable: bool,
}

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
pub(super) fn lock_db(state: &AppState) -> AppResult<crate::kernel::held::Guard<'_, Base>> {
    let db = state.app_db()?;
    store::create_tables(&db)?;
    Ok(db)
}

/// Les dossiers de la fiche par le chemin que l’utilisateur a donné (lien, jonction, lecteur monté), tant qu’il y mène.
pub fn as_given(state: &AppState, agent: &str) -> Vec<AgentFolder> {
    let links = || -> AppResult<Vec<(String, bool)>> {
        let space = state.space()?.key();
        let db = lock_db(state)?;
        let rows = store::links(&db, &space, agent)?;
        drop(db);
        let given: Vec<&Path> = rows.iter().map(|(given, _, _)| Path::new(given)).collect();
        let found = reach::answers(&given, reach::OPENED);
        let leads = |answer: &Answer, path: &str| matches!(answer, Answer::Found { real, .. } if crate::accounts::api::plain(real) == Path::new(path));
        Ok(rows.into_iter().zip(found).filter(|((_, _, path), answer)| leads(answer, path)).map(|((given, writable, _), _)| (given, writable)).collect())
    };
    links().unwrap_or_default().into_iter().map(|(path, writable)| AgentFolder { path: path.into(), writable }).collect()
}

/// Dossiers accordés à l’agent dans l’espace ouvert, dans l’ordre des chemins.
pub fn list(state: &AppState, agent: &str) -> AppResult<Vec<GrantedFolder>> {
    let space = state.space()?.key();
    let db = lock_db(state)?;
    store::folders(&db, &space, agent)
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
        let _ = events.send(crate::kernel::events::AppEvent { name: CHANGED.to_string(), payload });
    });
    folders
        .into_iter()
        .zip(found)
        .filter(|(_, answer)| matches!(answer, Answer::Found { dir: true, .. }))
        .map(|(folder, _)| AgentFolder { path: PathBuf::from(folder.path), writable: folder.writable })
        .collect()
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

/// Ce chemin est-il dans un de ces dossiers, liens suivis ? Pour une écriture, le dossier le plus précis doit la permettre.
pub fn covers(folders: &[AgentFolder], path: &Path, write: bool) -> bool {
    let target = folders::real_of_any(path);
    folders
        .iter()
        .map(|folder| (real(&folder.path), folder.writable))
        .filter(|(dir, _)| target.starts_with(dir))
        // À chemin égal, la lecture seule l’emporte, comme dans le bac à sable.
        .max_by_key(|(dir, writable)| (dir.components().count(), !writable))
        .is_some_and(|(_, writable)| writable || !write)
}
