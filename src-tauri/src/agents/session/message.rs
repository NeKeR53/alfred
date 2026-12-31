//! Le texte d’un message tel qu’il part au CLI, pièces jointes comprises.

use super::InputFile;

/// Texte remis au CLI pour un message qui n’a que des pièces jointes, faute de quoi Claude Code et Codex ignoraient un
/// texte vide.
pub const ATTACHMENTS_ONLY_TEXT: &str = "Analyse les fichiers joints.";

/// Texte remis au CLI : vide avec des pièces jointes, il devient la demande d’analyse.
pub fn message_text(text: &str, files: &[InputFile]) -> String {
    let text = text.trim();
    if text.is_empty() && !files.is_empty() {
        ATTACHMENTS_ONLY_TEXT.into()
    } else {
        text.into()
    }
}

/// Fichiers joints cités par leur chemin, pour un harnais qui les lit lui-même.
pub fn attached_list(files: &[&InputFile]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = files.iter().map(|file| format!("- {}", file.path)).collect();
    format!("\n\nFichiers joints :\n{}", lines.join("\n"))
}
