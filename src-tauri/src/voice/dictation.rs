//! Dictée locale : lance le processus de dictée (`stt_worker`), qui garde le modèle chargé, et lui envoie l'audio.
//!
//! Un processus tombé est relancé et l'audio renvoyé une fois. S'il est tombé sur la carte graphique, la relance se
//! fait sur le processeur seul, jusqu'au prochain changement de réglages.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use super::stt::{BoxFuture, Transcribed, Transcriber};
use super::stt_worker::{Reply, Request, WORKER_FLAG};
use super::{audio, VoiceConfig, VoiceError};

/// Un gros modèle lu à froid depuis le disque peut demander plusieurs secondes.
const READY_TIMEOUT: Duration = Duration::from_secs(120);
/// Garde-fou d'une transcription : le moteur est tenu pour bloqué.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Lignes du journal gardées pour expliquer un échec.
const STDERR_TAIL: usize = 20;
const ADVICE: &str = crate::kernel::i18n::fr("choisissez un modèle plus léger dans Réglages › Modèles › Voir, entendre, chercher, ou téléchargez-le à nouveau");

/// Comment lancer le processus : l'exécutable d'Alfred ; un faux dans les tests.
#[derive(Clone)]
struct Launch {
    program: PathBuf,
    args: Vec<OsString>,
}

enum Failure {
    /// Le processus est tombé ou bloqué : il se relance.
    Crashed(String),
    /// Réponse du moteur : relancer n'y changerait rien.
    Refused(String),
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Transcribed, String>>>>>;

/// Un processus de dictée, modèle chargé. Le lâcher l'arrête.
struct Worker {
    _child: Child,
    input: mpsc::UnboundedSender<Vec<u8>>,
    pending: Pending,
    alive: Arc<AtomicBool>,
    stderr: Arc<Mutex<VecDeque<String>>>,
}

/// Annule la demande si l'appelant l'abandonne (transcription provisoire coupée au relâchement).
struct CancelOnDrop<'a> {
    id: u64,
    worker: &'a Worker,
}

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        let waiting = self.worker.pending.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id).is_some();
        if waiting {
            let _ = self.worker.input.send(line(&Request::Cancel { id: self.id }));
        }
    }
}

fn line(request: &Request) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(request).expect("demande sérialisable");
    bytes.push(b'\n');
    bytes
}

