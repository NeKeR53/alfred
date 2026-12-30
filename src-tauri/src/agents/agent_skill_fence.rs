//! Skills d’un agent à fiche (AP-6, `docs/agents-et-pastille.md`) : ce que le harnais lui donne et lui ouvre.
//!
//! La fiche règle le harnais (AP-102) : Claude Code, Codex et OpenCode donnent à l’agent les skills cochés, et lui retirent
//! les autres par leur propre configuration (`agent_native_skills.rs`). Alfred ne refuse rien lui-même. L’agent lit leurs
//! dossiers, lance les scripts des skills classiques (sans module) et les CLI déclarées par le module d’un skill qui en
//! a un. Un skill coché vient de l’espace ou du poste, sans import (AP-40). Alfred garde tous les skills installés ; Builder garde ce dont
//! il a besoin pour construire : ni l’un ni l’autre n’a de clôture.
//!
//! La liste se calcule à l’ouverture de chaque session (`agents::session::start`) : un skill retiré de la fiche n’est
//! plus donné dès la session suivante ; une session déjà ouverte garde ses règles jusqu’à sa fermeture.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::agents::agent_roster::{ALFRED, BUILDER};
use crate::agents::real;
use crate::kernel::error::AppResult;
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Dossier accordé à un agent : lecture seule ou lecture-écriture. La liste vient de la fiche (AP-16, `agent_folders.rs`) ;
/// chaque harnais la traduit (Claude : `--add-dir` et refus d’`Edit` ; Codex : profil de permissions ; OpenCode :
/// `agents::opencode::enclosure::folder_rules` et le bac à sable).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct AgentFolder {
    pub path: PathBuf,
    pub writable: bool,
}

/// Ce qu’une conversation d’agent à fiche peut toucher parmi les skills du poste.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SkillFence {
    /// Identifiant de l’agent (fiche).
    pub agent: String,
    /// Dossiers des skills permis : lus sans demande, sans y écrire.
    pub allowed: Vec<PathBuf>,
    /// Dossier de chaque skill coché, une seule fois : ce que le harnais charge.
    pub given: Vec<PathBuf>,
    /// Dossiers des autres skills du poste et de l’espace, que le harnais ferme à la lecture.
    pub closed: Vec<PathBuf>,
    /// Scripts des skills permis sans module : lancés sans demande, comme hors d’Alfred.
    pub scripts: Vec<String>,
    /// Commandes propres à ces mêmes skills (`olk`), et leurs dossiers (AP-67).
    pub programs: Vec<String>,
    pub homes: Vec<String>,
    /// Modules des skills permis qui en ont un : leurs CLI déclarées passent sans demande.
    pub modules: Vec<String>,
    /// Dossiers accordés par la fiche (AP-16, `agent_folders.rs`) qui existent encore.
    pub folders: Vec<AgentFolder>,
    /// Outils et serveurs MCP que la fiche retire (AP-102).
    pub removed: crate::agents::agent_native_tools::Removed,
}

/// Dossiers où l’espace et les harnais trouvent des skills, plugins compris. Seuls ceux qui existent.
fn skill_roots(space: &Space, home: &Option<PathBuf>) -> Vec<PathBuf> {
    let codex = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|home| home.join(".codex")));
    let plugins = home.iter().map(|home| home.join(".claude")).chain(codex).map(|dir| dir.join("plugins"));
    let mut seen = BTreeSet::new();
    [space.root.join(crate::skills::api::SKILLS_DIR), crate::skills::api::apm_skills_root(&space.root)]
        .into_iter()
        .chain(crate::agents::composer::skill_roots(&space.root, home))
        .chain(plugins)
        .filter(|root| root.is_dir() && seen.insert(root.clone()))
        .collect()
}

/// Profondeur où chercher un skill sous un dossier de skills (`skills/synced/<compte>/<nom>`, cache d’un plugin).
const SKILL_DEPTH: usize = 6;

/// Skills non cochés sous `dir`, ajoutés à `closed` : un dossier se ferme en entier s’il ne contient que cela. Un dossier
/// sans skill reste ouvert : un skill coché peut y avoir ses bibliothèques. Rend vrai si tout `dir` est fermé.
fn close(dir: &Path, given: &[PathBuf], depth: usize, closed: &mut Vec<PathBuf>) -> bool {
    let target = real(dir);
    if given.iter().any(|skill| target.starts_with(skill)) {
        return false;
    }
    let holds_given = given.iter().any(|skill| skill.starts_with(&target));
    if !holds_given && dir.join("SKILL.md").is_file() {
        closed.push(dir.to_path_buf());
        return true;
    }
    if depth == 0 {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|child| child.is_dir())
        .collect();
    children.sort();
    let before = closed.len();
    let all = children.iter().fold(!children.is_empty(), |all, child| close(child, given, depth - 1, closed) && all);
    if all && !holds_given {
        closed.truncate(before);
        closed.push(dir.to_path_buf());
        return true;
    }
    false
}

