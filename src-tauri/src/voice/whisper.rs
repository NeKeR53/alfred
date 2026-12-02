//! STT local : `whisper-server` (whisper.cpp) lancé en sous-process, qui garde le modèle
//! chargé, et le client qui lui envoie l'audio.
//!
//! Vérifié avec whisper.cpp 1.9.4 (Homebrew) : `GET /health` répond 200 une fois le
//! modèle chargé ; `POST /inference` prend un multipart (`file`, `language`,
//! `response_format=json`, `temperature`) et rend `{"text": "..."}` ou `{"error": "..."}`.

use crate::voice::audio;
use crate::voice::http::{self, Multipart};
use crate::voice::stt::{BoxFuture, Transcriber};
use crate::voice::{VoiceConfig, VoiceError};
use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout, Instant};

/// Un gros modèle lu à froid depuis le disque peut demander plusieurs secondes.
const READY_TIMEOUT: Duration = Duration::from_secs(120);
const READY_POLL: Duration = Duration::from_millis(100);
/// Délai laissé à `whisper-server` pour sortir après SIGTERM avant d'être tué.
#[cfg(unix)]
const GRACE: Duration = Duration::from_secs(2);
/// Garde-fou d'une requête : le large-v3-turbo transcrit 30 s d'audio en ~1 s sur M5 Pro.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Lignes de stderr gardées pour expliquer un échec de démarrage.
const STDERR_TAIL: usize = 20;

/// Cœurs donnés à whisper.cpp quand il calcule sur le processeur (4 par défaut) : la moitié des cœurs logiques, qui
/// approche les cœurs physiques, entre 4 et 8. Au-delà, la mémoire limite et le reste de l'ordinateur ralentit.
fn threads() -> usize {
    let logical = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
    (logical / 2).clamp(4, 8)
}

/// Un `whisper-server` en cours d'exécution, sur un port libre de la boucle locale.
/// Lâcher la valeur tue le process ; [`WhisperServer::shutdown`] l'arrête proprement.
pub struct WhisperServer {
    child: Child,
    addr: SocketAddr,
    stderr: Arc<Mutex<VecDeque<String>>>,
}

