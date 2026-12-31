//! Le processus Python de Kokoro et ses tubes : une phrase par ligne, une réponse par ligne.

use std::io;
use std::path::Path;
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

pub enum Fault {
    Spawn(io::Error),
    NoInput,
    NoOutput,
}

/// Lâcher le processus le tue.
pub struct Process {
    child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

impl Process {
    pub fn start(python: &Path, script: &str, model: &Path, voices: &Path, voice: &str) -> Result<Self, Fault> {
        let mut command = Command::new(python);
        command
            // Mode UTF-8 : sous Windows, stdin et stdout suivraient sinon la page de code
            // locale (cp1252) — accents écorchés à l'aller, réponses non UTF-8 au retour.
            .args(["-X", "utf8", "-c"])
            .arg(script)
            .arg(model)
            .arg(voices)
            .arg(voice)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Les traces de Kokoro (chargement, erreurs) restent visibles dans le terminal.
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command.spawn().map_err(Fault::Spawn)?;
        let input = child.stdin.take().ok_or(Fault::NoInput)?;
        let output = child.stdout.take().ok_or(Fault::NoOutput)?;
        Ok(Self { child, input, output: BufReader::new(output).lines() })
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub async fn send(&mut self, line: &str) -> io::Result<()> {
        self.input.write_all(format!("{line}\n").as_bytes()).await?;
        self.input.flush().await
    }

    /// La ligne suivante ; `None` : le processus est sorti.
    pub async fn reply(&mut self) -> io::Result<Option<String>> {
        self.output.next_line().await
    }

    #[cfg(all(test, unix))]
    pub async fn kill(&mut self) -> io::Result<()> {
        self.child.kill().await
    }
}
