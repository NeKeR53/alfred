//! Skills permis d’un agent à fiche (AP-6, `docs/agents-et-pastille.md`), imposés par le harnais et plus seulement
//! dits dans ses consignes.
//!
//! Une conversation d’un agent de l’espace ne voit et ne lance que les skills cochés sur sa fiche : elle lit leurs
//! dossiers, lance les scripts des skills classiques (sans module) et les CLI déclarées par le module d’un skill qui en
//! a un. Un skill coché vient de l’espace ou du poste, sans import (AP-40). Tout autre dossier de skills est refusé par les règles du harnais : les autres skills de l’espace (et d’APM),
//! les skills personnels, ceux du projet et des plugins. Alfred garde tous les skills installés ; Builder garde ce dont
//! il a besoin pour construire : ni l’un ni l’autre n’a de clôture.
//!
//! La clôture se calcule à l’ouverture de chaque session (`agents::session::start`) : un skill retiré de la fiche est
//! refusé dès la session suivante ; une session déjà ouverte garde ses règles jusqu’à sa fermeture.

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
    /// Dossiers de skills refusés : ni lus, ni écrits (règles du harnais et, sous bac à sable, commandes comprises).
    pub denied: Vec<PathBuf>,
    /// Scripts des skills permis sans module : lancés sans demande, comme hors d’Alfred.
    pub scripts: Vec<String>,
    /// Commandes propres à ces mêmes skills (`olk`), et leurs dossiers (AP-67).
    pub programs: Vec<String>,
    pub homes: Vec<String>,
    /// Modules des skills permis qui en ont un : leurs CLI déclarées passent sans demande.
    pub modules: Vec<String>,
    /// Dossiers accordés par la fiche (AP-16, `agent_folders.rs`) qui existent encore.
    pub folders: Vec<AgentFolder>,
    /// Dossiers où vit le code que l’agent appelle par `alfred run` : `modules/`, et les skills permis dont un module tire
    /// ses fonctions. Lus, jamais écrits (AP-33) : sinon il déclarerait lui-même `draft` ou `effect: read` sur une
    /// fonction qui envoie, et se passerait de la carte d’accord.
    pub protected: Vec<PathBuf>,
}

/// Dossiers de skills des plugins des harnais, refusés en entier : un skill de plugin n’est jamais sur une fiche.
fn plugin_roots(home: &Option<PathBuf>) -> Vec<PathBuf> {
    let codex = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|home| home.join(".codex")));
    home.iter().map(|home| home.join(".claude").join("plugins")).chain(codex.map(|codex| codex.join("plugins"))).collect()
}

/// Dossiers de skills que lisent l’espace et les harnais pour ce dossier : ceux de l’espace (`skills/`, APM), ceux
/// des harnais (projet et personnels, `composer::skill_roots`) et ceux des plugins. Seuls ceux qui existent.
fn skill_roots(space: &Space, home: &Option<PathBuf>) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    [space.root.join(crate::skills::SKILLS_DIR), crate::skills_apm::skills_root(&space.root)]
        .into_iter()
        .chain(crate::composer::skill_roots(&space.root, home))
        .chain(plugin_roots(home))
        .filter(|root| root.is_dir() && seen.insert(root.clone()))
        .collect()
}

/// Clôture d’un agent dont la fiche permet `skills` (noms de skills de l’espace ou du poste). Un dossier de skills qui
/// ne contient aucun skill permis est refusé en entier ; dans celui qui en contient, chaque autre dossier l’est.
///
/// Les dossiers du poste sont souvent des liens (`~/.claude/skills` vers `~/.agents/skills`, ou un skill lié) : tout se
/// compare une fois les liens suivis, sinon le vrai dossier d’un skill permis serait refusé sous son autre chemin.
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
    let targets: Vec<PathBuf> = allowed.iter().map(|dir| real(dir)).collect();
    let holds = |dir: &Path| {
        let target = real(dir);
        targets.iter().any(|allowed| allowed.starts_with(&target))
    };
    let mut denied = Vec::new();
    for root in skill_roots(space, home) {
        // Un dossier de skills sous un skill permis (rare) reste lisible avec lui.
        if allowed.iter().any(|dir| root.starts_with(dir)) {
            continue;
        }
        if !holds(&root) && !allowed.iter().any(|dir| dir.starts_with(&root)) {
            denied.push(root);
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir() || kind.is_symlink()))
            .map(|entry| entry.path())
            .filter(|child| !holds(child))
            .collect();
        children.sort();
        denied.extend(children);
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
    let protected = std::iter::once(space.root.join(crate::space::MODULES_DIR))
        .chain(permitted.iter().filter(|skill| !skill.modules.is_empty()).map(|skill| PathBuf::from(&skill.dir)))
        .filter(|dir| dir.is_dir())
        .collect();
    SkillFence { agent: String::new(), allowed, denied, scripts, programs, homes, modules, folders: Vec::new(), protected }
}