impl WhisperServer {
    /// Lance le serveur avec le modèle configuré et attend qu'il soit prêt.
    pub async fn start(config: &VoiceConfig) -> Result<Self, VoiceError> {
        config.check()?;
        let port = free_port()?;
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        // La garde démarre toujours : un binaire absent se signale donc ici.
        let program = find_server(config)?;
        let mut command = watched(std::process::id(), program.as_os_str());
        command
            .arg("--model")
            .arg(&config.whisper_model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--language", &config.language])
            .args(["--threads", &threads().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|source| VoiceError::Spawn {
            program: config.whisper_server.display().to_string(),
            source,
        })?;
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        let sink = Arc::clone(&stderr);
        let pipe = child.stderr.take().expect("stderr est redirigé");
        tokio::spawn(async move {
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut tail = sink.lock().expect("verrou stderr empoisonné");
                if tail.len() == STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        });
        let mut server = Self {
            child,
            addr,
            stderr,
        };
        server.wait_ready().await?;
        Ok(server)
    }

    /// Client prêt à transcrire avec ce serveur.
    pub fn client(&self, language: &str) -> WhisperClient {
        WhisperClient::new(self.addr, language)
    }

    async fn wait_ready(&mut self) -> Result<(), VoiceError> {
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                // Laisse au lecteur de stderr le temps de récupérer les dernières lignes.
                sleep(Duration::from_millis(50)).await;
                return Err(VoiceError::ServerStart(format!(
                    "sorti ({status}) : {}",
                    self.stderr_tail()
                )));
            }
            if let Ok(Ok(response)) =
                timeout(READY_POLL, http::request(self.addr, "GET", "/health", None)).await
            {
                if response.status == 200 {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                return Err(VoiceError::ServerStart(format!(
                    "pas prêt après {} s : {}",
                    READY_TIMEOUT.as_secs(),
                    self.stderr_tail()
                )));
            }
            sleep(READY_POLL).await;
        }
    }

    /// Le serveur est-il sorti ? Attend jusqu'à `within` (la garde `sh` remarque la sortie au plus une seconde
    /// après). Rend le statut et les dernières lignes de son journal.
    async fn exited(&mut self, within: Duration) -> Option<String> {
        let deadline = Instant::now() + within;
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                sleep(Duration::from_millis(50)).await;
                let tail = self.stderr_tail();
                return Some(if tail.is_empty() { status.to_string() } else { format!("{status} : {tail}") });
            }
            if Instant::now() >= deadline {
                return None;
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    fn stderr_tail(&self) -> String {
        let tail = self.stderr.lock().expect("verrou stderr empoisonné");
        tail.iter()
            .filter(|line| !line.trim().is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" | ")
    }

    /// SIGTERM, puis SIGKILL si le process traîne.
    #[cfg(unix)]
    pub async fn shutdown(mut self) {
        signal_group(&self.child, libc::SIGTERM);
        if timeout(GRACE, self.child.wait()).await.is_err() {
            signal_group(&self.child, libc::SIGKILL);
            let _ = self.child.wait().await;
        }
    }
    #[cfg(windows)]
    pub async fn shutdown(mut self) {
        let _ = self.child.kill().await;
    }
}

impl Drop for WhisperServer {
    fn drop(&mut self) {
        // Sans effet après `shutdown` : le groupe n'existe plus.
        #[cfg(unix)]
        signal_group(&self.child, libc::SIGKILL);
        #[cfg(windows)]
        {
            let _ = self.child.start_kill();
        }
    }
}

/// Envoie un signal au groupe du serveur : la garde et `whisper-server`.
#[cfg(unix)]
fn signal_group(child: &Child, signal: i32) {
    if let Some(pid) = child.id() {
        // SAFETY : kill ne touche à aucune mémoire ; au pire le groupe a disparu.
        unsafe {
            libc::kill(-(pid as i32), signal);
        }
    }
}

/// Ce qu'il faut installer quand `whisper-server` est introuvable.
pub const SERVER_INSTALL: &str = if cfg!(target_os = "macos") {
    "installez whisper.cpp avec « brew install whisper-cpp » dans le Terminal, puis réessayez"
} else if cfg!(windows) {
    "téléchargez whisper-bin-x64.zip sur github.com/ggml-org/whisper.cpp (Releases), décompressez-le et indiquez son whisper-server.exe dans Réglages, onglet Voix, Serveur whisper.cpp"
} else {
    "installez whisper.cpp (programme whisper-server) avec le gestionnaire de paquets, ou indiquez son chemin dans Réglages, onglet Voix"
};

/// Le programme `whisper-server` des réglages : tel quel s'il a un dossier, sinon cherché dans le `PATH` du
/// terminal et les dossiers usuels (Homebrew…), qu'une application ouverte depuis le Dock ou le menu Démarrer
/// n'hérite pas.
pub fn find_server(config: &VoiceConfig) -> Result<std::path::PathBuf, VoiceError> {
    locate(&config.whisper_server).map_err(|_| {
        let program = &config.whisper_server;
        let named = if program.components().count() > 1 {
            format!("{} est introuvable", program.display())
        } else {
            format!("{} (whisper.cpp) est introuvable", program.display())
        };
        VoiceError::ServerMissing(format!("{named} : {SERVER_INSTALL}"))
    })
}

fn search_dirs() -> Vec<std::path::PathBuf> {
    std::env::split_paths(crate::agents::search_path()).collect()
}

/// Chemin du binaire : tel quel s'il contient un `/`, sinon cherché dans le chemin de recherche.
#[cfg(unix)]
fn locate(program: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runnable = |path: &std::path::Path| {
        path.metadata()
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    };
    let found = if program.components().count() > 1 {
        runnable(program).then(|| program.to_path_buf())
    } else {
        search_dirs()
            .into_iter()
            .map(|dir| dir.join(program))
            .find(|candidate| runnable(candidate))
    };
    found.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
}

#[cfg(windows)]
fn locate(program: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let candidates = |p: std::path::PathBuf| {
        if p.extension().is_none() {
            vec![p.with_extension("exe"), p]
        } else {
            vec![p]
        }
    };
    let paths: Vec<_> = if program.components().count() > 1 {
        candidates(program.to_path_buf())
    } else {
        search_dirs()
            .into_iter()
            .flat_map(|dir| candidates(dir.join(program)))
            .collect()
    };
    paths
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| std::io::ErrorKind::NotFound.into())
}

#[cfg(windows)]
fn watched(_parent: u32, program: &std::ffi::OsStr) -> Command {
    let mut command = Command::new(program);
    command.kill_on_drop(true).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command
}

/// Lance `program` sous une garde `sh` qui le termine dès que `parent` disparaît, même
/// tué par SIGKILL (macOS n'a pas d'équivalent à `PR_SET_PDEATHSIG`). Sans elle, une app
/// tuée net laisserait `whisper-server` orphelin, avec le modèle en mémoire. Garde et
/// serveur forment un groupe de process à part, arrêté d'un coup par [`signal_group`].
/// La garde rend le statut du serveur ; les arguments s'ajoutent à la commande rendue.
#[cfg(unix)]
fn watched(parent: u32, program: &std::ffi::OsStr) -> Command {
    const GUARD: &str = r#"parent=$1; shift
"$@" &
child=$!
while kill -0 "$parent" 2>/dev/null && kill -0 "$child" 2>/dev/null; do sleep 1; done
kill "$child" 2>/dev/null
wait "$child""#;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", GUARD, "alfred-whisper-guard"])
        .arg(parent.to_string())
        .arg(program)
        .process_group(0);
    command
}

