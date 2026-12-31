//! Façade du moteur vocal : push-to-talk, parole, événements. Repris du moteur d'Argos
//! (`argos-voice`), sans l'écoute mains libres.

use super::capture::{ActiveCapture, AudioSource, CaptureSink, CpalSource};
use super::stt::{self, Transcriber, Turn};
use super::tts::{KokoroSpeaker, QwenSettings, QwenSpeaker, Speaker, SpeechQueue, SystemSpeaker, Voicing};
use super::dictation::LocalDictation;
use super::{VoiceConfig, VoiceError};
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex};
use tokio::task::JoinHandle;

/// Capacité du flux d'événements : un abonné qui prend plus de ~10 s de retard perd
/// les plus anciens (des niveaux micro, surtout) plutôt que de faire gonfler la mémoire.
const EVENT_CAPACITY: usize = 256;
/// Un appui de moins de 300 ms est un faux départ : pas de transcription.
const MIN_FINAL_SAMPLES: usize = super::audio::SAMPLE_RATE as usize * 3 / 10;

/// Ce que le moteur publie, pour l'interface. Sérialisé tel quel vers le front
/// (`{"type": "partial", "text": "..."}`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceEvent {
    /// Niveau du micro pendant l'appui (RMS sur 50 ms, entre 0 et 1).
    Level {
        rms: f32,
    },
    /// Hypothèse en cours d'appui ; chacune remplace la précédente.
    Partial {
        text: String,
    },
    /// Transcription au relâchement ; toujours après la dernière partielle.
    Final {
        text: String,
    },
    SpeechStarted,
    /// Phrase confiée à la synthèse, émise à son lancement : son texte exact.
    Utterance {
        text: String,
    },
    /// Fin du discours : dit jusqu'au bout, ou coupé.
    SpeechFinished {
        interrupted: bool,
    },
    /// Erreur survenue hors d'un appel (partielle, synthèse, flux micro).
    Error {
        message: String,
    },
}

/// Les trois backends du moteur ; des faux dans les tests.
pub struct Backends {
    pub source: Arc<dyn AudioSource>,
    pub transcriber: Arc<dyn Transcriber>,
    pub speaker: Arc<dyn Speaker>,
}

/// Le moteur vocal. `Send + Sync` : il se partage derrière un `Arc`. Aucune méthode ne
/// bloque le thread appelant ; les méthodes de parole ne font qu'envoyer un message.
pub struct VoiceEngine {
    events: broadcast::Sender<VoiceEvent>,
    source: Arc<dyn AudioSource>,
    transcriber: Arc<dyn Transcriber>,
    speech: SpeechQueue,
    /// La voix, pour choisir sa sortie (AP-13).
    speaker: Arc<dyn Speaker>,
    partial_interval: Duration,
    listening: Mutex<Option<Listening>>,
    /// Le processus de dictée, lancé à la première écoute ; absent des moteurs de test.
    dictation: Option<Arc<LocalDictation>>,
}

/// Un appui en cours.
struct Listening {
    capture: Box<dyn ActiveCapture>,
    sink: CaptureSink,
    turn: Arc<Turn>,
    partials: JoinHandle<()>,
    /// Micro ouvert, Alfred reste éveillé (AP-148).
    _busy: crate::kernel::busy::Busy,
}

impl VoiceEngine {
    /// Moteur complet : micro par défaut, voix configurée. Le processus de dictée locale ne démarre
    /// qu'à la première écoute (ou à [`VoiceEngine::warm_up`]) : la parole seule n'en a pas besoin.
    /// Dictée ou voix passent par un service (`ai_providers`) quand ils sont donnés. Un service
    /// de dictée reçoit ses partielles au plus toutes les 2 s : chacune est une requête.
    pub fn start_with(
        config: &VoiceConfig,
        transcriber: Option<Arc<dyn Transcriber>>,
        speaker_override: Option<Arc<dyn Speaker>>,
    ) -> Result<Self, VoiceError> {
        let (usual, qwen) = match speaker_override {
            Some(speaker) => (speaker, None),
            None => {
                config.check_speech()?;
                speaker(config)?
            }
        };
        let speaker: Arc<dyn Speaker> = Arc::new(Router::new(config, usual, qwen));
        let (transcriber, dictation, interval): (Arc<dyn Transcriber>, _, _) = match transcriber {
            Some(remote) => (remote, None, config.partial_interval().max(Duration::from_secs(2))),
            None => {
                let dictation = Arc::new(LocalDictation::new(config)?);
                (dictation.clone(), Some(dictation), config.partial_interval())
            }
        };
        let mut engine = Self::with_backends(Backends { source: Arc::new(CpalSource), transcriber, speaker }, interval);
        engine.dictation = dictation;
        Ok(engine)
    }

