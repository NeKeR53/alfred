//! La voix du système : `say` sur macOS, SAPI (PowerShell) sous Windows.

use std::future::Future;
use std::io;
use std::process::{Output, Stdio};

use tokio::process::Command;

/// La liste des voix, telle que le système l’écrit ; vide sur un système sans liste.
pub async fn installed() -> io::Result<Vec<u8>> {
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("say").args(["-v", "?"]).output().await?;
        Ok(output.stdout)
    }
    #[cfg(windows)]
    {
        const SCRIPT: &str = "Add-Type -AssemblyName System.Speech; \
            (New-Object System.Speech.Synthesis.SpeechSynthesizer).GetInstalledVoices() | \
            ForEach-Object { $v = $_.VoiceInfo; [pscustomobject]@{ id = $v.Name; label = \"$($v.Name) ($($v.Gender), $($v.Age))\"; language = $v.Culture.Name } } | \
            ConvertTo-Json -Compress";
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .creation_flags(0x0800_0000)
            .output()
            .await?;
        Ok(output.stdout)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Ok(Vec::new())
    }
}

/// Dit une phrase : le programme lancé, et sa fin. Lâcher le futur tue le processus : le son s'arrête aussitôt.
/// `rate` : mots par minute, 0 pour le débit de la voix.
pub fn say(voice: &str, rate: u32, text: &str) -> (&'static str, impl Future<Output = io::Result<Output>> + Send + use<>) {
    let (program, mut command) = command(voice, rate, text);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    (program, async move { command.output().await })
}

#[cfg(target_os = "macos")]
fn command(voice: &str, rate: u32, text: &str) -> (&'static str, Command) {
    let mut command = Command::new("say");
    if !voice.is_empty() {
        command.args(["-v", voice]);
    }
    if rate > 0 {
        command.args(["-r", &rate.to_string()]);
    }
    // `--` : un texte qui commence par un tiret n'est pas pris pour une option.
    command.args(["--", text]);
    ("say", command)
}

#[cfg(windows)]
fn command(voice: &str, rate: u32, text: &str) -> (&'static str, Command) {
    // Texte et voix passent par l'environnement : rien n'est interprété par PowerShell.
    const SCRIPT: &str = "Add-Type -AssemblyName System.Speech; \
        $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        if ($env:ALFRED_VOICE) { $s.SelectVoice($env:ALFRED_VOICE) } \
        else { try { $s.SelectVoiceByHints('Male', 'Senior') } catch {} }; \
        if ($env:ALFRED_RATE) { $s.Rate = [int]$env:ALFRED_RATE }; \
        $s.Speak($env:ALFRED_SPEECH)";
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("ALFRED_SPEECH", text)
        .env("ALFRED_VOICE", voice)
        // SAPI : de -10 à 10, 0 valant environ 180 mots par minute.
        .env("ALFRED_RATE", if rate > 0 { ((rate as i32 - 180) / 20).clamp(-10, 10).to_string() } else { String::new() })
        .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    ("powershell.exe", command)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn command(voice: &str, rate: u32, text: &str) -> (&'static str, Command) {
    let mut command = Command::new("spd-say");
    command.arg("--wait");
    if rate > 0 {
        command.args(["--rate", &((rate as i32 - 180) / 2).clamp(-100, 100).to_string()]);
    }
    if !voice.is_empty() {
        command.args(["--synthesis-voice", voice]);
    }
    command.args(["--", text]);
    ("spd-say", command)
}
