//! Les fiches des agents sur le disque (`agents/<id>/`), sans rien décider.

use std::path::Path;

use crate::kernel::error::AppResult;

pub(in crate::agents) const FILE: &str = "agent.json";
pub(in crate::agents) const INSTRUCTIONS: &str = "instructions.md";

/// (`agent.json`, consignes) ; `None` sans fiche lisible. Des consignes absentes sont vides.
pub(in crate::agents) fn read(dir: &Path) -> Option<(String, String)> {
    let card = std::fs::read_to_string(dir.join(FILE)).ok()?;
    Some((card, std::fs::read_to_string(dir.join(INSTRUCTIONS)).unwrap_or_default()))
}

pub(in crate::agents) fn write(dir: &Path, card: &str, instructions: &str) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(FILE), card)?;
    std::fs::write(dir.join(INSTRUCTIONS), instructions)?;
    Ok(())
}

/// Les dossiers de `root` qui portent une fiche, dans l’ordre du disque.
pub(in crate::agents) fn folders(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    entries.flatten().filter(|entry| entry.path().join(FILE).is_file()).filter_map(|entry| entry.file_name().to_str().map(str::to_string)).collect()
}

/// La fiche est là et c’est un fichier.
pub(in crate::agents) fn has_card(dir: &Path) -> bool {
    dir.join(FILE).is_file()
}

/// Quelque chose occupe déjà la place de la fiche.
pub(in crate::agents) fn card_taken(dir: &Path) -> bool {
    dir.join(FILE).exists()
}