    /// Les noms que la dictée locale doit savoir écrire (`names.rs`).
    pub fn set_names(&self, names: Vec<String>) {
        if let Some(dictation) = &self.dictation {
            dictation.set_names(names);
        }
    }

    /// Lance le processus de dictée s'il ne tourne pas encore et attend que le modèle soit chargé.
    pub async fn warm_up(&self) -> Result<(), VoiceError> {
        match &self.dictation {
            Some(dictation) => dictation.warm_up().await,
            None => Ok(()),
        }
    }

    /// La dictée peut-elle servir (modèle présent) ? Sans attendre son chargement : le micro s'ouvre avant.
    pub fn check_dictation(&self) -> Result<(), VoiceError> {
        self.dictation.as_ref().map_or(Ok(()), |dictation| dictation.check())
    }

    /// L'appui en cours a-t-il reçu du son ? `None` : aucun appui.
    pub async fn hears(&self) -> Option<bool> {
        self.listening.lock().await.as_ref().map(|listening| listening.sink.len() > 0)
    }

    /// Moteur sur des backends fournis. À appeler depuis un runtime tokio (la file de
    /// parole y démarre sa tâche).
    pub fn with_backends(backends: Backends, partial_interval: Duration) -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let speaker = backends.speaker.clone();
        let speech = SpeechQueue::spawn(backends.speaker, events.clone());
        Self {
            speaker,
            events,
            source: backends.source,
            transcriber: backends.transcriber,
            speech,
            partial_interval,
            listening: Mutex::new(None),
            dictation: None,
        }
    }

    /// Nouvel abonné au flux d'événements (ceux d'avant l'abonnement sont perdus).
    pub fn subscribe(&self) -> broadcast::Receiver<VoiceEvent> {
        self.events.subscribe()
    }

    /// Ouvre le micro, après avoir coupé la parole en cours. Sans effet si l'écoute est
    /// déjà ouverte.
    pub async fn press(&self) -> Result<(), VoiceError> {
        self.open(super::audio::SAMPLE_RATE, true).await
    }

    /// Ouvre le micro sans rien transcrire au fil de l’eau : un enregistrement de voix, à `rate`.
    pub async fn record(&self, rate: u32) -> Result<(), VoiceError> {
        self.open(rate, false).await
    }

    async fn open(&self, rate: u32, transcribed: bool) -> Result<(), VoiceError> {
        self.speech.stop();
        let mut listening = self.listening.lock().await;
        if listening.is_some() {
            return Ok(());
        }
        let sink = CaptureSink::at(self.events.clone(), rate);
        let source = Arc::clone(&self.source);
        let source_sink = sink.clone();
        // Ouvrir un périphérique audio peut prendre quelques dizaines de ms.
        let capture = tokio::task::spawn_blocking(move || source.start(source_sink))
            .await
            .map_err(|_| VoiceError::Closed)??;
        let turn = Arc::new(Turn::new(self.events.clone()));
        let heard = stt::run_partials(Arc::clone(&self.transcriber), sink.clone(), Arc::clone(&turn), self.partial_interval);
        let partials = tokio::spawn(async move {
            if transcribed {
                heard.await;
            }
        });
        *listening = Some(Listening {
            capture,
            sink,
            turn,
            partials,
            _busy: crate::kernel::busy::hold(),
        });
        Ok(())
    }

    /// Le son de l'appui en cours, à suivre sans le vider ; `None` si le micro n'est pas ouvert.
    pub async fn listening_sink(&self) -> Option<CaptureSink> {
        self.listening.lock().await.as_ref().map(|listening| listening.sink.clone())
    }

    /// Ferme le micro et rend la transcription finale (vide pour un appui trop bref).
    /// Elle est aussi publiée en [`VoiceEvent::Final`].
    #[cfg(test)]
    pub async fn release(&self) -> Result<String, VoiceError> {
        let samples = self.end_listening().await?;
        self.finish(samples).await
    }

    /// Ferme le micro et rend le son de l'appui : le micro est libre avant la transcription. Un micro qui n'a donné
    /// que du silence parfait est en panne (coupé, ou refusé par le système) : personne ne se tait à ce point.
    pub async fn end_listening(&self) -> Result<Vec<f32>, VoiceError> {
        let listening = self.listening.lock().await.take();
        let Some(listening) = listening else {
            return Err(VoiceError::NotListening);
        };
        let samples = stop_listening(listening).await;
        if samples.len() >= MIN_FINAL_SAMPLES && samples.iter().all(|sample| sample.abs() < 1e-6) {
            return Err(VoiceError::Mute);
        }
        Ok(samples)
    }

    /// Transcrit le son d'un appui fini et publie [`VoiceEvent::Final`].
    pub async fn finish(&self, samples: Vec<f32>) -> Result<String, VoiceError> {
        let text = self.transcribe(samples).await?;
        let _ = self.events.send(VoiceEvent::Final { text: text.clone() });
        Ok(text)
    }

    /// Transcrit un extrait (vide pour un extrait trop bref).
    pub async fn transcribe(&self, samples: Vec<f32>) -> Result<String, VoiceError> {
        if samples.len() < MIN_FINAL_SAMPLES {
            return Ok(String::new());
        }
        self.transcriber.transcribe(samples).await
    }

    /// Ferme le micro sans rien transcrire.
    pub async fn cancel(&self) {
        if let Some(listening) = self.listening.lock().await.take() {
            stop_listening(listening).await;
        }
    }

    /// Fragment de texte à prononcer ; chaque phrase part dès qu'elle est complète.
    #[cfg(test)]
    pub fn speak_delta(&self, delta: &str) {
        self.speech.delta(delta, Voicing::Usual);
    }

    /// Comme [`Self::speak_delta`], avec la voix de cette phrase (AP-169).
    pub fn speak_delta_as(&self, delta: &str, voicing: Voicing) {
        self.speech.delta(delta, voicing);
    }

    /// Fin du texte : le reste est prononcé même sans ponctuation finale.
    pub fn finish_speech(&self) {
        self.speech.finish();
    }

    /// Joue aussi les phrases suivantes sur cette sortie (micro de réunion, AP-13) ; `false` si la voix ne le sait pas.
    pub fn route_speech(&self, also: Option<&str>) -> bool {
        self.speaker.route(also)
    }

    /// Coupe immédiatement la phrase en cours et oublie la suite.
    pub fn stop_speech(&self) {
        self.speech.stop();
    }

    /// Arrêt complet : parole coupée, micro fermé, processus de dictée arrêté.
    pub async fn shutdown(&self) {
        self.speech.stop();
        self.cancel().await;
        if let Some(dictation) = &self.dictation {
            dictation.shutdown().await;
        }
    }
}