impl Worker {
    async fn start(launch: &Launch, model: &std::path::Path, cpu_only: bool) -> Result<Self, Failure> {
        // Lancer un processus occupe le fil : hors des fils d’exécution asynchrones.
        let mut child = crate::kernel::blocking::run(|| {
            let mut command = Command::new(&launch.program);
            command
                .args(&launch.args)
                .arg(model)
                .arg(if cpu_only { "cpu" } else { "gpu" })
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            command.creation_flags(0x0800_0000);
            command.spawn()
        })
        .map_err(|error| Failure::Refused(format!("lancement impossible : {error}")))?;
        let mut stdin = child.stdin.take().expect("stdin est redirigé");
        let mut stdout = BufReader::new(child.stdout.take().expect("stdout est redirigé")).lines();
        let mut log = BufReader::new(child.stderr.take().expect("stderr est redirigé")).split(b'\n');
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        let tail = Arc::clone(&stderr);
        crate::kernel::blocking::spawn(async move {
            while let Ok(Some(bytes)) = log.next_segment().await {
                let text = String::from_utf8_lossy(&bytes).trim().to_string();
                let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                if tail.len() == STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(text);
            }
        });
        let ready = timeout(READY_TIMEOUT, stdout.next_line()).await;
        match ready {
            Ok(Ok(Some(text))) => match serde_json::from_str(&text) {
                Ok(Reply::Ready { backend }) => log::info!("Dictée : modèle chargé ({backend})"),
                Ok(Reply::Fatal { message }) => return Err(Failure::Refused(message)),
                _ => return Err(Failure::Refused(crate::kernel::i18n::fr(format!("réponse illisible : {text}")))),
            },
            Ok(_) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                return Err(Failure::Crashed(crate::kernel::i18n::fr(format!("arrêt pendant le chargement du modèle{}", tail_of(&stderr)))));
            }
            Err(_) => return Err(Failure::Crashed(crate::kernel::i18n::fr(format!("modèle pas chargé en {} s", READY_TIMEOUT.as_secs())))),
        }
        let (input, mut lines) = mpsc::unbounded_channel::<Vec<u8>>();
        crate::kernel::blocking::spawn(async move {
            while let Some(bytes) = lines.recv().await {
                if stdin.write_all(&bytes).await.is_err() || stdin.flush().await.is_err() {
                    return;
                }
            }
        });
        let pending = Pending::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (waiting, living) = (Arc::clone(&pending), Arc::clone(&alive));
        crate::kernel::blocking::spawn(async move {
            while let Ok(Some(text)) = stdout.next_line().await {
                let (id, result) = match serde_json::from_str(&text) {
                    Ok(Reply::Text { id, text, sure, words }) => (id, Ok(Transcribed { text, sure, words })),
                    Ok(Reply::Failed { id, message }) => (id, Err(message)),
                    _ => continue,
                };
                if let Some(reply) = waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&id) {
                    let _ = reply.send(result);
                }
            }
            // Sorti : les demandes en attente sont lâchées, leurs appelants l'apprennent.
            let mut waiting = waiting.lock().unwrap_or_else(PoisonError::into_inner);
            living.store(false, Ordering::SeqCst);
            waiting.clear();
        });
        Ok(Self { _child: child, input, pending, alive, stderr })
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    async fn run(&self, samples: &[f32], language: &str, names: Vec<String>) -> Result<Transcribed, Failure> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            if !self.alive() {
                return Err(Failure::Crashed(crate::kernel::i18n::fr("le moteur de dictée s'est arrêté").into()));
            }
            pending.insert(id, reply);
        }
        let _cancel = CancelOnDrop { id, worker: self };
        let mut bytes = line(&Request::Run { id, language: language.into(), samples: samples.len(), names });
        bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        let _ = self.input.send(bytes);
        match timeout(REQUEST_TIMEOUT, answer).await {
            Ok(Ok(result)) => result.map_err(Failure::Refused),
            Ok(Err(_)) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                Err(Failure::Crashed(crate::kernel::i18n::fr(format!("le moteur de dictée s'est arrêté{}", tail_of(&self.stderr)))))
            }
            Err(_) => {
                self.alive.store(false, Ordering::SeqCst);
                Err(Failure::Crashed(crate::kernel::i18n::fr(format!("pas de réponse en {} s", REQUEST_TIMEOUT.as_secs()))))
            }
        }
    }
}

fn tail_of(stderr: &Mutex<VecDeque<String>>) -> String {
    let tail = stderr.lock().unwrap_or_else(PoisonError::into_inner);
    let kept: Vec<&str> = tail.iter().map(String::as_str).filter(|text| !text.is_empty()).collect();
    match &kept[kept.len().saturating_sub(4)..] {
        [] => String::new(),
        last => format!(" ({})", last.join(" | ")),
    }
}

/// La dictée d'Alfred : le processus est lancé au premier besoin, et relancé s'il tombe.
pub struct LocalDictation {
    launch: Launch,
    model: PathBuf,
    language: String,
    /// Les noms à savoir écrire (`names.rs`).
    names: Mutex<Vec<String>>,
    worker: tokio::sync::Mutex<Option<Arc<Worker>>>,
    /// La carte graphique a fait tomber le moteur : le processeur seul, désormais.
    cpu_only: AtomicBool,
    /// Arrêté pour de bon (changement de réglages) : plus aucune relance.
    closed: AtomicBool,
}

impl LocalDictation {
    pub fn new(config: &VoiceConfig) -> Result<Self, VoiceError> {
        let program = std::env::current_exe()
            .map_err(|error| VoiceError::Transcription(crate::kernel::i18n::fr(format!("exécutable d'Alfred introuvable : {error}"))))?;
        Ok(Self::with_launch(config, Launch { program, args: vec![WORKER_FLAG.into()] }))
    }

