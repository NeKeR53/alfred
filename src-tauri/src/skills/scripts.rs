//! Les scripts et les commandes propres d’un skill, et les scripts rangés dans l’espace.

use crate::skills::adapters::{skill_dirs, tree};
use crate::skills::api::SKILLS_DIR;
use std::path::{Path, PathBuf};
use crate::skills::api::shell;

/// Plafonds des scripts de skills classiques permis sans carte : par skill, et pour l’espace.
pub(super) const MAX_SCRIPTS_PER_SKILL: usize = 100;

/// Profondeur parcourue dans le dossier d’un skill.
const SCRIPT_DEPTH: usize = 4;

/// Scripts d’un dossier de skill (`harness_commands::SCRIPT_EXTENSIONS`), triés, au plus `MAX_SCRIPTS_PER_SKILL`.
pub fn scripts_of(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    collect_scripts(dir, &mut found);
    found.sort();
    found.truncate(MAX_SCRIPTS_PER_SKILL);
    found
}

/// Un dossier ou un fichier qui ne porte jamais un script à lancer.
fn set_aside(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules" || name == "__pycache__"
}

pub(super) fn collect_scripts(dir: &Path, found: &mut Vec<PathBuf>) {
    tree::walk(dir, |entry| match entry.kind {
        _ if set_aside(&entry.name) => tree::Step::Next,
        tree::Kind::Folder if entry.depth < SCRIPT_DEPTH => tree::Step::Enter,
        tree::Kind::File if script_interpreters(&entry.path).is_some() => {
            found.push(entry.path.clone());
            tree::Step::Next
        }
        _ => tree::Step::Next,
    });
}

/// Façons permises de lancer un script de skill, selon son extension (la dernière : le lancer directement).
pub(super) fn script_interpreters(path: &Path) -> Option<&'static [&'static str]> {
    match path.extension()?.to_str()? {
        "py" => Some(&["python3", "python", "uv run"]),
        "sh" => Some(&["bash", "sh", ""]),
        "ps1" => Some(&["pwsh", "pwsh -File", "powershell -File"]),
        "js" | "mjs" | "cjs" => Some(&["node"]),
        "bat" | "cmd" => Some(&["", "cmd /c"]),
        _ => None,
    }
}

/// Commandes propres d’un skill (AP-67) : son nom, le nom de ses scripts, celles que son en-tête déclare
/// (`allowed-tools: Bash(olk:*)`) et celles de son projet Python (`[project.scripts]`). Jamais un outil général.
pub fn programs_of(name: &str, dir: &Path) -> Vec<String> {
    let mut found = vec![name.to_string()];
    for script in scripts_of(dir) {
        let stem = script.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
        if !stem.starts_with(['_', '.']) {
            found.push(stem.to_string());
        }
    }
    let card = skill_dirs::card(dir).unwrap_or_default();
    let header = card.strip_prefix("---").and_then(|text| text.split("\n---").next()).unwrap_or_default();
    if let Some((_, tools)) = header.split_once("allowed-tools:") {
        found.extend(tools.split("Bash(").skip(1).filter_map(|rule| rule.split([':', ' ', ')', '*']).next()).map(str::to_string));
    }
    let project = skill_dirs::project(dir).unwrap_or_default();
    let declared = project.lines().map(str::trim).skip_while(|line| *line != "[project.scripts]").skip(1).take_while(|line| !line.starts_with('['));
    found.extend(declared.filter_map(|line| line.split_once('=')).map(|(name, _)| name.trim().trim_matches('"').to_string()));
    found.retain(|name| shell::names_a_program(name));
    found.sort();
    found.dedup();
    found
}

/// Entrées lues au plus pour trouver les scripts de l’espace : une session n’attend pas un gros dossier.
const MAX_SPACE_ENTRIES: usize = 5_000;

/// Scripts rangés dans l’espace, là où l’agent n’écrit pas (AP-67) : il les lance hors de son bac à sable, comme ceux d’un
/// skill. Ceux qu’il a écrits lui-même (`closed` : ses dossiers) y restent ; `modules/` et `skills/` ont leurs règles.
pub fn space_scripts(space_dir: &Path, closed: &[PathBuf]) -> Vec<String> {
    let mut left = MAX_SPACE_ENTRIES;
    let mut found = Vec::new();
    let shut = |dir: &Path| closed.iter().any(|closed| dir.starts_with(closed));
    if shut(space_dir) {
        return found;
    }
    tree::walk(space_dir, |entry| {
        if left == 0 || found.len() >= MAX_SCRIPTS_PER_SKILL {
            return tree::Step::Stop;
        }
        left -= 1;
        let reserved = entry.depth == 0 && matches!(entry.name.as_str(), crate::kernel::space::MODULES_DIR | SKILLS_DIR);
        if reserved || set_aside(&entry.name) {
            return tree::Step::Next;
        }
        match entry.kind {
            tree::Kind::Folder if entry.depth < SCRIPT_DEPTH && !shut(&entry.path) => tree::Step::Enter,
            tree::Kind::File if script_interpreters(&entry.path).is_some() => {
                found.push(entry.path.to_string_lossy().to_string());
                tree::Step::Next
            }
            _ => tree::Step::Next,
        }
    });
    found
}