/// La langue au sens de Qwen3-TTS.
fn qwen_language(code: &str) -> &'static str {
    match code {
        "en" => "english",
        "de" => "german",
        "es" => "spanish",
        "it" => "italian",
        "pt" => "portuguese",
        _ => "french",
    }
}

/// Choisit la voix de chaque phrase (AP-169) : l’habituelle, celle d’Alfred, une voix de la bibliothèque (Qwen, même
/// quand la voix habituelle est une autre), ou celle qu’on écoute dans les Réglages.
struct Router {
    usual: Arc<dyn Speaker>,
    /// Absent : le modèle de la voix d’Alfred n’est pas là, la voix habituelle parle.
    qwen: Option<QwenSpeaker>,
    system: SystemSpeaker,
    kokoro: Option<KokoroSpeaker>,
}

impl Router {
    fn new(config: &VoiceConfig, usual: Arc<dyn Speaker>, qwen: Option<QwenSpeaker>) -> Self {
        // Son processus ne démarre qu’à la première phrase d’une de ces voix.
        let qwen = qwen.or_else(|| {
            let there = |path: &Option<std::path::PathBuf>| path.as_ref().is_some_and(|path| super::adapters::disk::installed(path));
            (super::adapters::qwen_engine::available() && there(&config.qwen_talker) && there(&config.qwen_codec)).then(|| qwen_speaker(config).ok()).flatten()
        });
        Self { usual, qwen, system: SystemSpeaker::new(&config.voice, config.rate), kokoro: kokoro_speaker(config).ok() }
    }

