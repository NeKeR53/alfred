//! Ce que Claude Code a sur le disque : réglages, plugins synchronisés, commandes de l’utilisateur.

use std::path::Path;

/// Textes des `settings.json` et `settings.local.json` du `.claude` de chacun de ces dossiers, dans cet ordre.
pub(in crate::agents) fn settings_texts<'a>(folders: impl Iterator<Item = &'a Path>) -> Vec<String> {
    folders
        .flat_map(|dir| ["settings.json", "settings.local.json"].map(|name| dir.join(".claude").join(name)))
        .filter_map(|file| std::fs::read_to_string(file).ok())
        .collect()
}

/// Textes des `plugin.json` des plugins synchronisés du compte.
pub(in crate::agents) fn synced_manifests(home: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for account in std::fs::read_dir(home.join(".claude/plugins/synced")).into_iter().flatten().flatten() {
        for plugin in std::fs::read_dir(account.path()).into_iter().flatten().flatten() {
            found.push(std::fs::read_to_string(plugin.path().join(".claude-plugin/plugin.json")).unwrap_or_default());
        }
    }
    found
}

/// Fichiers `.md` sous `root` : les dossiers qui mènent à chacun, puis son nom sans extension.
pub(in crate::agents) fn markdown_files(root: &Path, depth: usize) -> Vec<Vec<String>> {
    fn walk(root: &Path, above: &mut Vec<String>, depth: usize, found: &mut Vec<Vec<String>>) {
        let Ok(entries) = std::fs::read_dir(root) else { return };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                if let (Some(folder), true) = (path.file_name(), depth > 1) {
                    above.push(folder.to_string_lossy().into_owned());
                    walk(&path, above, depth - 1, found);
                    above.pop();
                }
            } else if path.extension().is_some_and(|extension| extension == "md") {
                if let Some(stem) = path.file_stem() {
                    let mut parts = above.clone();
                    parts.push(stem.to_string_lossy().into_owned());
                    found.push(parts);
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(root, &mut Vec::new(), depth, &mut found);
    found
}
