//! Ce que les décisions lisent sur le disque : la configuration du modèle, et le code d’un module.

use std::path::Path;

pub(in crate::ai) fn config_text(dir: &Path, name: &str) -> std::io::Result<String> {
    std::fs::read_to_string(dir.join(name))
}

/// Un fichier de `dir`, à `depth` dossiers au plus, d’une de ces extensions et d’au plus `limit` octets, cite-t-il
/// `word` ? Les fichiers et dossiers cachés et les dossiers `skipped` sont laissés.
pub(in crate::ai) fn some_code_mentions(dir: &Path, depth: usize, extensions: &[&str], skipped: &str, limit: u64, word: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|entry| {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == skipped {
            return false;
        }
        if path.is_dir() {
            return depth > 0 && some_code_mentions(&path, depth - 1, extensions, skipped, limit, word);
        }
        let code = path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| extensions.contains(&ext));
        code && entry.metadata().is_ok_and(|meta| meta.len() <= limit) && std::fs::read_to_string(&path).is_ok_and(|text| text.contains(word))
    })
}