    fn of(&self, voicing: &Voicing) -> &dyn Speaker {
        match voicing {
            Voicing::Clone(_) | Voicing::Alfred => self.qwen.as_ref().map_or(self.usual.as_ref(), |qwen| qwen),
            Voicing::Computer => &self.system,
            Voicing::Kokoro => self.kokoro.as_ref().map_or(self.usual.as_ref(), |kokoro| kokoro),
            Voicing::Usual => self.usual.as_ref(),
        }
    }
}

impl Speaker for Router {
    fn speak(&self, text: String) -> stt::BoxFuture<'static, Result<(), VoiceError>> {
        self.usual.speak(text)
    }

    fn speak_as(&self, text: String, voicing: &Voicing) -> stt::BoxFuture<'static, Result<(), VoiceError>> {
        self.of(voicing).speak_as(text, voicing)
    }

    fn prepare_ahead(&self, text: &str) {
        self.usual.prepare_ahead(text);
    }

    fn prepare_as(&self, text: &str, voicing: &Voicing) {
        self.of(voicing).prepare_as(text, voicing);
    }

    fn route(&self, also: Option<&str>) -> bool {
        self.usual.route(also)
    }
}

/// Qwen3-TTS, chargé avec la voix d’Alfred : les autres voix partent avec chaque phrase.
fn qwen_speaker(config: &VoiceConfig) -> Result<QwenSpeaker, VoiceError> {
    let required = |value: &Option<std::path::PathBuf>, name: &str| {
        value
            .clone()
            .ok_or_else(|| VoiceError::Config(format!("{name} absent")))
    };
    Ok(QwenSpeaker::new(QwenSettings {
        program: std::env::current_exe().map_err(|error| VoiceError::Config(crate::kernel::i18n::fr(format!("exécutable d'Alfred introuvable : {error}"))))?,
        flag: super::speech_worker::WORKER_FLAG.into(),
        talker: required(&config.qwen_talker, crate::kernel::i18n::fr("modèle de la voix"))?,
        codec: required(&config.qwen_codec, crate::kernel::i18n::fr("codec de la voix"))?,
        reference: required(&config.qwen_reference, crate::kernel::i18n::fr("échantillon de voix"))?,
        reference_text: config.qwen_reference_text.clone(),
        language: qwen_language(&config.language).into(),
    }))
}

type Built = (Arc<dyn Speaker>, Option<QwenSpeaker>);

/// La synthèse choisie dans les réglages.
fn speaker(config: &VoiceConfig) -> Result<Built, VoiceError> {
    if config.tts_backend == super::config::TTS_QWEN {
        let speaker = qwen_speaker(config)?;
        // Le modèle se charge tout de suite : la première phrase n'attend pas son chargement.
        speaker.warm_up();
        return Ok((Arc::new(speaker.clone()), Some(speaker)));
    }
    if config.tts_backend != "kokoro" {
        return Ok((Arc::new(SystemSpeaker::new(&config.voice, config.rate)), None));
    }
    Ok((Arc::new(kokoro_speaker(config)?), None))
}

fn kokoro_speaker(config: &VoiceConfig) -> Result<KokoroSpeaker, VoiceError> {
    let required = |value: &Option<std::path::PathBuf>, name: &str| {
        value
            .clone()
            .ok_or_else(|| VoiceError::Config(format!("{name} absent")))
    };
    Ok(KokoroSpeaker::new(
        required(&config.kokoro_python, crate::kernel::i18n::fr("Python de Kokoro"))?,
        required(&config.kokoro_model, crate::kernel::i18n::fr("modèle Kokoro"))?,
        required(&config.kokoro_voices, "voix Kokoro")?,
        config.kokoro_voice.clone(),
    ))
}