    /// Pour les essais sur de vrais modèles : le processus de dictée est `program` (l’exécutable d’Alfred), pas
    /// l’exécutable de test.
    #[cfg(test)]
    pub(crate) fn with_program(config: &VoiceConfig, program: PathBuf) -> Self {
        Self::with_launch(config, Launch { program, args: vec![WORKER_FLAG.into()] })
    }

    /// Banc de mesure (AP-186) : le vrai processus de dictée, lancé depuis l’exécutable d’Alfred déjà construit, car
    /// celui des essais ne sait pas l’être.
    #[cfg(test)]
    pub(crate) fn of_the_built_app(config: &VoiceConfig, program: PathBuf) -> Self {
        Self::with_launch(config, Launch { program, args: vec![WORKER_FLAG.into()] })
    }

    fn with_launch(config: &VoiceConfig, launch: Launch) -> Self {
        Self {
            launch,
            model: config.whisper_model.clone(),
            language: config.language.clone(),
            names: Mutex::default(),
            worker: tokio::sync::Mutex::new(None),
            cpu_only: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        }
    }

    /// Le fichier du modèle est-il là ? Dit tout de suite, sans rien charger.
    pub fn check(&self) -> Result<(), VoiceError> {
        if self.model.is_file() { Ok(()) } else { Err(VoiceError::ModelMissing(self.model.clone())) }
    }

    /// Les noms à savoir écrire, dès la prochaine transcription.
    pub fn set_names(&self, names: Vec<String>) {
        *self.names.lock().unwrap_or_else(PoisonError::into_inner) = names;
    }

    /// Charge le modèle s'il ne l'est pas encore.
    pub async fn warm_up(&self) -> Result<(), VoiceError> {
        self.ready().await.map(|_| ())
    }

    async fn ready(&self) -> Result<Arc<Worker>, VoiceError> {
        let mut slot = self.worker.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Err(VoiceError::Closed);
        }
        if let Some(worker) = slot.as_ref().filter(|worker| worker.alive()) {
            return Ok(Arc::clone(worker));
        }
        *slot = None;
        self.check()?;
        let cpu_only = self.cpu_only.load(Ordering::SeqCst);
        let started = match Worker::start(&self.launch, &self.model, cpu_only).await {
            Err(Failure::Crashed(reason)) if !cpu_only => {
                log::warn!("Dictée : {reason} ; nouvel essai sur le processeur seul");
                self.cpu_only.store(true, Ordering::SeqCst);
                Worker::start(&self.launch, &self.model, true).await
            }
            other => other,
        };
        let worker = Arc::new(started.map_err(|failure| {
            let (Failure::Crashed(reason) | Failure::Refused(reason)) = failure;
            VoiceError::Transcription(crate::kernel::i18n::fr(format!("le modèle n'a pas pu être chargé : {reason}. Sinon, {ADVICE}")))
        })?);
        *slot = Some(Arc::clone(&worker));
        Ok(worker)
    }

    async fn transcribe_samples(&self, samples: Vec<f32>) -> Result<String, VoiceError> {
        Ok(self.scored(samples).await?.text)
    }

    async fn scored(&self, samples: Vec<f32>) -> Result<Transcribed, VoiceError> {
        let samples = audio::pad_short(&samples);
        let names = self.names.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut reason = String::new();
        for _ in 0..2 {
            let worker = self.ready().await?;
            match worker.run(&samples, &self.language, names.clone()).await {
                Ok(heard) => return Ok(Transcribed { text: clean_transcript(&heard.text), ..heard }),
                Err(Failure::Refused(message)) => return Err(VoiceError::Transcription(message)),
                Err(Failure::Crashed(message)) => {
                    log::warn!("Dictée : {message} ; le moteur est relancé sur le processeur seul");
                    self.cpu_only.store(true, Ordering::SeqCst);
                    self.forget(&worker).await;
                    reason = message;
                }
            }
        }
        Err(VoiceError::Transcription(crate::kernel::i18n::fr(format!("{reason}. Alfred le relance à la prochaine dictée ; si cela se reproduit, {ADVICE}"))))
    }

    /// Oublie ce processus, sauf s'il a déjà été remplacé.
    async fn forget(&self, worker: &Arc<Worker>) {
        let mut slot = self.worker.lock().await;
        if slot.as_ref().is_some_and(|current| Arc::ptr_eq(current, worker)) {
            *slot = None;
        }
    }

    pub async fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.lock().await.take() {
            // Windows ne laisse effacer le modèle qu'une fois le processus sorti.
            if let Ok(mut worker) = Arc::try_unwrap(worker) {
                let _ = worker._child.kill().await;
            }
        }
    }
}

