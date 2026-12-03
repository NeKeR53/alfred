//! Sortie d’une commande de fond, dans le fichier où le harnais l’écrit (Claude Code, OpenCode). L’interface ne donne
//! que l’identifiant de la tâche : le chemin vient du harnais et porte cet identifiant.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Fin de la sortie montrée : une commande bavarde (un serveur) ne charge pas l’interface.
const MAX_TAIL: u64 = 24 * 1024;

/// Fichier de sortie de la tâche `id`, s’il en a la forme : chemin absolu, nommé d’après la tâche.
pub(super) fn output_file(id: &str, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    let named = path.file_stem().and_then(|name| name.to_str()) == Some(id);
    let kind = matches!(path.extension().and_then(|extension| extension.to_str()), Some("output" | "out"));
    (path.is_absolute() && named && kind).then(|| path.to_owned())
}

/// Attente la plus longue d’un changement, et pas entre deux regards sur la taille du fichier.
const WAIT: Duration = Duration::from_secs(25);
const LOOK: Duration = Duration::from_millis(700);

/// Fin de la sortie et taille du fichier, dès que cette taille n’est plus `known` (tout de suite sans elle).
pub(super) async fn changed(path: PathBuf, known: Option<u64>) -> std::io::Result<(String, u64)> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let size = tokio::fs::metadata(&path).await?.len();
        if known != Some(size) || tokio::time::Instant::now() >= deadline {
            let text = tokio::task::spawn_blocking(move || tail(&path)).await.map_err(std::io::Error::other)??;
            return Ok((text, size));
        }
        tokio::time::sleep(LOOK).await;
    }
}

/// Fin du fichier, sans séquences de couleur. Bloquant : hors du fil principal.
pub(super) fn tail(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let start = size.saturating_sub(MAX_TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(MAX_TAIL).read_to_end(&mut bytes)?;
    let text = plain(&String::from_utf8_lossy(&bytes));
    // Coupé au milieu d’une ligne : elle n’est pas montrée à moitié.
    Ok(match (start > 0, text.find('\n')) {
        (true, Some(end)) => format!("…\n{}", &text[end + 1..]),
        _ => text,
    })
}

/// Texte sans séquences d’échappement du terminal (`ESC [ … lettre`).
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next_if_eq(&'[').is_some() {
                for code in chars.by_ref() {
                    if ('@'..='~').contains(&code) {
                        break;
                    }
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_file_of_the_task_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b1.output");
        assert_eq!(output_file("b1", path.to_str().unwrap()).as_deref(), Some(path.as_path()));
        assert_eq!(output_file("b2", path.to_str().unwrap()), None);
        assert_eq!(output_file("b1", "b1.output"), None);
        assert_eq!(output_file("b1", dir.path().join("b1.env").to_str().unwrap()), None);
    }

    #[tokio::test]
    async fn a_known_output_answers_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b1.output");
        std::fs::write(&path, "a").unwrap();
        assert_eq!(changed(path.clone(), None).await.unwrap(), ("a".to_owned(), 1));
        let waiting = tokio::spawn(changed(path.clone(), Some(1)));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished());
        std::fs::write(&path, "ab").unwrap();
        assert_eq!(waiting.await.unwrap().unwrap(), ("ab".to_owned(), 2));
        assert!(changed(dir.path().join("absent.output"), None).await.is_err());
    }

    #[test]
    fn the_end_of_the_output_is_plain_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b1.output");
        std::fs::write(&path, "\u{1b}[32mprêt\u{1b}[0m\r\n").unwrap();
        assert_eq!(tail(&path).unwrap(), "prêt\n");
        std::fs::write(&path, "é ligne\n".repeat(20_000)).unwrap();
        let end = tail(&path).unwrap();
        assert!(end.len() as u64 <= MAX_TAIL + 8 && end.starts_with("…\né ligne\n"));
        assert!(tail(&dir.path().join("absent.output")).is_err());
    }
}
