//! Synthèse vocale en streaming : une file qui reçoit le texte par fragments, prononce
//! chaque phrase dès qu'elle est complète, et se coupe net au barge-in.

use crate::voice::engine::VoiceEvent;
use crate::voice::sentences::SentenceSplitter;
use crate::voice::stt::BoxFuture;
use crate::voice::VoiceError;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{broadcast, mpsc};

/// Une voix à imiter : son enregistrement et ce qu’il dit (AP-169).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct VoiceRef {
    pub reference: PathBuf,
    pub text: String,
    /// Quand elle a été faite : refaite au même endroit avec le même texte, c’est une autre voix.
    #[serde(default)]
    pub made: i64,
}

impl VoiceRef {
    /// Son identifiant dans la bibliothèque : le nom de son fichier.
    fn id(&self) -> Option<&str> {
        self.reference.file_stem()?.to_str()
    }
}

/// La voix d’une phrase.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Voicing {
    /// Celle des réglages, celle du démarrage pour Qwen.
    #[default]
    Usual,
    Alfred,
    Computer,
    Kokoro,
    /// Une voix de la bibliothèque.
    Clone(VoiceRef),
}

/// Un backend de synthèse : `say` en local, ou plus tard une API.
pub trait Speaker: Send + Sync {
    /// Prononce `text` ; le futur se termine quand la phrase est dite. Lâcher le futur
    /// doit couper le son immédiatement : c'est ainsi que la file interrompt.
    fn speak(&self, text: String) -> BoxFuture<'static, Result<(), VoiceError>>;

    /// Phrase qui sera dite ensuite : un moteur lent la calcule d'avance, pendant que la
    /// précédente est dite. Sans effet par défaut.
    fn prepare_ahead(&self, _text: &str) {}

    /// Comme [`Self::speak`], avec la voix de cette phrase ; une synthèse qui n’en a qu’une l’ignore.
    fn speak_as(&self, text: String, _voicing: &Voicing) -> BoxFuture<'static, Result<(), VoiceError>> {
        self.speak(text)
    }

    fn prepare_as(&self, text: &str, _voicing: &Voicing) {
        self.prepare_ahead(text);
    }

    /// Joue aussi les phrases suivantes sur cette sortie (le micro de réunion, AP-13) ; `None` : la seule sortie par
    /// défaut. Rend `false` si la voix ne sait pas choisir sa sortie (seule la voix d'Alfred, Qwen, le sait).
    fn route(&self, _also: Option<&str>) -> bool {
        false
    }
}

/// La voix du système : `say` sur macOS, SAPI (PowerShell) sous Windows, `spd-say` ailleurs.
/// Un processus par phrase ; le tuer coupe le son.
#[derive(Debug, Clone)]
pub struct SystemSpeaker {
    voice: String,
    /// Mots par minute ; 0 : le débit de la voix.
    rate: u32,
}

impl SystemSpeaker {
    pub fn new(voice: &str, rate: u32) -> Self {
        Self {
            voice: voice.trim().to_string(),
            rate,
        }
    }

    fn command(&self, text: &str) -> (String, Command) {
        #[cfg(target_os = "macos")]
        {
            let mut command = Command::new("say");
            if !self.voice.is_empty() {
                command.args(["-v", &self.voice]);
            }
            if self.rate > 0 {
                command.args(["-r", &self.rate.to_string()]);
            }
            // `--` : un texte qui commence par un tiret n'est pas pris pour une option.
            command.args(["--", text]);
            ("say".into(), command)
        }
        #[cfg(windows)]
        {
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
                .env("ALFRED_VOICE", &self.voice)
                // SAPI : de -10 à 10, 0 valant environ 180 mots par minute.
                .env(
                    "ALFRED_RATE",
                    if self.rate > 0 {
                        ((self.rate as i32 - 180) / 20).clamp(-10, 10).to_string()
                    } else {
                        String::new()
                    },
                )
                .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            ("powershell.exe".into(), command)
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let mut command = Command::new("spd-say");
            command.arg("--wait");
            if self.rate > 0 {
                command.args([
                    "--rate",
                    &((self.rate as i32 - 180) / 2).clamp(-100, 100).to_string(),
                ]);
            }
            if !self.voice.is_empty() {
                command.args(["--synthesis-voice", &self.voice]);
            }
            command.args(["--", text]);
            ("spd-say".into(), command)
        }
    }
}