#[cfg(all(test, unix))]
mod guard_tests {
    use super::*;

    /// Le groupe de process `pgid` existe-t-il encore ?
    fn alive(pgid: i32) -> bool {
        // SAFETY : signal 0, simple test d'existence.
        unsafe { libc::kill(-pgid, 0) == 0 }
    }

    #[tokio::test]
    async fn the_server_dies_with_its_parent_even_when_killed() {
        // Un faux parent, qu'on tue net.
        let mut parent = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let mut guarded = watched(parent.id(), std::ffi::OsStr::new("sleep"))
            .arg("60")
            .spawn()
            .unwrap();
        let pgid = guarded.id().unwrap() as i32;
        sleep(Duration::from_millis(300)).await;
        assert!(alive(pgid));

        parent.kill().unwrap();
        parent.wait().unwrap();
        timeout(Duration::from_secs(5), guarded.wait())
            .await
            .expect("la garde n'a pas réagi à la mort du parent")
            .unwrap();
        sleep(Duration::from_millis(100)).await;
        assert!(!alive(pgid), "le serveur a survécu à son parent");
    }

    #[tokio::test]
    async fn the_guard_reports_the_server_exit() {
        let mut guarded = watched(std::process::id(), std::ffi::OsStr::new("sh"))
            .args(["-c", "exit 3"])
            .spawn()
            .unwrap();
        let status = timeout(Duration::from_secs(5), guarded.wait())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status.code(), Some(3));
    }
}

/// Port TCP libre sur la boucle locale, au moment de l'appel.
fn free_port() -> Result<u16, VoiceError> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map(|addr| addr.port())
        .map_err(|error| VoiceError::ServerStart(format!("aucun port local libre : {error}")))
}

/// Client de `whisper-server` : un WAV 16 kHz mono par requête.
#[derive(Debug, Clone)]
pub struct WhisperClient {
    addr: SocketAddr,
    language: String,
    /// Texte soufflé au décodeur (`prompt`) : les noms propres à écrire juste.
    prompt: Option<String>,
}

impl WhisperClient {
    pub fn new(addr: SocketAddr, language: &str) -> Self {
        Self {
            addr,
            language: language.to_string(),
            prompt: None,
        }
    }

    /// Souffle `prompt` à Whisper ; vide, rien n'est soufflé.
    pub fn with_prompt(mut self, prompt: &str) -> Self {
        self.prompt = Some(prompt.trim().to_string()).filter(|p| !p.is_empty());
        self
    }

    async fn post(&self, samples: Vec<f32>) -> Result<String, VoiceError> {
        self.send(&samples)
            .await?
            .map_err(|error| VoiceError::Transcription(error.to_string()))
    }

    /// Envoie l'audio. L'erreur intérieure est celle de la connexion (serveur tombé, connexion coupée) : elle
    /// laisse le temps de relancer le serveur et de réessayer.
    async fn send(&self, samples: &[f32]) -> Result<std::io::Result<String>, VoiceError> {
        let wav = audio::encode_wav(&audio::pad_for_whisper(samples));
        let (content_type, body) = inference_body(&self.language, self.prompt.as_deref(), &wav);
        let response = timeout(
            REQUEST_TIMEOUT,
            http::request(
                self.addr,
                "POST",
                "/inference",
                Some((&content_type, &body)),
            ),
        )
        .await
        .map_err(|_| {
            VoiceError::Transcription(format!("pas de réponse en {} s", REQUEST_TIMEOUT.as_secs()))
        })?;
        match response {
            Ok(response) => parse_inference(response.status, &response.body).map(Ok),
            Err(error) => Ok(Err(error)),
        }
    }
}

