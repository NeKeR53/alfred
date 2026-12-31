//! Le processus de la voix d’Alfred (`speech_worker`) et ses tubes : lignes JSON dans les deux sens.

use std::io;
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::voice::tts::QwenSettings;

pub enum Fault {
    Spawn(io::Error),
    NoInput,
    NoOutput,
}

/// Le processus lui-même : le lâcher le tue.
pub struct Running(#[allow(dead_code)] Child);

pub struct Input(ChildStdin);

impl Input {
    pub async fn send(&mut self, message: serde_json::Value) -> io::Result<()> {
        self.0.write_all(format!("{message}\n").as_bytes()).await?;
        self.0.flush().await
    }
}

pub struct Replies(Lines<BufReader<ChildStdout>>);

impl Replies {
    /// La ligne suivante ; `None` : le processus est sorti, ou son tube est illisible.
    pub async fn next(&mut self) -> Option<String> {
        self.0.next_line().await.ok().flatten()
    }
}

pub fn start(settings: &QwenSettings, cpu_only: bool) -> Result<(Running, Input, Replies), Fault> {
    let mut command = Command::new(&settings.program);
    command
        .arg(&settings.flag)
        .arg(&settings.talker)
        .arg(&settings.codec)
        .arg(&settings.reference)
        .arg(&settings.reference_text)
        .arg(&settings.language)
        .arg(if cpu_only { "cpu" } else { "gpu" })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = command.spawn().map_err(Fault::Spawn)?;
    let input = child.stdin.take().ok_or(Fault::NoInput)?;
    let output = child.stdout.take().ok_or(Fault::NoOutput)?;
    Ok((Running(child), Input(input), Replies(BufReader::new(output).lines())))
}