impl Speaker for SystemSpeaker {
    fn speak(&self, text: String) -> BoxFuture<'static, Result<(), VoiceError>> {
        let (program, mut command) = self.command(&text);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            // Le futur lâché tue le processus : le son s'arrête aussitôt.
            .kill_on_drop(true);
        Box::pin(async move {
            let output = command.output().await.map_err(|source| VoiceError::Spawn {
                program: program.clone(),
                source,
            })?;
            if output.status.success() {
                Ok(())
            } else {
                Err(VoiceError::Speech(crate::kernel::i18n::fr(format!(
                    "{program} a échoué ({}) : {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ))))
            }
        })
    }
}

/// Kokoro ONNX local. Un seul processus Python sert toute la session : le modèle de
/// 325 Mo n'est chargé qu'une fois, et chaque phrase lui est envoyée sur stdin. Lâcher le
/// futur d'une phrase coupe le processus (barge-in) ; la phrase suivante en relance un.
#[derive(Debug, Clone)]
pub struct KokoroSpeaker {
    python: PathBuf,
    model: PathBuf,
    voices: PathBuf,
    voice: String,
    /// Le processus entre deux phrases. Pris le temps d'une phrase, il est rendu ensuite.
    worker: Arc<StdMutex<Option<KokoroWorker>>>,
}

impl KokoroSpeaker {
    pub fn new(python: PathBuf, model: PathBuf, voices: PathBuf, voice: String) -> Self {
        Self {
            python,
            model,
            voices,
            voice,
            worker: Arc::new(StdMutex::new(None)),
        }
    }
}

/// Le processus Python de Kokoro et ses tubes.
pub struct KokoroWorker {
    child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

impl std::fmt::Debug for KokoroWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KokoroWorker")
            .field("pid", &self.child.id())
            .finish()
    }
}

impl KokoroWorker {
    async fn start(speaker: &KokoroSpeaker) -> Result<Self, VoiceError> {
        let program = speaker.python.display().to_string();
        let mut command = Command::new(&speaker.python);
        command
            // Mode UTF-8 : sous Windows, stdin et stdout suivraient sinon la page de code
            // locale (cp1252) — accents écorchés à l'aller, réponses non UTF-8 au retour.
            .args(["-X", "utf8", "-c"])
            .arg(include_str!("kokoro_worker.py"))
            .arg(&speaker.model)
            .arg(&speaker.voices)
            .arg(&speaker.voice)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Les traces de Kokoro (chargement, erreurs) restent visibles dans le terminal.
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command
            .spawn()
            .map_err(|source| VoiceError::Spawn { program, source })?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| VoiceError::Speech(crate::kernel::i18n::fr("entrée Kokoro indisponible").into()))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| VoiceError::Speech("sortie Kokoro indisponible".into()))?;
        Ok(Self {
            child,
            input,
            output: BufReader::new(output).lines(),
        })
    }

    /// Envoie une phrase et attend qu'elle soit dite. `Ok(Err(message))` : Kokoro n'a pas pu
    /// la dire, mais le processus reste utilisable. `Err` : le processus est à reprendre.
    async fn say(&mut self, sentence: &str) -> Result<Result<(), String>, VoiceError> {
        let io = |error: std::io::Error| VoiceError::Speech(format!("Kokoro : {error}"));
        // Une phrase tient sur une ligne : les retours à la ligne deviennent des espaces.
        let line = serde_json::to_string(&sentence.replace(['\n', '\r'], " "))
            .map_err(|e| VoiceError::Speech(e.to_string()))?;
        self.input
            .write_all(format!("{line}\n").as_bytes())
            .await
            .map_err(io)?;
        self.input.flush().await.map_err(io)?;
        let reply = self
            .output
            .next_line()
            .await
            .map_err(io)?
            .ok_or_else(|| VoiceError::Speech(crate::kernel::i18n::fr("Kokoro s'est arrêté").into()))?;
        Ok(match reply.strip_prefix("erreur ") {
            Some(message) => Err(message.to_string()),
            None if reply == "ok" => Ok(()),
            None => Err(crate::kernel::i18n::fr(format!("réponse inattendue : {reply}"))),
        })
    }
}

impl Speaker for KokoroSpeaker {
    fn speak(&self, text: String) -> BoxFuture<'static, Result<(), VoiceError>> {
        let speaker = self.clone();
        Box::pin(async move {
            // Repris le temps de la phrase : si ce futur est lâché, le processus part avec.
            let taken = speaker
                .worker
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            // Un processus resté en réserve a pu mourir pendant la pause : la phrase est
            // alors redite par un neuf plutôt que perdue.
            let reused = match taken {
                Some(mut worker) => match worker.say(&text).await {
                    Ok(reply) => Some((worker, reply)),
                    Err(_) => None,
                },
                None => None,
            };
            let (worker, reply) = match reused {
                Some(done) => done,
                None => {
                    let mut fresh = KokoroWorker::start(&speaker).await?;
                    let reply = fresh.say(&text).await?;
                    (fresh, reply)
                }
            };
            match reply {
                Ok(()) => {
                    *speaker.worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(worker);
                    Ok(())
                }
                Err(message) => {
                    // Le processus est sain : il reste pour la phrase suivante.
                    *speaker.worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(worker);
                    Err(VoiceError::Speech(format!("Kokoro : {message}")))
                }
            }
        })
    }
}