/// Clôture de la conversation, si elle appartient à un agent à fiche validé. `None` pour Alfred, Builder, une
/// conversation sans agent, ou une fiche qui ne peut pas travailler (retirée, illisible) : la coquille ne l’a alors
/// pas rattachée et la conversation est revenue à Alfred.
pub fn skill_fence(state: &AppState, conversation: &str) -> Option<SkillFence> {
    let agent = crate::agent_roster::agent_of(state, conversation);
    if agent == ALFRED || agent == BUILDER {
        return None;
    }
    let found = crate::agent_roster::usable(state, &agent).ok()?;
    let space = state.space().ok()?;
    let folders = crate::agent_folders::fence_folders(state, &agent);
    Some(SkillFence { agent, folders, ..fence_of(&space, &found.definition.skills, &crate::dispatch::home_dir()) })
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

    /// Un agent avec un seul skill permis : l’autre skill de l’espace, les skills personnels et ceux des plugins sont
    /// refusés ; le dossier et le script du skill permis sont ouverts.
    #[test]
    fn an_agent_sees_only_its_permitted_skill() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let skills = space.root.join("skills");
        let meteo = skill(&skills, "meteo");
        let secret = skill(&skills, "secret");
        let home = dir.path().join("home");
        skill(&home.join(".claude/skills"), "perso");
        std::fs::create_dir_all(home.join(".claude/plugins/cache")).unwrap();
        let fence = fence_of(&space, &["meteo".into()], &Some(home.clone()));
        assert_eq!(fence.allowed, vec![meteo.clone()]);
        assert!(fence.denied.contains(&secret), "{:?}", fence.denied);
        assert!(!fence.denied.iter().any(|denied| meteo.starts_with(denied)), "{:?}", fence.denied);
        assert!(fence.denied.contains(&home.join(".claude/skills")), "{:?}", fence.denied);
        assert!(fence.denied.contains(&home.join(".claude/plugins")), "{:?}", fence.denied);
        assert_eq!(fence.scripts, vec![meteo.join("scripts").join("run.py").to_string_lossy().to_string()]);
        assert!(fence.modules.is_empty());
        // Sans skill permis, le dossier `skills/` de l’espace est refusé en entier.
        let none = fence_of(&space, &[], &Some(home));
        assert!(none.allowed.is_empty() && none.scripts.is_empty());
        assert!(none.denied.contains(&skills), "{:?}", none.denied);
    }

    /// Un skill du poste coché sur la fiche, sans import : son dossier et son script sont ouverts, ses voisins refusés.
    #[test]
    fn an_agent_can_have_a_skill_of_the_desk() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let home = dir.path().join("home");
        let personal = home.join(".claude").join("skills");
        let courrier = skill(&personal, "courrier");
        let secret = skill(&personal, "secret");
        let fence = fence_of(&space, &["courrier".into()], &Some(home));
        assert!(fence.allowed.contains(&courrier), "{:?}", fence.allowed);
        assert!(fence.scripts.contains(&courrier.join("scripts").join("run.py").to_string_lossy().to_string()));
        assert!(fence.denied.contains(&secret), "{:?}", fence.denied);
        assert!(!fence.denied.iter().any(|denied| courrier.starts_with(denied)), "{:?}", fence.denied);
    }

    /// `~/.claude/skills` est un lien vers `~/.agents/skills`, et un skill y est lui-même un lien : aucun chemin du skill
    /// permis n’est refusé ; les voisins le sont sous leurs deux chemins.
    #[cfg(unix)]
    #[test]
    fn a_linked_skill_folder_never_denies_the_permitted_skill() {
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
            assert!(!fence.denied.iter().any(|denied| open.starts_with(denied)), "{open:?} : {:?}", fence.denied);
        }
        assert!(fence.allowed.contains(&shared.join("courrier")) && fence.allowed.contains(&through.join("courrier")));
        for closed in [shared.join("secret"), through.join("secret")] {
            assert!(fence.denied.contains(&closed), "{closed:?} : {:?}", fence.denied);
        }
    }

    /// Le même nom dans l’espace et sur le poste : le skill de l’espace l’emporte, l’autre est refusé.
    #[test]
    fn the_skill_of_the_space_wins_over_the_one_of_the_desk() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let home = dir.path().join("home");
        let own = skill(&space.root.join("skills"), "meteo");
        skill(&home.join(".claude/skills"), "meteo");
        let fence = fence_of(&space, &["meteo".into()], &Some(home.clone()));
        assert_eq!(fence.allowed, vec![own]);
        assert!(fence.denied.contains(&home.join(".claude/skills")), "{:?}", fence.denied);
    }
}