/// Ce qu’ouvre une fiche qui nomme `skills` (skills de l’espace ou du poste). Les dossiers du poste sont souvent des liens
/// (`~/.claude/skills` vers `~/.agents/skills`, ou un skill lié) : le vrai dossier s’ouvre avec son lien.
pub fn fence_of(catalog: &dyn crate::skills::api::SkillCatalog, space: &Space, skills: &[String], home: &Option<PathBuf>) -> SkillFence {
    let permitted = catalog.named(space, home, skills);
    let mut allowed: Vec<PathBuf> = Vec::new();
    for skill in &permitted {
        let dir = PathBuf::from(&skill.dir);
        // Skill du poste : son vrai dossier aussi, car un harnais ou son bac à sable suit les liens.
        let target = skill.origin.is_some().then(|| real(&dir)).filter(|target| *target != dir);
        allowed.push(dir);
        allowed.extend(target);
    }
    let given: Vec<PathBuf> = permitted.iter().map(|skill| PathBuf::from(&skill.dir)).collect();
    let targets: Vec<PathBuf> = allowed.iter().map(|dir| real(dir)).collect();
    let mut closed = Vec::new();
    for root in skill_roots(space, home) {
        close(&root, &targets, SKILL_DEPTH, &mut closed);
    }
    // Un skill avec module n’a que son dossier de l’espace dans `allowed` : ses scripts passent par Alfred.
    let scripts = allowed
        .iter()
        .filter(|dir| !permitted.iter().any(|skill| !skill.modules.is_empty() && Path::new(&skill.dir) == dir.as_path()))
        .flat_map(|dir| catalog.scripts_of(dir))
        .map(|path| path.to_string_lossy().to_string())
        .collect();
    let classic = || permitted.iter().filter(|skill| skill.modules.is_empty());
    let programs = classic().flat_map(|skill| catalog.programs_of(&skill.name, Path::new(&skill.dir))).collect::<BTreeSet<_>>().into_iter().collect();
    let homes = classic()
        .flat_map(|skill| [PathBuf::from(&skill.dir), real(Path::new(&skill.dir))])
        .map(|dir| dir.to_string_lossy().to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let modules = permitted.iter().flat_map(|skill| skill.modules.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect();
    SkillFence { agent: String::new(), allowed, given, closed, scripts, programs, homes, modules, folders: Vec::new(), removed: Default::default() }
}

/// Skills que le harnais reçoit pour cet agent, avec leur description, pour `/` et `$` de la saisie : les mêmes que
/// `SkillFence::given`, donnés au harnais par `agent_native_skills.rs`. `None` : Alfred et Builder, qui gardent ceux du
/// harnais. Une fiche ou un dossier illisible est une erreur, jamais une liste vide.
pub fn given_skills(state: &AppState, agent: &str) -> AppResult<Option<Vec<crate::skills::api::Skill>>> {
    if agent == ALFRED || agent == BUILDER {
        return Ok(None);
    }
    let found = crate::agents::agent_roster::usable(state, agent)?;
    let space = state.space()?;
    state.port::<dyn crate::skills::api::SkillCatalog>().read_named(&space, &crate::kernel::layout::home_dir(), &found.definition.skills).map(Some)
}

/// Clôture de la conversation, si elle appartient à un agent à fiche. `None` pour Alfred, Builder, une
/// conversation sans agent, ou une fiche qui ne peut pas travailler (retirée, illisible) : la coquille ne l’a alors
/// pas rattachée et la conversation est revenue à Alfred.
pub fn skill_fence(state: &AppState, conversation: &str) -> Option<SkillFence> {
    skill_fence_of(state, &crate::agents::agent_roster::agent_of(state, conversation))
}

/// Clôture d’un agent, sans conversation (son script gardé dans une automatisation, AP-97).
pub fn skill_fence_of(state: &AppState, agent: &str) -> Option<SkillFence> {
    if agent == ALFRED || agent == BUILDER {
        return None;
    }
    let found = crate::agents::agent_roster::usable(state, agent).ok()?;
    let space = state.space().ok()?;
    let folders = crate::agents::agent_folders::fence_folders(state, agent);
    let removed = crate::agents::agent_native_tools::Removed { tools: found.definition.removed_tools.clone(), servers: found.definition.removed_servers.clone() };
    Some(SkillFence { agent: agent.to_string(), folders, removed, ..fence_of(state.port::<dyn crate::skills::api::SkillCatalog>().as_ref(), &space, &found.definition.skills, &crate::kernel::layout::home_dir()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> std::sync::Arc<dyn crate::skills::api::SkillCatalog> {
        crate::agents::test_skills()
    }

    fn skill(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name}\n---\n")).unwrap();
        std::fs::write(dir.join("scripts/run.py"), "print(1)\n").unwrap();
        dir
    }

    /// Un agent avec un seul skill coché : son dossier et son script s’ouvrent d’office, les autres skills se ferment. Une
    /// bibliothèque rangée à côté reste ouverte.
    #[test]
    fn an_agent_sees_only_its_permitted_skill() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let skills = space.root.join("skills");
        let meteo = skill(&skills, "meteo");
        let secret = skill(&skills, "secret");
        std::fs::create_dir_all(skills.join("_commun")).unwrap();
        let home = dir.path().join("home");
        skill(&home.join(".claude/skills"), "perso");
        let fence = fence_of(catalog().as_ref(), &space, &["meteo".into()], &Some(home.clone()));
        assert_eq!((&fence.allowed, &fence.given), (&vec![meteo.clone()], &vec![meteo.clone()]));
        assert_eq!(fence.closed, vec![secret, home.join(".claude/skills")]);
        assert_eq!(fence.scripts, vec![meteo.join("scripts").join("run.py").to_string_lossy().to_string()]);
        assert!(fence.modules.is_empty());
        let none = fence_of(catalog().as_ref(), &space, &[], &Some(home));
        assert!(none.allowed.is_empty() && none.scripts.is_empty());
        assert!(none.closed.contains(&meteo) && !none.closed.contains(&skills), "{:?}", none.closed);
    }

    /// Un skill du poste coché sur la fiche, sans import : son dossier et son script sont ouverts.
    #[test]
    fn an_agent_can_have_a_skill_of_the_desk() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let home = dir.path().join("home");
        let personal = home.join(".claude").join("skills");
        let courrier = skill(&personal, "courrier");
        let fence = fence_of(catalog().as_ref(), &space, &["courrier".into()], &Some(home));
        assert!(fence.allowed.contains(&courrier), "{:?}", fence.allowed);
        assert!(fence.scripts.contains(&courrier.join("scripts").join("run.py").to_string_lossy().to_string()));
    }

    /// `~/.claude/skills` est un lien vers `~/.agents/skills`, et un skill y est lui-même un lien : le skill s’ouvre
    /// sous tous ses chemins.
    #[cfg(unix)]
    #[test]
    fn a_linked_skill_folder_opens_under_every_path() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let space = Space::open_or_create(&base.join("espace"), Some("Test")).unwrap();
        let home = base.join("home");
        let shared = home.join(".agents/skills");
        skill(&shared, "courrier");
        skill(&shared, "secret");
        let linked = skill(&base.join("ailleurs"), "lie");
        symlink(&linked, shared.join("lie")).unwrap();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        symlink(&shared, home.join(".claude/skills")).unwrap();
        let through = home.join(".claude/skills");
        let fence = fence_of(catalog().as_ref(), &space, &["courrier".into(), "lie".into()], &Some(home));
        for open in [shared.join("courrier"), through.join("courrier"), linked, through.join("lie")] {
            assert!(fence.allowed.contains(&open), "{open:?} : {:?}", fence.allowed);
            assert!(!fence.closed.iter().any(|closed| open.starts_with(closed)), "{open:?} : {:?}", fence.closed);
        }
        for closed in [shared.join("secret"), through.join("secret")] {
            assert!(fence.closed.contains(&closed), "{closed:?} : {:?}", fence.closed);
        }
    }

    /// Le même nom dans l’espace et sur le poste : le skill de l’espace l’emporte.
    #[test]
    fn the_skill_of_the_space_wins_over_the_one_of_the_desk() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let home = dir.path().join("home");
        let own = skill(&space.root.join("skills"), "meteo");
        skill(&home.join(".claude/skills"), "meteo");
        let fence = fence_of(catalog().as_ref(), &space, &["meteo".into()], &Some(home));
        assert_eq!(fence.allowed, vec![own]);
    }
}