/// Qwen3-TTS en local, avec une voix clonée d'un échantillon : la voix d'Alfred. Un seul
/// processus garde le modèle chargé ; il calcule les phrases préparées pendant que la
/// précédente est dite. Couper (lâcher le futur d'une phrase) envoie `stop` au processus,
/// qui reste chargé.
#[derive(Clone)]
pub struct QwenSpeaker {
    commands: mpsc::UnboundedSender<QwenCommand>,
}

enum QwenCommand {
    Route(Option<String>),
    Prepare(String, Option<VoiceRef>),
    Say(String, Option<VoiceRef>, tokio::sync::oneshot::Sender<Result<(), VoiceError>>),
    Stop,
}

/// Ce qu'il faut pour lancer le processus de la voix (`speech_worker`).
#[derive(Debug, Clone)]
pub struct QwenSettings {
    /// L'exécutable d'Alfred, et son premier argument ; un faux dans les tests.
    pub program: PathBuf,
    pub flag: String,
    /// Le modèle et son codec (GGUF).
    pub talker: PathBuf,
    pub codec: PathBuf,
    pub reference: PathBuf,
    pub reference_text: String,
    /// Langue au sens de Qwen : « french », « english »…
    pub language: String,
}

impl QwenSpeaker {
    /// À appeler depuis un runtime tokio. Le processus démarre à la première commande.
    pub fn new(settings: QwenSettings) -> Self {
        let (commands, receiver) = mpsc::unbounded_channel();
        tokio::spawn(run_qwen(settings, receiver));
        Self { commands }
    }

    /// Lance le processus et le chargement du modèle sans rien dire.
    pub fn warm_up(&self) {
        let _ = self.commands.send(QwenCommand::Prepare(String::new(), None));
    }

    fn say(&self, text: String, voice: Option<VoiceRef>) -> BoxFuture<'static, Result<(), VoiceError>> {
        let commands = self.commands.clone();
        Box::pin(async move {
            let (done, result) = tokio::sync::oneshot::channel();
            commands
                .send(QwenCommand::Say(text, voice, done))
                .map_err(|_| VoiceError::Closed)?;
            let mut guard = StopOnDrop {
                commands,
                armed: true,
            };
            let outcome = result.await.unwrap_or(Err(VoiceError::Closed));
            guard.armed = false;
            outcome
        })
    }
}

fn cloned(voicing: &Voicing) -> Option<VoiceRef> {
    match voicing {
        Voicing::Clone(voice) => Some(voice.clone()),
        _ => None,
    }
}

/// Envoie `stop` si la phrase est lâchée avant d'avoir été dite.
struct StopOnDrop {
    commands: mpsc::UnboundedSender<QwenCommand>,
    armed: bool,
}

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.commands.send(QwenCommand::Stop);
        }
    }
}

impl Speaker for QwenSpeaker {
    fn speak(&self, text: String) -> BoxFuture<'static, Result<(), VoiceError>> {
        self.say(text, None)
    }

    fn prepare_ahead(&self, text: &str) {
        let _ = self.commands.send(QwenCommand::Prepare(text.to_string(), None));
    }

    fn speak_as(&self, text: String, voicing: &Voicing) -> BoxFuture<'static, Result<(), VoiceError>> {
        self.say(text, cloned(voicing))
    }

    fn prepare_as(&self, text: &str, voicing: &Voicing) {
        let _ = self.commands.send(QwenCommand::Prepare(text.to_string(), cloned(voicing)));
    }

    fn route(&self, also: Option<&str>) -> bool {
        self.commands.send(QwenCommand::Route(also.map(str::to_string))).is_ok()
    }
}

/// Une phrase en attente : la voix de la bibliothèque demandée, et à qui dire qu’elle est finie.
type Pending = (Option<VoiceRef>, tokio::sync::oneshot::Sender<Result<(), VoiceError>>);
type Waiting = Arc<StdMutex<std::collections::HashMap<u64, Pending>>>;

/// Le processus Qwen et ses tubes ; refait s'il meurt.
struct QwenProcess {
    _child: Child,
    input: ChildStdin,
    /// Phrases envoyées à ce processus-ci et pas encore dites.
    waiting: Waiting,
    /// Le processus est sorti ; changé sous le verrou de `waiting`.
    dead: Arc<AtomicBool>,
}

fn qwen_message(raw: &str) -> String {
    format!("voix d'Alfred : {raw}")
}

