//! Skills d’un agent à fiche (AP-6, `docs/agents-et-pastille.md`) : ce que le harnais lui propose et lui ouvre.
//!
//! Une conversation d’un agent de l’espace se voit proposer les skills cochés sur sa fiche : elle lit leurs
//! dossiers, lance les scripts des skills classiques (sans module) et les CLI déclarées par le module d’un skill qui en
//! a un. Un skill coché vient de l’espace ou du poste, sans import (AP-40). Alfred ne ferme aucun autre dossier (AP-101) : le mode du harnais décide. Alfred garde tous les skills installés ; Builder garde ce dont
//! il a besoin pour construire : ni l’un ni l’autre n’a de clôture.
//!
//! La liste se calcule à l’ouverture de chaque session (`agents::session::start`) : un skill retiré de la fiche n’est
//! plus proposé dès la session suivante ; une session déjà ouverte garde ses règles jusqu’à sa fermeture.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::agent_roster::{ALFRED, BUILDER};
use crate::agents::real;
use crate::space::Space;
use crate::state::AppState;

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
    /// Scripts des skills permis sans module : lancés sans demande, comme hors d’Alfred.
    pub scripts: Vec<String>,
    /// Commandes propres à ces mêmes skills (`olk`), et leurs dossiers (AP-67).
    pub programs: Vec<String>,
    pub homes: Vec<String>,
    /// Modules des skills permis qui en ont un : leurs CLI déclarées passent sans demande.
    pub modules: Vec<String>,
    /// Dossiers accordés par la fiche (AP-16, `agent_folders.rs`) qui existent encore.
    pub folders: Vec<AgentFolder>,
}

/// Ce qu’ouvre une fiche qui nomme `skills` (skills de l’espace ou du poste). Les dossiers du poste sont souvent des liens
/// (`~/.claude/skills` vers `~/.agents/skills`, ou un skill lié) : le vrai dossier s’ouvre avec son lien.
pub fn fence_of(space: &Space, skills: &[String], home: &Option<PathBuf>) -> SkillFence {
    let permitted = crate::skills::skills_named(space, home, skills);
    let mut allowed: Vec<PathBuf> = Vec::new();
    for skill in &permitted {
        let dir = PathBuf::from(&skill.dir);
        // Skill du poste : son vrai dossier aussi, car un harnais ou son bac à sable suit les liens.
        let target = skill.origin.is_some().then(|| real(&dir)).filter(|target| *target != dir);
        allowed.push(dir);
        allowed.extend(target);
    }
    // Un skill avec module n’a que son dossier de l’espace dans `allowed` : ses scripts passent par Alfred.
    let scripts = allowed
        .iter()
        .filter(|dir| !permitted.iter().any(|skill| !skill.modules.is_empty() && Path::new(&skill.dir) == dir.as_path()))
        .flat_map(|dir| crate::skills::scripts_of(dir))
        .map(|path| path.to_string_lossy().to_string())
        .collect();
    let classic = || permitted.iter().filter(|skill| skill.modules.is_empty());
    let programs = classic().flat_map(|skill| crate::skills::programs_of(&skill.name, Path::new(&skill.dir))).collect::<BTreeSet<_>>().into_iter().collect();
    let homes = classic()
        .flat_map(|skill| [PathBuf::from(&skill.dir), real(Path::new(&skill.dir))])
        .map(|dir| dir.to_string_lossy().to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let modules = permitted.iter().flat_map(|skill| skill.modules.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect();
    SkillFence { agent: String::new(), allowed, scripts, programs, homes, modules, folders: Vec::new() }
}

/// Clôture de la conversation, si elle appartient à un agent à fiche. `None` pour Alfred, Builder, une
/// conversation sans agent, ou une fiche qui ne peut pas travailler (retirée, illisible) : la coquille ne l’a alors
/// pas rattachée et la conversation est revenue à Alfred.
pub fn skill_fence(state: &AppState, conversation: &str) -> Option<SkillFence> {
    skill_fence_of(state, &crate::agent_roster::agent_of(state, conversation))
}

/// Clôture d’un agent, sans conversation (son script gardé dans une automatisation, AP-97).
pub fn skill_fence_of(state: &AppState, agent: &str) -> Option<SkillFence> {
    if agent == ALFRED || agent == BUILDER {
        return None;
    }
    let found = crate::agent_roster::usable(state, agent).ok()?;
    let space = state.space().ok()?;
    let folders = crate::agent_folders::fence_folders(state, agent);
    Some(SkillFence { agent: agent.to_string(), folders, ..fence_of(&space, &found.definition.skills, &crate::dispatch::home_dir()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name}\n---\n")).unwrap();
        std::fs::write(dir.join("scripts/run.py"), "print(1)\n").unwrap();
        dir
    }

    /// Un agent avec un seul skill coché : seuls son dossier et son script s’ouvrent d’office.
    #[test]
    fn an_agent_sees_only_its_permitted_skill() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let skills = space.root.join("skills");
        let meteo = skill(&skills, "meteo");
        skill(&skills, "secret");
        let home = dir.path().join("home");
        skill(&home.join(".claude/skills"), "perso");
        let fence = fence_of(&space, &["meteo".into()], &Some(home.clone()));
        assert_eq!(fence.allowed, vec![meteo.clone()]);
        assert_eq!(fence.scripts, vec![meteo.join("scripts").join("run.py").to_string_lossy().to_string()]);
        assert!(fence.modules.is_empty());
        let none = fence_of(&space, &[], &Some(home));
        assert!(none.allowed.is_empty() && none.scripts.is_empty());
    }

    /// Un skill du poste coché sur la fiche, sans import : son dossier et son script sont ouverts.
    #[test]
    fn an_agent_can_have_a_skill_of_the_desk() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let home = dir.path().join("home");
        let personal = home.join(".claude").join("skills");
        let courrier = skill(&personal, "courrier");
        let fence = fence_of(&space, &["courrier".into()], &Some(home));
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
        let fence = fence_of(&space, &["courrier".into(), "lie".into()], &Some(home));
        for open in [shared.join("courrier"), through.join("courrier"), linked, through.join("lie")] {
            assert!(fence.allowed.contains(&open), "{open:?} : {:?}", fence.allowed);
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
        let fence = fence_of(&space, &["meteo".into()], &Some(home));
        assert_eq!(fence.allowed, vec![own]);
    }
}