/// Ferme le micro et les partielles, et rend l'audio de l'appui.
async fn stop_listening(listening: Listening) -> Vec<f32> {
    let Listening {
        capture,
        sink,
        turn,
        partials,
        // Lâché à la sortie : le micro est alors fermé.
        _busy,
    } = listening;
    partials.abort();
    turn.close();
    let _ = tokio::task::spawn_blocking(move || capture.stop()).await;
    sink.take()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::stt::tests::SlowTranscriber;
    use super::super::tts::tests::{FakeSpeaker, Spoken};
    use super::*;
    use std::sync::Mutex as StdMutex;

    /// Fausse source : garde le sink pour que le test y pousse l'audio à la main.
    #[derive(Default)]
    struct FakeSource {
        sink: StdMutex<Option<CaptureSink>>,
        starts: StdMutex<usize>,
        stops: Arc<StdMutex<usize>>,
    }

    struct FakeCapture {
        stops: Arc<StdMutex<usize>>,
    }

    impl ActiveCapture for FakeCapture {
        fn stop(self: Box<Self>) {
            *self.stops.lock().unwrap() += 1;
        }
    }

    impl AudioSource for FakeSource {
        fn start(&self, sink: CaptureSink) -> Result<Box<dyn ActiveCapture>, VoiceError> {
            *self.sink.lock().unwrap() = Some(sink);
            *self.starts.lock().unwrap() += 1;
            Ok(Box::new(FakeCapture {
                stops: Arc::clone(&self.stops),
            }))
        }
    }

    impl FakeSource {
        fn push(&self, samples: &[f32]) {
            self.sink.lock().unwrap().as_ref().unwrap().push(samples);
        }
    }

    struct BrokenSource;

    impl AudioSource for BrokenSource {
        fn start(&self, _: CaptureSink) -> Result<Box<dyn ActiveCapture>, VoiceError> {
            Err(VoiceError::Capture("aucun périphérique d'entrée".into()))
        }
    }

    /// Moteur sans son ni micro, et les phrases que sa voix a commencées (essais d’autres modules).
    pub(crate) fn mute_engine() -> (Arc<VoiceEngine>, impl Fn() -> Vec<String>) {
        let speaker = Arc::new(FakeSpeaker::new(Duration::from_millis(1)));
        let engine = VoiceEngine::with_backends(
            Backends {
                source: Arc::new(FakeSource::default()),
                transcriber: Arc::new(SlowTranscriber::new(Duration::ZERO)),
                speaker: speaker.clone(),
            },
            Duration::from_millis(700),
        );
        let started = move || {
            let log = speaker.log();
            log.into_iter().filter_map(|said| if let Spoken::Started(text) = said { Some(text) } else { None }).collect()
        };
        (Arc::new(engine), started)
    }

    struct Fixture {
        engine: Arc<VoiceEngine>,
        source: Arc<FakeSource>,
        transcriber: Arc<SlowTranscriber>,
        speaker: Arc<FakeSpeaker>,
        events: broadcast::Receiver<VoiceEvent>,
    }

    fn fixture(transcription_delay: Duration) -> Fixture {
        let source = Arc::new(FakeSource::default());
        let transcriber = Arc::new(SlowTranscriber::new(transcription_delay));
        let speaker = Arc::new(FakeSpeaker::new(Duration::from_millis(50)));
        let engine = Arc::new(VoiceEngine::with_backends(
            Backends {
                source: source.clone(),
                transcriber: transcriber.clone(),
                speaker: speaker.clone(),
            },
            Duration::from_millis(700),
        ));
        let events = engine.subscribe();
        Fixture {
            engine,
            source,
            transcriber,
            speaker,
            events,
        }
    }

    fn drain(rx: &mut broadcast::Receiver<VoiceEvent>) -> Vec<VoiceEvent> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[tokio::test(start_paused = true)]
    async fn press_and_release_give_partials_then_the_final_transcript() {
        let mut f = fixture(Duration::from_millis(100));
        f.engine.press().await.unwrap();
        // Blocs décalés de 50 ms par rapport aux échéances (700 ms, 1,4 s) : pas d'ex æquo.
        tokio::time::sleep(Duration::from_millis(50)).await;
        for _ in 0..15 {
            f.source.push(&[0.2; 1_600]);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let text = f.engine.release().await.unwrap();
        assert_eq!(text, "24000 échantillons");
        assert_eq!(*f.source.stops.lock().unwrap(), 1);

        let events = drain(&mut f.events);
        let levels = events
            .iter()
            .filter(|e| matches!(e, VoiceEvent::Level { rms } if (rms - 0.2).abs() < 1e-6))
            .count();
        assert_eq!(levels, 30); // 1,5 s par fenêtres de 50 ms
        let partials: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                VoiceEvent::Partial { text } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            partials,
            vec![
                "11200 échantillons".to_string(),
                "22400 échantillons".into()
            ]
        );
        assert_eq!(
            events.last(),
            Some(&VoiceEvent::Final {
                text: "24000 échantillons".into()
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn following_a_press_leaves_its_audio_whole() {
        let f = fixture(Duration::from_millis(100));
        assert!(f.engine.listening_sink().await.is_none(), "micro fermé");
        f.engine.press().await.unwrap();
        f.source.push(&[0.2; 6_000]);
        let sink = f.engine.listening_sink().await.unwrap();
        assert_eq!(sink.since(0).len(), 6_000);
        f.source.push(&[0.2; 2_000]);
        assert_eq!(sink.since(6_000).len(), 2_000);
        assert!(sink.since(9_000).is_empty());
        assert_eq!(f.engine.release().await.unwrap(), "8000 échantillons");
    }

    #[tokio::test(start_paused = true)]
    async fn no_partial_arrives_after_the_final() {
        // Partielle lente, encore en vol au relâchement.
        let mut f = fixture(Duration::from_millis(600));
        f.engine.press().await.unwrap();
        f.source.push(&[0.2; 16_000]);
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(f.transcriber.calls.lock().unwrap().len(), 1);
        f.engine.release().await.unwrap();
        tokio::time::sleep(Duration::from_millis(2_000)).await;
        let events = drain(&mut f.events);
        assert!(matches!(events.last(), Some(VoiceEvent::Final { .. })));
        assert!(!events
            .iter()
            .any(|e| matches!(e, VoiceEvent::Partial { .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn press_interrupts_the_speech() {
        let mut f = fixture(Duration::from_millis(10));
        f.engine
            .speak_delta("Voici une longue réponse. Et une suite.");
        tokio::time::sleep(Duration::from_millis(100)).await;
        f.engine.press().await.unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(
            f.speaker.log(),
            vec![
                Spoken::Started("Voici une longue réponse.".into()),
                Spoken::Cut("Voici une longue réponse.".into()),
            ]
        );
        assert_eq!(
            drain(&mut f.events),
            vec![
                VoiceEvent::SpeechStarted,
                VoiceEvent::Utterance {
                    text: "Voici une longue réponse.".into()
                },
                VoiceEvent::SpeechFinished { interrupted: true }
            ]
        );
        // Un appui trop bref ne part pas en transcription.
        f.source.push(&[0.0; 1_000]);
        assert_eq!(f.engine.release().await.unwrap(), "");
        assert!(f.transcriber.calls.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn speech_goes_through_the_facade() {
        let mut f = fixture(Duration::from_millis(10));
        f.engine.speak_delta("Bonjour");
        f.engine.speak_delta(" Alexandre");
        f.engine.finish_speech();
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(
            f.speaker.log().last(),
            Some(&Spoken::Done("Bonjour Alexandre".into()))
        );
        f.engine.speak_delta("Encore une phrase. ");
        tokio::time::sleep(Duration::from_millis(100)).await;
        f.engine.stop_speech();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(
            f.speaker.log().last(),
            Some(&Spoken::Cut("Encore une phrase.".into()))
        );
        assert_eq!(
            drain(&mut f.events),
            vec![
                VoiceEvent::SpeechStarted,
                VoiceEvent::Utterance {
                    text: "Bonjour Alexandre".into()
                },
                VoiceEvent::SpeechFinished { interrupted: false },
                VoiceEvent::SpeechStarted,
                VoiceEvent::Utterance {
                    text: "Encore une phrase.".into()
                },
                VoiceEvent::SpeechFinished { interrupted: true },
            ]
        );
    }

    /// Le modèle se charge pendant que l'on parle : le micro donne déjà ses niveaux, et rien de ce qui est dit n'est perdu.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn the_microphone_opens_while_the_model_is_loading() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = fixture(Duration::ZERO);
        let dictation = Arc::new(super::super::dictation::tests::slow(dir.path(), 2));
        let engine = {
            let mut engine = VoiceEngine::with_backends(
                Backends { source: f.source.clone(), transcriber: dictation.clone(), speaker: f.speaker.clone() },
                Duration::from_millis(700),
            );
            engine.dictation = Some(dictation);
            Arc::new(engine)
        };
        f.events = engine.subscribe();
        let started = std::time::Instant::now();
        engine.check_dictation().unwrap();
        engine.press().await.unwrap();
        let loading = tokio::spawn({
            let engine = engine.clone();
            async move { engine.warm_up().await }
        });
        assert_eq!(engine.hears().await, Some(false));
        f.source.push(&[0.2; 32_000]);
        assert!(started.elapsed() < Duration::from_secs(1), "le micro n'attend pas le modèle");
        assert_eq!(engine.hears().await, Some(true));
        assert!(drain(&mut f.events).iter().any(|event| matches!(event, VoiceEvent::Level { .. })));
        assert_eq!(engine.release().await.unwrap(), "fr 32000");
        assert!(started.elapsed() >= Duration::from_secs(2));
        loading.await.unwrap().unwrap();
        engine.shutdown().await;
    }

    #[tokio::test]
    async fn a_microphone_that_gives_only_silence_is_a_failure() {
        let f = fixture(Duration::ZERO);
        f.engine.press().await.unwrap();
        f.source.push(&[0.0; 16_000]);
        assert!(matches!(f.engine.release().await, Err(VoiceError::Mute)));
        assert!(f.transcriber.calls.lock().unwrap().is_empty());
        // Une pièce calme n'est jamais un silence parfait.
        f.engine.press().await.unwrap();
        f.source.push(&[0.0001; 16_000]);
        assert_eq!(f.engine.release().await.unwrap(), "16000 échantillons");
    }

    #[tokio::test]
    async fn release_without_press_and_double_press() {
        let f = fixture(Duration::from_millis(1));
        assert!(matches!(
            f.engine.release().await,
            Err(VoiceError::NotListening)
        ));
        f.engine.press().await.unwrap();
        f.engine.press().await.unwrap();
        assert_eq!(*f.source.starts.lock().unwrap(), 1);
        f.engine.release().await.unwrap();
        assert!(matches!(
            f.engine.release().await,
            Err(VoiceError::NotListening)
        ));
    }

    #[tokio::test]
    async fn a_microphone_failure_is_returned_and_the_engine_recovers() {
        let engine = VoiceEngine::with_backends(
            Backends {
                source: Arc::new(BrokenSource),
                transcriber: Arc::new(SlowTranscriber::new(Duration::ZERO)),
                speaker: Arc::new(FakeSpeaker::new(Duration::ZERO)),
            },
            Duration::from_millis(700),
        );
        assert!(matches!(engine.press().await, Err(VoiceError::Capture(_))));
        assert!(matches!(
            engine.release().await,
            Err(VoiceError::NotListening)
        ));
    }

    #[tokio::test]
    async fn engine_calls_work_from_concurrent_tasks() {
        let f = fixture(Duration::from_millis(1));
        let engine = Arc::clone(&f.engine);
        let pressed = tokio::spawn(async move { engine.press().await });
        pressed.await.unwrap().unwrap();
        f.source.push(&[0.3; 16_000]);
        let engine = Arc::clone(&f.engine);
        let text = tokio::spawn(async move { engine.release().await })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(text, "16000 échantillons");
    }

    #[test]
    fn events_serialize_for_the_front() {
        let json = |event| serde_json::to_string(&event).unwrap();
        assert_eq!(
            json(VoiceEvent::Partial { text: "bon".into() }),
            r#"{"type":"partial","text":"bon"}"#
        );
        assert_eq!(
            json(VoiceEvent::SpeechStarted),
            r#"{"type":"speech_started"}"#
        );
        assert_eq!(
            json(VoiceEvent::SpeechFinished { interrupted: true }),
            r#"{"type":"speech_finished","interrupted":true}"#
        );
        assert_eq!(
            json(VoiceEvent::Utterance {
                text: "Bonjour.".into()
            }),
            r#"{"type":"utterance","text":"Bonjour."}"#
        );
    }
}
