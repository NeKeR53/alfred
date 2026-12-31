//! Une commande du poste qui produit un secret : lancée par le shell, sans entrée, sorties gardées.

use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;

/// `None` : pas de réponse dans le délai.
pub(in crate::agents) async fn run_in_shell(cwd: &Path, command: &str, wait: Duration) -> Option<std::io::Result<Output>> {
    let mut process = if cfg!(windows) {
        let mut process = tokio::process::Command::new("cmd");
        process.args(["/C", command]);
        process
    } else {
        let mut process = tokio::process::Command::new("/bin/sh");
        process.args(["-c", command]);
        process
    };
    // Sous Windows, `cmd` sans fenêtre de console.
    #[cfg(windows)]
    process.creation_flags(0x0800_0000);
    process
        .current_dir(cwd)
        .env("PATH", super::programs::search_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    tokio::time::timeout(wait, process.output()).await.ok()
}