impl Transcriber for WhisperClient {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        Box::pin(self.post(samples))
    }
}

/// `whisper-server` lancé à la première transcription, puis gardé : le modèle reste chargé. Un serveur tombé
/// (plantage, mémoire épuisée, processus tué) est relancé : avant chaque envoi, et quand la connexion est coupée en
/// pleine transcription, qui est alors refaite une fois.
pub struct LazyWhisper {
    config: VoiceConfig,
    server: tokio::sync::Mutex<Option<(WhisperServer, WhisperClient)>>,
    /// Arrêté pour de bon (changement de réglages) : plus aucune relance.
    closed: std::sync::atomic::AtomicBool,
}

/// Ce qu'il faut faire quand `whisper-server` tombe pendant la transcription.
const SERVER_CRASH_ADVICE: &str = "Alfred le relance à la prochaine dictée ; si cela se reproduit, choisissez un \
niveau de Whisper plus léger dans Réglages, onglet Voix, ou téléchargez à nouveau le modèle";

impl LazyWhisper {
    pub fn new(config: VoiceConfig) -> Self {
        Self {
            config,
            server: tokio::sync::Mutex::new(None),
            closed: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Le client du serveur, lancé s'il ne tourne pas encore ou s'il est tombé. Deux appels simultanés
    /// attendent le même démarrage.
    pub async fn ready(&self) -> Result<WhisperClient, VoiceError> {
        let mut server = self.server.lock().await;
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(VoiceError::Closed);
        }
        if let Some((running, client)) = server.as_mut() {
            match running.exited(Duration::ZERO).await {
                None => return Ok(client.clone()),
                Some(reason) => {
                    log::warn!("whisper-server s'est arrêté ({reason}) : il est relancé");
                    *server = None;
                }
            }
        }
        let started = WhisperServer::start(&self.config).await?;
        // Le nom à reconnaître, soufflé à Whisper pour qu'il l'écrive juste.
        let client = started.client(&self.config.language).with_prompt("Alfred");
        *server = Some((started, client.clone()));
        Ok(client)
    }

    /// Connexion coupée par le serveur de `client` : s'il est sorti, il est oublié (le prochain envoi le
    /// relance) et la raison est rendue. Sinon, `None`.
    async fn forget_if_dead(&self, client: &WhisperClient) -> Option<String> {
        let mut server = self.server.lock().await;
        let (running, current) = server.as_mut()?;
        if current.addr != client.addr {
            // Déjà remplacé par un autre envoi.
            return Some("relancé entre-temps".into());
        }
        let reason = running.exited(Duration::from_millis(1500)).await?;
        log::warn!("whisper-server s'est arrêté pendant une transcription ({reason})");
        *server = None;
        Some(reason)
    }

    async fn transcribe_samples(&self, samples: Vec<f32>) -> Result<String, VoiceError> {
        // Connexion coupée : le serveur est relancé s'il est tombé, et la transcription refaite une fois.
        let client = self.ready().await?;
        if let Ok(text) = client.send(&samples).await? {
            return Ok(text);
        }
        self.forget_if_dead(&client).await;
        let client = self.ready().await?;
        let error = match client.send(&samples).await? {
            Ok(text) => return Ok(text),
            Err(error) => error,
        };
        // Encore coupé : la prochaine dictée repart d'un serveur neuf.
        let message = match self.forget_if_dead(&client).await {
            Some(reason) => format!("whisper-server s'est arrêté pendant la transcription ({reason}). {SERVER_CRASH_ADVICE}"),
            None => {
                if let Some((running, _)) = self.server.lock().await.take() {
                    running.shutdown().await;
                }
                format!("whisper-server a coupé la connexion ({error}). {SERVER_CRASH_ADVICE}")
            }
        };
        Err(VoiceError::Transcription(message))
    }

    pub async fn shutdown(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some((server, _)) = self.server.lock().await.take() {
            server.shutdown().await;
        }
    }
}

impl Transcriber for LazyWhisper {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        Box::pin(self.transcribe_samples(samples))
    }
}