impl Transcriber for LocalDictation {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        Box::pin(self.transcribe_samples(samples))
    }

    fn transcribe_scored(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<(String, Option<f32>), VoiceError>> {
        Box::pin(async move { self.scored(samples).await.map(|heard| (heard.text, heard.sure)) })
    }

    fn transcribe_timed(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<Transcribed, VoiceError>> {
        Box::pin(self.scored(samples))
    }
}

/// Retire les annotations (`[BLANK_AUDIO]`, `[Musique]`…) et normalise les espaces : il ne reste que ce qui a été dit.
pub(super) fn clean_transcript(text: &str) -> String {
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
pub(super) mod tests {
    use super::*;

    /// Un processus dont le modèle met `seconds` secondes à se charger.
    #[cfg(unix)]
    pub fn slow(dir: &std::path::Path, seconds: u32) -> LocalDictation {
        fake(dir, &format!("time.sleep({seconds})"), "say(kind='text', id=request['id'], text='%s %d' % (request['language'], request['samples']))")
    }

    #[test]
    fn annotations_are_removed() {
        assert_eq!(clean_transcript(" [BLANK_AUDIO]  Bonjour\n Alfred [Musique]"), "Bonjour Alfred");
    }

    /// Un faux processus en Python : `body` répond à chaque demande `request` ; `mode` vaut `gpu` ou `cpu`.
    #[cfg(unix)]
    fn fake(dir: &std::path::Path, start: &str, body: &str) -> LocalDictation {
        let script = dir.join("worker.py");
        let code = format!(
            "import sys, json, os, time\nmode = sys.argv[2]\nopen({:?}, 'a').write(mode + '\\n')\n\
             def say(**m): print(json.dumps(m), flush=True)\n{start}\nsay(kind='ready', backend=mode)\n\
             while True:\n    raw = sys.stdin.buffer.readline()\n    if not raw: break\n    request = json.loads(raw)\n\
             \x20   if request['op'] == 'run':\n        sys.stdin.buffer.read(request['samples'] * 4)\n    {body}\n",
            dir.join("log").display().to_string()
        );
        std::fs::write(&script, code).unwrap();
        let model = dir.join("model.gguf");
        std::fs::write(&model, b"gguf").unwrap();
        let config = VoiceConfig { whisper_model: model, ..VoiceConfig::default() };
        LocalDictation::with_launch(&config, Launch { program: "python3".into(), args: vec![script.into()] })
    }

    #[cfg(unix)]
    fn launches(dir: &std::path::Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("log")).unwrap().lines().map(String::from).collect()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn one_process_serves_every_dictation() {
        let dir = tempfile::tempdir().unwrap();
        let dictation = fake(dir.path(), "", "say(kind='text', id=request['id'], text=' %s %d %s ' % (request['language'], request['samples'], ' '.join(request['names'])))");
        assert_eq!(dictation.transcribe_samples(vec![0.0; 32_000]).await.unwrap(), "fr 32000");
        assert_eq!(dictation.transcribe_samples(vec![0.0; 40_000]).await.unwrap(), "fr 40000");
        assert_eq!(launches(dir.path()), ["gpu"]);
        dictation.set_names(vec!["Siobhan".into()]);
        assert_eq!(dictation.transcribe_samples(vec![0.0; 40_000]).await.unwrap(), "fr 40000 Siobhan");
        dictation.shutdown().await;
        assert!(matches!(dictation.transcribe_samples(vec![0.0; 32_000]).await, Err(VoiceError::Closed)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_crash_during_a_dictation_is_retried_on_the_processor() {
        let dir = tempfile::tempdir().unwrap();
        let dictation = fake(dir.path(), "", "os._exit(1) if mode == 'gpu' else say(kind='text', id=request['id'], text='ok')");
        assert_eq!(dictation.transcribe_samples(vec![0.0; 32_000]).await.unwrap(), "ok");
        assert_eq!(launches(dir.path()), ["gpu", "cpu"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_graphics_driver_that_crashes_at_loading_is_left_aside() {
        let dir = tempfile::tempdir().unwrap();
        let dictation = fake(dir.path(), "if mode == 'gpu': os._exit(1)", "say(kind='text', id=request['id'], text='ok')");
        dictation.warm_up().await.unwrap();
        assert_eq!(launches(dir.path()), ["gpu", "cpu"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_process_that_keeps_crashing_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let dictation = fake(dir.path(), "", "sys.stderr.write('plus de mémoire\\n'); sys.stderr.flush(); os._exit(1)");
        let message = dictation.transcribe_samples(vec![0.0; 32_000]).await.unwrap_err().to_string();
        assert!(message.contains("plus de mémoire") && message.contains("plus léger"), "{message}");
        assert_eq!(launches(dir.path()).len(), 2);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_unreadable_model_is_reported_without_a_second_try() {
        let dir = tempfile::tempdir().unwrap();
        let dictation = fake(dir.path(), "say(kind='fatal', message='format inconnu'); sys.exit(1)", "pass");
        let message = dictation.warm_up().await.unwrap_err().to_string();
        assert!(message.contains("format inconnu"), "{message}");
        assert_eq!(launches(dir.path()), ["gpu"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_abandoned_dictation_is_cancelled_in_the_process() {
        let dir = tempfile::tempdir().unwrap();
        let cancelled = dir.path().join("cancelled");
        let body = format!(
            "open({:?}, 'w').write(str(request['id'])) if request['op'] == 'cancel' else None",
            cancelled.display().to_string()
        );
        let dictation = fake(dir.path(), "", &body);
        dictation.warm_up().await.unwrap();
        assert!(timeout(Duration::from_millis(200), dictation.transcribe_samples(vec![0.0; 32_000])).await.is_err());
        for _ in 0..40 {
            if std::fs::read_to_string(&cancelled).is_ok_and(|id| !id.is_empty()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("la demande n'a pas été annulée");
    }

    /// Le vrai processus et un vrai modèle (ignoré par défaut) : `ALFRED_TEST_WORKER` (l'exécutable d'Alfred),
    /// `ALFRED_TEST_MODEL` et `ALFRED_TEST_WAV` (16 kHz mono, 16 bits).
    #[tokio::test]
    #[ignore]
    async fn a_real_model_transcribes() {
        let var = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} absent")));
        let wav = std::fs::read(var("ALFRED_TEST_WAV")).unwrap();
        let samples: Vec<f32> = wav[44..].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
        let config = VoiceConfig { whisper_model: var("ALFRED_TEST_MODEL"), ..VoiceConfig::default() };
        let launch = Launch { program: var("ALFRED_TEST_WORKER"), args: vec![WORKER_FLAG.into()] };
        let dictation = LocalDictation::with_launch(&config, launch);
        let started = std::time::Instant::now();
        dictation.warm_up().await.unwrap();
        println!("chargement : {:?}", started.elapsed());
        for _ in 0..3 {
            let started = std::time::Instant::now();
            let text = dictation.transcribe_samples(samples.clone()).await.unwrap();
            println!("{:?} : {} caractères", started.elapsed(), text.chars().count());
            assert!(!text.is_empty());
        }
        // Une provisoire abandonnée ne retarde pas la finale.
        let _ = timeout(Duration::from_millis(20), dictation.transcribe_samples(samples.clone())).await;
        let started = std::time::Instant::now();
        dictation.transcribe_samples(samples).await.unwrap();
        println!("finale après une provisoire abandonnée : {:?}", started.elapsed());
        dictation.shutdown().await;
    }
}
