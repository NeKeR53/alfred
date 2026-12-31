//! La documentation écrite dans l’espace.

use std::fs;
use std::path::Path;

use crate::kernel::error::AppResult;

/// Écrit le fichier seulement s’il change.
pub(in crate::space) fn publish(path: &Path, content: impl AsRef<[u8]>) -> AppResult<()> {
    let content = content.as_ref();
    if fs::read(path).is_ok_and(|current| current == content) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    Ok(())
}

/// Retire de `dir` les fichiers que la version courante ne livre plus (`keep` : chemins relatifs à `dir`).
pub(in crate::space) fn prune(dir: &Path, keep: &[&str]) {
    prune_under(dir, dir, keep);
}

fn prune_under(base: &Path, dir: &Path, keep: &[&str]) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            prune_under(base, &path, keep);
            crate::kernel::adapters::best_effort::remove_empty_dir(&path);
        } else if let Ok(relative) = path.strip_prefix(base) {
            let relative = relative.to_string_lossy().replace('\\', "/");
            if !keep.contains(&relative.as_str()) {
                crate::kernel::adapters::best_effort::remove_file(&path);
            }
        }
    }
}

/// La documentation de socle-ui livrée avec Alfred, et rien d’autre, dans `dir`.
pub(in crate::space) fn install_socle(dir: &Path) -> AppResult<()> {
    for (relative, content) in crate::platform::socle_ui::DOCS {
        publish(&dir.join(relative), content)?;
    }
    // Les recettes de pages citent leurs captures, rangées à côté d’elles (`recipes/<Nom>-clair.png`).
    for (relative, bytes) in crate::platform::socle_ui::IMAGES {
        publish(&dir.join(relative), bytes)?;
    }
    let keep: Vec<&str> = crate::platform::socle_ui::DOCS
        .iter()
        .map(|(relative, _)| *relative)
        .chain(crate::platform::socle_ui::IMAGES.iter().map(|(relative, _)| *relative))
        .collect();
    prune(dir, &keep);
    Ok(())
}