fn inference_body(language: &str, prompt: Option<&str>, wav: &[u8]) -> (String, Vec<u8>) {
    let mut body = Multipart::new()
        .text("language", language)
        .text("response_format", "json")
        // Décodage glouton : déterministe, et le plus rapide pour les partielles.
        .text("temperature", "0.0");
    if let Some(prompt) = prompt {
        body = body.text("prompt", prompt);
    }
    body.file("file", "audio.wav", "audio/wav", wav).finish()
}

fn parse_inference(status: u16, body: &[u8]) -> Result<String, VoiceError> {
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| {
        VoiceError::Transcription(format!(
            "réponse illisible (HTTP {status}) : {}",
            String::from_utf8_lossy(body)
        ))
    })?;
    if let Some(error) = value.get("error").and_then(|error| error.as_str()) {
        return Err(VoiceError::Transcription(error.to_string()));
    }
    match value.get("text").and_then(|text| text.as_str()) {
        Some(text) if status == 200 => Ok(clean_transcript(text)),
        _ => Err(VoiceError::Transcription(format!(
            "réponse inattendue (HTTP {status}) : {value}"
        ))),
    }
}

/// Retire les annotations de Whisper (`[BLANK_AUDIO]`, `[Musique]`…) et normalise les
/// espaces : il ne reste que ce qui a été dit.
fn clean_transcript(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => kept.push(c),
            _ => {}
        }
    }
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inference_request_carries_language_and_wav() {
        let wav = audio::encode_wav(&[0.0; 16]);
        let (content_type, body) = inference_body("fr", None, &wav);
        let boundary = content_type
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"language\"\r\n\r\nfr\r\n"));
        assert!(text.contains("name=\"response_format\"\r\n\r\njson\r\n"));
        assert!(text.contains("name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav"));
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
        let start = body.windows(4).position(|w| w == b"RIFF").unwrap();
        assert_eq!(&body[start..start + wav.len()], &wav[..]);
        assert!(!text.contains("name=\"prompt\""));
        let (_, body) = inference_body("fr", Some("Argos"), &wav);
        assert!(String::from_utf8_lossy(&body).contains("name=\"prompt\"\r\n\r\nArgos\r\n"));
    }

    #[test]
    fn inference_responses_are_interpreted() {
        assert_eq!(
            parse_inference(200, br#"{"text":" Bonjour,\n tout le monde.\n"}"#).unwrap(),
            "Bonjour, tout le monde."
        );
        assert!(matches!(
            parse_inference(200, br#"{"error":"failed to read audio"}"#),
            Err(VoiceError::Transcription(message)) if message == "failed to read audio"
        ));
        assert!(parse_inference(500, b"<html>").is_err());
    }

    #[test]
    fn whisper_annotations_are_removed() {
        assert_eq!(clean_transcript(" [BLANK_AUDIO]\n"), "");
        assert_eq!(
            clean_transcript(" [Musique] Bonjour  à tous [rires] !"),
            "Bonjour à tous !"
        );
    }

    #[tokio::test]
    async fn a_missing_binary_is_reported_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("model.bin");
        std::fs::write(&model, b"ggml").unwrap();
        let mut config = VoiceConfig {
            whisper_model: model.clone(),
            ..VoiceConfig::default()
        };
        config.whisper_server = dir.path().join("pas-de-serveur");
        match WhisperServer::start(&config).await {
            Err(VoiceError::ServerMissing(message)) => {
                assert!(message.contains("pas-de-serveur est introuvable"), "{message}");
                assert!(message.contains(SERVER_INSTALL), "{message}");
            }
            Err(other) => panic!("erreur inattendue : {other}"),
            Ok(_) => panic!("aucun serveur ne devrait démarrer"),
        }
        config.whisper_server = "whisper-server-absent".into();
        let message = find_server(&config).unwrap_err().to_string();
        assert!(message.starts_with("whisper-server-absent (whisper.cpp) est introuvable : "), "{message}");
    }

    /// Faux `whisper-server` en Python : `/health` répond, et `/inference` fait tomber le serveur (sortie brutale en
    /// pleine requête, comme un plantage) tant que le fichier `crashes` contient un nombre positif.
    #[cfg(unix)]
    fn fake_server(dir: &std::path::Path, crashes: u32) -> VoiceConfig {
        let model = dir.join("model.bin");
        std::fs::write(&model, b"ggml").unwrap();
        std::fs::write(dir.join("crashes"), crashes.to_string()).unwrap();
        let script = dir.join("faux-serveur");
        std::fs::write(
            &script,
            format!(
                r#"#!/usr/bin/env python3
import http.server, os, sys
port = int(sys.argv[sys.argv.index("--port") + 1])
counter = {counter:?}
with open(counter + ".starts", "a") as f:
    f.write("x")
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.end_headers(); self.wfile.write(b"{{}}")
    def do_POST(self):
        left = int(open(counter).read())
        if left > 0:
            open(counter, "w").write(str(left - 1))
            sys.stderr.write("GGML_ASSERT: plantage simulé\n"); sys.stderr.flush()
            os._exit(134)
        self.rfile.read(int(self.headers["Content-Length"]))
        body = b'{{"text": " Bonjour."}}'
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers(); self.wfile.write(body)
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
"#,
                counter = dir.join("crashes").display().to_string()
            ),
        )
        .unwrap();
        let mut permissions = std::fs::metadata(&script).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        std::fs::set_permissions(&script, permissions).unwrap();
        VoiceConfig {
            whisper_model: model,
            whisper_server: script,
            ..VoiceConfig::default()
        }
    }

    /// Un serveur tombé en pleine transcription est relancé, et la transcription refaite.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_dies_during_a_transcription_is_restarted() {
        let dir = tempfile::tempdir().unwrap();
        let whisper = LazyWhisper::new(fake_server(dir.path(), 1));
        let text = whisper.transcribe(vec![0.0; 1600]).await.unwrap();
        assert_eq!(text, "Bonjour.");
        assert_eq!(std::fs::read_to_string(dir.path().join("crashes.starts")).unwrap(), "xx");
        // Le serveur relancé sert la suite, sans nouveau démarrage.
        assert_eq!(whisper.transcribe(vec![0.0; 1600]).await.unwrap(), "Bonjour.");
        assert_eq!(std::fs::read_to_string(dir.path().join("crashes.starts")).unwrap(), "xx");
        whisper.shutdown().await;
        assert!(matches!(whisper.ready().await, Err(VoiceError::Closed)));
    }

    /// Un serveur qui retombe : le message dit pourquoi (son journal) et quoi faire ; la dictée suivante repart
    /// d'un serveur neuf.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_keeps_dying_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let whisper = LazyWhisper::new(fake_server(dir.path(), 2));
        let message = whisper.transcribe(vec![0.0; 1600]).await.unwrap_err().to_string();
        assert!(message.starts_with("transcription impossible : whisper-server s'est arrêté pendant la transcription"), "{message}");
        assert!(message.contains("GGML_ASSERT: plantage simulé"), "{message}");
        assert!(message.contains("niveau de Whisper plus léger"), "{message}");
        assert_eq!(whisper.transcribe(vec![0.0; 1600]).await.unwrap(), "Bonjour.");
        assert_eq!(std::fs::read_to_string(dir.path().join("crashes.starts")).unwrap(), "xxx");
        whisper.shutdown().await;
    }

    /// Un serveur tombé entre deux dictées est relancé avant l'envoi.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_died_between_dictations_is_restarted_before_sending() {
        let dir = tempfile::tempdir().unwrap();
        let whisper = LazyWhisper::new(fake_server(dir.path(), 0));
        whisper.ready().await.unwrap();
        {
            let guard = whisper.server.lock().await;
            signal_group(&guard.as_ref().unwrap().0.child, libc::SIGKILL);
        }
        sleep(Duration::from_millis(300)).await;
        assert_eq!(whisper.transcribe(vec![0.0; 1600]).await.unwrap(), "Bonjour.");
        assert_eq!(std::fs::read_to_string(dir.path().join("crashes.starts")).unwrap(), "xx");
        whisper.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_dies_at_startup_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("model.bin");
        std::fs::write(&model, b"ggml").unwrap();
        let script = dir.path().join("faux-serveur");
        std::fs::write(&script, "#!/bin/sh\necho 'modèle corrompu' >&2\nexit 3\n").unwrap();
        let mut permissions = std::fs::metadata(&script).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        std::fs::set_permissions(&script, permissions).unwrap();
        let mut config = VoiceConfig {
            whisper_model: model.clone(),
            ..VoiceConfig::default()
        };
        config.whisper_server = script;
        match WhisperServer::start(&config).await {
            Err(VoiceError::ServerStart(message)) => {
                assert!(message.contains("modèle corrompu"), "{message}")
            }
            Err(other) => panic!("erreur inattendue : {other}"),
            Ok(_) => panic!("le faux serveur ne devrait pas être prêt"),
        }
    }
}