impl QwenProcess {
    fn start(settings: &QwenSettings, cpu_only: &Arc<AtomicBool>) -> Result<Self, VoiceError> {
        let waiting: Waiting = Arc::default();
        let dead = Arc::new(AtomicBool::new(false));
        let (died, failed_on_gpu) = (Arc::clone(&dead), Arc::clone(cpu_only));
        let reader_waiting = Arc::clone(&waiting);
        let program = settings.program.display().to_string();
        let mut command = Command::new(&settings.program);
        command
            .arg(&settings.flag)
            .arg(&settings.talker)
            .arg(&settings.codec)
            .arg(&settings.reference)
            .arg(&settings.reference_text)
            .arg(&settings.language)
            .arg(if cpu_only.load(Ordering::SeqCst) { "cpu" } else { "gpu" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command
            .spawn()
            .map_err(|source| VoiceError::Spawn { program, source })?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| VoiceError::Speech(crate::kernel::i18n::fr("entrée de Qwen indisponible").into()))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| VoiceError::Speech(crate::kernel::i18n::fr("sortie de Qwen indisponible").into()))?;
        tokio::spawn(async move {
            let mut lines = BufReader::new(output).lines();
            let mut load_error: Option<String> = None;
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                    continue;
                };
                if message.get("ready").is_some() {
                    load_error = message
                        .get("error")
                        .and_then(|e| e.as_str())
                        .map(str::to_string);
                    continue;
                }
                let Some(id) = message.get("id").and_then(|id| id.as_u64()) else {
                    continue;
                };
                let result = match message.get("error").and_then(|e| e.as_str()) {
                    Some(error) => Err(VoiceError::Speech(qwen_message(error))),
                    None => Ok(()),
                };
                if let Some((voice, done)) = reader_waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&id) {
                    // Une voix de la bibliothèque qui n’a pas pu servir : la phrase est dite, la raison se garde.
                    if let (Some(voice), true) = (voice.as_ref().and_then(VoiceRef::id), result.is_ok()) {
                        match message.get("warning").and_then(|w| w.as_str()) {
                            Some(warning) => {
                                log::warn!("{}", qwen_message(warning));
                                super::library::told_with(voice, false);
                            }
                            None if message["voice"] == true => {
                                log::info!("Phrase dite avec une voix de la bibliothèque.");
                                super::library::told_with(voice, true);
                            }
                            None => {}
                        }
                    }
                    let _ = done.send(result);
                }
            }
            // Processus terminé : les phrases en attente échouent, la suivante le relance, sur le processeur seul : une
            // panne du pilote graphique est la cause la plus probable.
            let message = load_error.unwrap_or_else(|| crate::kernel::i18n::fr("le processus s'est arrêté").into());
            failed_on_gpu.store(true, Ordering::SeqCst);
            let mut reader_waiting = reader_waiting.lock().unwrap_or_else(PoisonError::into_inner);
            died.store(true, Ordering::SeqCst);
            for (_, (_, done)) in reader_waiting.drain() {
                let _ = done.send(Err(VoiceError::Speech(qwen_message(&message))));
            }
        });
        Ok(Self {
            _child: child,
            input,
            waiting,
            dead,
        })
    }

    async fn send(&mut self, message: serde_json::Value) -> std::io::Result<()> {
        self.input
            .write_all(format!("{message}\n").as_bytes())
            .await?;
        self.input.flush().await
    }
}

