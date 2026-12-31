//! Le processus de dictée (`stt_worker`) et ses tubes.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines, Split};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};

/// Le processus lui-même : le lâcher le tue.
pub struct Running(Child);

impl Running {
    pub async fn kill(&mut self) -> io::Result<()> {
        self.0.kill().await
    }
}

pub struct Input(ChildStdin);

impl Input {
    pub async fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes).await?;
        self.0.flush().await
    }
}

pub struct Replies(Lines<BufReader<ChildStdout>>);

impl Replies {
    /// La ligne suivante ; `None` : le processus est sorti.
    pub async fn next(&mut self) -> io::Result<Option<String>> {
        self.0.next_line().await
    }
}

/// Le journal du moteur, ligne à ligne (octets : il n’est pas toujours de l’UTF-8).
pub struct Log(Split<BufReader<ChildStderr>>);

impl Log {
    pub async fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        self.0.next_segment().await
    }
}

pub fn start(program: &Path, args: &[OsString], model: &Path, cpu_only: bool) -> io::Result<(Running, Input, Replies, Log)> {
    let mut command = Command::new(program);
    command
        .args(args)
        .arg(model)
        .arg(if cpu_only { "cpu" } else { "gpu" })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = command.spawn()?;
    let input = child.stdin.take().expect("stdin est redirigé");
    let output = child.stdout.take().expect("stdout est redirigé");
    let log = child.stderr.take().expect("stderr est redirigé");
    Ok((Running(child), Input(input), Replies(BufReader::new(output).lines()), Log(BufReader::new(log).split(b'\n'))))
}