async fn run_qwen(settings: QwenSettings, mut commands: mpsc::UnboundedReceiver<QwenCommand>) {
    let mut process: Option<QwenProcess> = None;
    let cpu_only = Arc::new(AtomicBool::new(false));
    let mut next_id = 0u64;
    // Sortie ajoutée en vigueur (AP-13) : redite à un processus relancé, avant sa première phrase.
    let mut route: Option<String> = None;
    while let Some(command) = commands.recv().await {
        let (message, done) = match command {
            QwenCommand::Route(also) => {
                route = also;
                if process.is_none() {
                    continue;
                }
                (serde_json::json!({ "op": "route", "also": route }), None)
            }
            QwenCommand::Prepare(text, voice) => {
                (serde_json::json!({ "op": "prepare", "text": text, "voice": voice }), None)
            }
            QwenCommand::Stop => {
                if process.is_none() {
                    continue;
                }
                (serde_json::json!({ "op": "stop" }), None)
            }
            QwenCommand::Say(text, voice, done) => {
                next_id += 1;
                (
                    serde_json::json!({ "op": "say", "id": next_id, "text": text, "voice": voice }),
                    Some((next_id, (voice, done))),
                )
            }
        };
        let mut done = done;
        // Un processus mort (tube rompu) est relancé une fois pour cette commande.
        let mut failure = None;
        for _ in 0..2 {
            if process.as_ref().is_some_and(|process| process.dead.load(Ordering::SeqCst)) {
                process = None;
            }
            if process.is_none() {
                match QwenProcess::start(&settings, &cpu_only) {
                    Ok(mut started) => {
                        if route.is_some() && started.send(serde_json::json!({ "op": "route", "also": route })).await.is_err() {
                            failure = Some(VoiceError::Speech(qwen_message(crate::kernel::i18n::fr("le processus s'est arrêté"))));
                            break;
                        }
                        process = Some(started)
                    }
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
            let running = process.as_mut().expect("lancé ci-dessus");
            if let Some((id, sender)) = done.take() {
                {
                    let mut waiting = running.waiting.lock().unwrap_or_else(PoisonError::into_inner);
                    if running.dead.load(Ordering::SeqCst) {
                        // Sorti entre-temps : la phrase va au suivant.
                        done = Some((id, sender));
                        failure = Some(VoiceError::Speech(qwen_message(crate::kernel::i18n::fr("le processus s'est arrêté"))));
                        continue;
                    }
                    waiting.insert(id, sender);
                }
                done = None;
                failure = None;
                if let Err(error) = running.send(message.clone()).await {
                    // Repris du processus mort pour le confier au suivant.
                    let sender = running.waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
                    process = None;
                    failure = Some(VoiceError::Speech(qwen_message(&error.to_string())));
                    done = sender.map(|sender| (id, sender));
                    continue;
                }
                break;
            }
            match running.send(message.clone()).await {
                Ok(()) => {
                    failure = None;
                    break;
                }
                Err(error) => {
                    process = None;
                    failure = Some(VoiceError::Speech(qwen_message(&error.to_string())));
                }
            }
        }
        if let (Some(error), Some((_, (_, sender)))) = (failure, done) {
            let _ = sender.send(Err(error));
        }
    }
}

enum SpeechCommand {
    Delta(String, Voicing),
    Finish,
    Stop,
}

/// Poignée de la file de parole ; la tâche qui la sert s'arrête quand on lâche la
/// dernière copie.
#[derive(Clone)]
pub(crate) struct SpeechQueue {
    commands: mpsc::UnboundedSender<SpeechCommand>,
}

impl SpeechQueue {
    /// Démarre la tâche de la file ; à appeler depuis un runtime tokio.
    pub fn spawn(speaker: Arc<dyn Speaker>, events: broadcast::Sender<VoiceEvent>) -> Self {
        let (commands, receiver) = mpsc::unbounded_channel();
        tokio::spawn(run(speaker, events, receiver));
        Self { commands }
    }

    pub fn delta(&self, text: &str, voicing: Voicing) {
        let _ = self.commands.send(SpeechCommand::Delta(text.to_string(), voicing));
    }

    pub fn finish(&self) {
        let _ = self.commands.send(SpeechCommand::Finish);
    }

    pub fn stop(&self) {
        let _ = self.commands.send(SpeechCommand::Stop);
    }
}

/// Boucle de la file. Les commandes sont traitées dans l'ordre d'envoi : un `stop()`
/// suivi de nouveaux fragments coupe l'ancien discours puis prononce le nouveau.
async fn run(
    speaker: Arc<dyn Speaker>,
    events: broadcast::Sender<VoiceEvent>,
    mut commands: mpsc::UnboundedReceiver<SpeechCommand>,
) {
    let emit = |event| {
        let _ = events.send(event);
    };
    let mut splitter = SentenceSplitter::new();
    let mut pending: VecDeque<(String, Voicing)> = VecDeque::new();
    // La voix du dernier fragment : le reste du texte la garde.
    let mut voice = Voicing::Usual;
    let mut current: Option<BoxFuture<'static, Result<(), VoiceError>>> = None;
    // Un discours est en cours depuis SpeechStarted, jusqu'à SpeechFinished.
    let mut speaking = false;
    // Le flux de texte est terminé : plus rien n'arrivera pour ce discours.
    let mut finished = false;
    loop {
        if current.is_none() {
            if let Some((sentence, voicing)) = pending.pop_front() {
                if !speaking {
                    speaking = true;
                    emit(VoiceEvent::SpeechStarted);
                }
                // Le texte exact de la phrase lancée : la GUI en tire l'animation de la bouche.
                emit(VoiceEvent::Utterance {
                    text: sentence.clone(),
                });
                current = Some(speaker.speak_as(sentence, &voicing));
            } else if speaking && finished {
                speaking = false;
                finished = false;
                emit(VoiceEvent::SpeechFinished { interrupted: false });
            }
        }
        tokio::select! {
            result = async { current.as_mut().expect("gardé par la condition").await },
                if current.is_some() =>
            {
                current = None;
                if let Err(error) = result {
                    emit(VoiceEvent::Error { message: error.to_string() });
                }
            }
            command = commands.recv() => match command {
                // Moteur lâché : `current` part avec la tâche, et `say` avec lui.
                None => return,
                Some(SpeechCommand::Delta(text, voicing)) => {
                    finished = false;
                    voice = voicing;
                    let sentences = splitter.push(&text);
                    for sentence in &sentences {
                        speaker.prepare_as(sentence, &voice);
                    }
                    pending.extend(sentences.into_iter().map(|sentence| (sentence, voice.clone())));
                }
                Some(SpeechCommand::Finish) => {
                    let rest = splitter.finish();
                    if let Some(sentence) = &rest {
                        speaker.prepare_as(sentence, &voice);
                    }
                    pending.extend(rest.map(|sentence| (sentence, voice.clone())));
                    finished = true;
                }
                Some(SpeechCommand::Stop) => {
                    // Lâcher le futur tue la phrase en cours.
                    current = None;
                    pending.clear();
                    splitter.clear();
                    finished = false;
                    if speaking {
                        speaking = false;
                        emit(VoiceEvent::SpeechFinished { interrupted: true });
                    }
                }
            },
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// Ce qui est arrivé à une phrase confiée au faux parleur.
    #[derive(Debug, Clone, PartialEq)]
    pub enum Spoken {
        Started(String),
        Done(String),
        Cut(String),
    }

    /// Faux parleur : chaque phrase « dure » `per_char` par caractère, et l'on note si
    /// elle est allée au bout ou a été coupée.
    pub struct FakeSpeaker {
        pub per_char: Duration,
        pub log: Arc<Mutex<Vec<Spoken>>>,
    }

    impl FakeSpeaker {
        pub fn new(per_char: Duration) -> Self {
            Self {
                per_char,
                log: Arc::default(),
            }
        }

        pub fn log(&self) -> Vec<Spoken> {
            self.log.lock().unwrap().clone()
        }
    }

    /// Note `Cut` si la phrase est lâchée avant la fin.
    struct Guard {
        text: String,
        log: Arc<Mutex<Vec<Spoken>>>,
        done: bool,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            let entry = if self.done {
                Spoken::Done(self.text.clone())
            } else {
                Spoken::Cut(self.text.clone())
            };
            self.log.lock().unwrap().push(entry);
        }
    }

    /// Les phrases dites par un faux parleur, et leur voix.
    static VOICED: Mutex<Vec<(String, Voicing)>> = Mutex::new(Vec::new());

    /// La voix qu’a reçue la phrase `text`.
    pub(crate) fn voiced(text: &str) -> Option<Voicing> {
        VOICED.lock().unwrap().iter().rev().find(|(said, _)| said == text).map(|(_, voicing)| voicing.clone())
    }

    impl Speaker for FakeSpeaker {
        fn speak_as(&self, text: String, voicing: &Voicing) -> BoxFuture<'static, Result<(), VoiceError>> {
            VOICED.lock().unwrap().push((text.clone(), voicing.clone()));
            self.speak(text)
        }

        fn speak(&self, text: String) -> BoxFuture<'static, Result<(), VoiceError>> {
            let log = Arc::clone(&self.log);
            let duration = self.per_char * text.chars().count() as u32;
            Box::pin(async move {
                log.lock().unwrap().push(Spoken::Started(text.clone()));
                let mut guard = Guard {
                    text,
                    log,
                    done: false,
                };
                tokio::time::sleep(duration).await;
                guard.done = true;
                Ok(())
            })
        }
    }

    impl SpeechQueue {
        fn say(&self, text: &str) {
            self.delta(text, Voicing::Usual);
        }
    }

    fn drain(rx: &mut broadcast::Receiver<VoiceEvent>) -> Vec<VoiceEvent> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn utterance(text: &str) -> VoiceEvent {
        VoiceEvent::Utterance { text: text.into() }
    }

    #[tokio::test(start_paused = true)]
    async fn each_sentence_announces_its_exact_text_when_it_starts() {
        let speaker = Arc::new(FakeSpeaker::new(ms(10)));
        let (events, mut rx) = broadcast::channel(64);
        let queue = SpeechQueue::spawn(speaker.clone(), events);
        queue.say("Première phrase. Seconde ");
        tokio::time::sleep(ms(1)).await;
        // La seconde n'est pas encore lancée : son texte n'est pas encore annoncé.
        assert_eq!(
            drain(&mut rx),
            vec![VoiceEvent::SpeechStarted, utterance("Première phrase.")]
        );
        queue.say("phrase.");
        queue.finish();
        tokio::time::sleep(ms(1_000)).await;
        assert_eq!(
            drain(&mut rx),
            vec![
                utterance("Seconde phrase."),
                VoiceEvent::SpeechFinished { interrupted: false }
            ]
        );
        // L'annonce correspond à ce que le parleur a reçu, mot pour mot.
        assert_eq!(speaker.log()[2], Spoken::Started("Seconde phrase.".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn sentences_are_spoken_as_soon_as_complete_then_the_rest_at_the_end() {
        let speaker = Arc::new(FakeSpeaker::new(ms(10)));
        let (events, mut rx) = broadcast::channel(64);
        let queue = SpeechQueue::spawn(speaker.clone(), events);

        queue.say("Bonjour ");
        queue.say("à toi. Je");
        tokio::time::sleep(ms(5)).await;
        // La première phrase part avant la fin du flux.
        assert_eq!(
            speaker.log(),
            vec![Spoken::Started("Bonjour à toi.".into())]
        );
        assert_eq!(
            drain(&mut rx),
            vec![VoiceEvent::SpeechStarted, utterance("Bonjour à toi.")]
        );

        queue.say(" regarde tes mails");
        queue.finish();
        tokio::time::sleep(ms(1_000)).await;
        assert_eq!(
            speaker.log(),
            vec![
                Spoken::Started("Bonjour à toi.".into()),
                Spoken::Done("Bonjour à toi.".into()),
                Spoken::Started("Je regarde tes mails".into()),
                Spoken::Done("Je regarde tes mails".into()),
            ]
        );
        assert_eq!(
            drain(&mut rx),
            vec![
                utterance("Je regarde tes mails"),
                VoiceEvent::SpeechFinished { interrupted: false }
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_queue_waits_for_more_text_until_finish() {
        let speaker = Arc::new(FakeSpeaker::new(ms(1)));
        let (events, mut rx) = broadcast::channel(64);
        let queue = SpeechQueue::spawn(speaker.clone(), events);
        queue.say("Une phrase. ");
        tokio::time::sleep(ms(500)).await;
        // Phrase dite, mais le flux continue : le discours n'est pas fini.
        assert_eq!(
            drain(&mut rx),
            vec![VoiceEvent::SpeechStarted, utterance("Une phrase.")]
        );
        queue.say("Une autre.");
        queue.finish();
        tokio::time::sleep(ms(500)).await;
        assert_eq!(
            drain(&mut rx),
            vec![
                utterance("Une autre."),
                VoiceEvent::SpeechFinished { interrupted: false }
            ]
        );
        assert_eq!(speaker.log().len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_cuts_the_current_sentence_and_empties_the_queue() {
        let speaker = Arc::new(FakeSpeaker::new(ms(50)));
        let (events, mut rx) = broadcast::channel(64);
        let queue = SpeechQueue::spawn(speaker.clone(), events);
        queue.say("Première phrase assez longue. Deuxième phrase. Troisième");
        tokio::time::sleep(ms(200)).await;
        queue.stop();
        tokio::time::sleep(ms(1)).await;
        assert_eq!(
            speaker.log(),
            vec![
                Spoken::Started("Première phrase assez longue.".into()),
                Spoken::Cut("Première phrase assez longue.".into()),
            ]
        );
        assert_eq!(
            drain(&mut rx),
            vec![
                VoiceEvent::SpeechStarted,
                utterance("Première phrase assez longue."),
                VoiceEvent::SpeechFinished { interrupted: true }
            ]
        );
        // Rien de l'ancien discours ne ressort, même à la fin du flux.
        queue.finish();
        tokio::time::sleep(ms(5_000)).await;
        assert_eq!(speaker.log().len(), 2);
        assert!(drain(&mut rx).is_empty());

        // Un nouveau discours repart normalement après le barge-in.
        queue.say("Nouveau départ.");
        queue.finish();
        tokio::time::sleep(ms(5_000)).await;
        assert_eq!(
            speaker.log()[2..],
            [
                Spoken::Started("Nouveau départ.".into()),
                Spoken::Done("Nouveau départ.".into()),
            ]
        );
        assert_eq!(
            drain(&mut rx),
            vec![
                VoiceEvent::SpeechStarted,
                utterance("Nouveau départ."),
                VoiceEvent::SpeechFinished { interrupted: false }
            ]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_kokoro_worker_that_died_while_idle_is_replaced_without_losing_the_sentence() {
        use std::os::unix::fs::PermissionsExt;
        // Faux Python : exige le mode UTF-8, puis répond « ok » à chaque phrase comme le vrai worker.
        let dir = tempfile::tempdir().unwrap();
        let python = dir.path().join("python");
        std::fs::write(
            &python,
            "#!/bin/sh\n[ \"$1 $2\" = \"-X utf8\" ] || exit 1\nwhile read -r line; do echo ok; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
        let speaker = KokoroSpeaker::new(python, "m".into(), "v".into(), "ff_siwis".into());

        speaker.speak("Première.".into()).await.unwrap();
        // Le processus en réserve meurt pendant la pause.
        let mut idle = speaker.worker.lock().unwrap().take().unwrap();
        idle.child.kill().await.unwrap();
        *speaker.worker.lock().unwrap() = Some(idle);

        speaker.speak("Après la pause.".into()).await.unwrap();
        let worker = speaker.worker.lock().unwrap().take().unwrap();
        assert!(
            worker.child.id().is_some(),
            "un processus neuf a pris le relais"
        );
    }

    /// Faux processus de la voix : journalise chaque commande dans `log`, répond « ok » à
    /// chaque « say » (sauf « lent », gardé jusqu'au « stop » qui le dit coupé), et meurt sur
    /// « plante ».
    #[cfg(unix)]
    fn fake_qwen(dir: &std::path::Path) -> (QwenSettings, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let log = dir.join("log");
        let python = dir.join("python");
        let script = format!(
            r#"#!/bin/sh
[ "$1" = "--faux" ] || exit 1
echo "$7" >> {log}.modes
echo '{{"ready": true}}'
held=""
while read -r line; do
  echo "$line" >> {log}
  id=$(echo "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"op":"say"'*'plante'*) exit 3 ;;
    *'"op":"say"'*'lent'*) held=$id ;;
    *'"op":"say"'*'cassee.wav'*) echo "{{\"id\": $id, \"ok\": true, \"warning\": \"illisible\"}}" ;;
    *'"op":"say"'*'.wav'*) echo "{{\"id\": $id, \"ok\": true, \"voice\": true}}" ;;
    *'"op":"say"'*) echo "{{\"id\": $id, \"ok\": true}}" ;;
    *'"op":"stop"'*) [ -n "$held" ] && echo "{{\"id\": $held, \"interrupted\": true}}"; held="" ;;
  esac
done
"#,
            log = log.display()
        );
        std::fs::write(&python, script).unwrap();
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = QwenSettings {
            program: python,
            flag: "--faux".into(),
            talker: dir.join("modele.gguf"),
            codec: dir.join("codec.gguf"),
            reference: dir.join("voix.wav"),
            reference_text: "Bonsoir.".into(),
            language: "french".into(),
        };
        (settings, log)
    }

    #[cfg(unix)]
    fn logged(log: &std::path::Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let value: serde_json::Value = serde_json::from_str(line).unwrap();
                format!(
                    "{} {}",
                    value["op"].as_str().unwrap(),
                    value["text"].as_str().unwrap_or("")
                )
                .trim()
                .to_string()
            })
            .collect()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn qwen_prepares_ahead_says_in_order_and_stops_a_dropped_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, log) = fake_qwen(dir.path());
        let speaker = QwenSpeaker::new(settings);
        speaker.warm_up();
        speaker.prepare_ahead("Deuxième phrase.");
        speaker.speak("Première phrase.".into()).await.unwrap();
        speaker.speak("Deuxième phrase.".into()).await.unwrap();

        // Une phrase lâchée en cours de route : le processus reçoit « stop » et reste chargé.
        let slow = speaker.speak("Une phrase lente.".into());
        assert!(tokio::time::timeout(Duration::from_millis(200), slow)
            .await
            .is_err());
        speaker.speak("Après.".into()).await.unwrap();
        assert_eq!(
            logged(&log),
            vec![
                "prepare",
                "prepare Deuxième phrase.",
                "say Première phrase.",
                "say Deuxième phrase.",
                "say Une phrase lente.",
                "stop",
                "say Après.",
            ]
        );
    }

    /// La phrase part avec sa voix ; le processus dit si elle a servi, et la bibliothèque le retient (AP-169).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sentence_carries_its_voice_and_a_failure_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, log) = fake_qwen(dir.path());
        let speaker = QwenSpeaker::new(settings);
        let of = |name: &str| Voicing::Clone(VoiceRef { reference: dir.path().join(name), text: "Bonjour.".into(), made: 1 });
        speaker.speak_as("Avec sa voix.".into(), &of("essai-mienne.wav")).await.unwrap();
        assert!(!super::super::library::failed("essai-mienne"));
        assert!(std::fs::read_to_string(&log).unwrap().lines().any(|line| line.contains("Avec sa voix.") && line.contains("essai-mienne.wav")));
        // Son fichier ne se lit pas : la phrase est dite quand même, et cela se sait.
        speaker.speak_as("Sans elle.".into(), &of("cassee.wav")).await.unwrap();
        assert!(super::super::library::failed("cassee"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_crashed_qwen_worker_fails_its_sentence_and_the_next_one_restarts_it() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, log) = fake_qwen(dir.path());
        let speaker = QwenSpeaker::new(settings);
        let error = speaker.speak("Ceci plante.".into()).await.unwrap_err();
        assert!(error.to_string().contains("voix d'Alfred"), "{error}");
        speaker.speak("Et ceci passe.".into()).await.unwrap();
        // Relancé sur le processeur seul.
        assert_eq!(std::fs::read_to_string(log.with_extension("modes")).unwrap(), "gpu\ncpu\n");
    }

    #[tokio::test(start_paused = true)]
    async fn stop_when_silent_emits_nothing() {
        let speaker = Arc::new(FakeSpeaker::new(ms(1)));
        let (events, mut rx) = broadcast::channel(64);
        let queue = SpeechQueue::spawn(speaker.clone(), events);
        queue.stop();
        queue.finish();
        tokio::time::sleep(ms(100)).await;
        assert!(drain(&mut rx).is_empty());
        assert!(speaker.log().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_the_queue_cuts_the_speech() {
        let speaker = Arc::new(FakeSpeaker::new(ms(100)));
        let (events, _rx) = broadcast::channel(64);
        let queue = SpeechQueue::spawn(speaker.clone(), events);
        queue.say("Une phrase qui ne finira pas. ");
        tokio::time::sleep(ms(10)).await;
        drop(queue);
        tokio::time::sleep(ms(10)).await;
        assert!(matches!(speaker.log().last(), Some(Spoken::Cut(_))));
    }
}
