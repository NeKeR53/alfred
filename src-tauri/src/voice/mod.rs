//! Voix d’Alfred : dictée (modèle local, avec transcribe.cpp) et lecture à voix haute (voix du système ou
//! Kokoro). Le moteur est repris d’Argos (`argos-voice`), sans l’écoute mains libres.
//!
//! Un seul micro pour toute l’application : la page Agent ou une page de l’espace l’ouvre, et seul celui qui l’a
//! ouvert peut le fermer. Une page de l’espace doit avoir l’accord de l’utilisateur (« le micro »), demandé une fois.
//! La lecture, elle, est une file unique : une nouvelle lecture coupe la précédente.

pub(crate) mod audio;
pub(crate) mod capture;
mod config;
pub(crate) mod dictation;
pub(crate) mod elsewhere;
mod engine;
mod error;
mod graphics;
pub(crate) mod names;
pub(crate) mod meeting_mic;
mod resample;
pub(crate) mod reply;
mod service;
mod sentences;
pub(crate) mod speech_model;
mod speech_worker;
pub(crate) mod stt;
mod stt_worker;
mod tts;
pub(crate) mod vad;
pub(crate) mod output;
pub(crate) mod files;
pub(crate) mod dictation_models;

use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::{broadcast, Mutex};

pub use config::VoiceConfig;
pub use speech_worker::{main as speech_worker_main, WORKER_FLAG as SPEECH_WORKER_FLAG};
pub use stt_worker::{main as stt_worker_main, WORKER_FLAG as STT_WORKER_FLAG};
pub use engine::{VoiceEngine, VoiceEvent};
pub use error::VoiceError;

use crate::app_db;
use crate::error::{arg, AppError, AppResult};
use crate::permissions::{self, Subject};
use crate::state::AppState;

/// Réglage de l’application qui garde la configuration vocale.
const SETTING: &str = "voice";
/// Événement poussé vers l’interface, avec un [`VoiceEvent`] pour charge.
const EVENT: &str = "voice:event";
/// Garde-fou d’une lecture attendue jusqu’au bout.
const MAX_SPEECH: Duration = Duration::from_secs(600);
/// Texte lu en une fois, au plus.
const MAX_SPEECH_CHARS: usize = 20_000;
/// Refus d’ouvrir le micro quand l’utilisateur a bloqué la dictée.
const DICTATION_BLOCKED: &str = "La dictée est bloquée (Réglages › Voix).";
/// Propriétaire de l’écoute ouverte depuis la page Agent.
const AGENT_OWNER: &str = "agent";
/// Propriétaire de l’écoute ouverte par le raccourci de la pastille (AP-2).
pub(crate) const PILL_OWNER: &str = "pill";

#[derive(Default)]
struct Voice {
    /// Moteur construit à la première utilisation, refait quand les réglages changent.
    engine: Mutex<Option<Arc<VoiceEngine>>>,
    /// Qui écoute : `agent`, ou la clé d’accord de la page (`page:module/page`).
    owner: StdMutex<Option<String>>,
}

fn voice() -> &'static Voice {
    static VOICE: OnceLock<Voice> = OnceLock::new();
    VOICE.get_or_init(Voice::default)
}

#[track_caller]

fn lock_db(state: &AppState) -> AppResult<crate::held::Guard<'_, rusqlite::Connection>> {
    state
        .app_db
        .lock()
        .map_err(|_| AppError::new("La base d’Alfred est indisponible."))
}

/// Les messages de `VoiceError` tels que `voice_error` les rend (majuscule, point final) : relevés dans `fr.json`
/// pour être traduits. `error.rs` les écrit dans ses attributs, que le relevé ne lit pas.
#[allow(dead_code)] // lue par `scripts/rust-messages.mjs`, jamais appelée : sans elle, ces textes perdent leur traduction
fn voice_error_texts(value: &str, program: &str) -> [String; 8] {
    [
        crate::i18n::fr(format!("Réglages vocaux invalides : {value}.")),
        crate::i18n::fr(format!("Modèle de dictée introuvable : {value}.")),
        crate::i18n::fr(format!("Impossible de lancer {program} : {value}.")),
        crate::i18n::fr(format!("Transcription impossible : {value}.")),
        crate::i18n::fr(format!("Micro indisponible : {value}.")),
        crate::i18n::fr(format!("Synthèse vocale impossible : {value}.")),
        crate::i18n::fr("Aucune écoute en cours.".to_string()),
        crate::i18n::fr("Moteur vocal arrêté.".to_string()),
    ]
}

fn voice_error(error: VoiceError) -> AppError {
    if matches!(error, VoiceError::Mute) {
        return mute_error();
    }
    let text = error.to_string();
    let mut chars = text.chars();
    let first = chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default();
    AppError::new(format!("{first}{}.", chars.as_str().trim_end_matches('.')))
}

/// Le micro est ouvert mais ne donne rien : la panne, et le geste à faire.
fn mute_error() -> AppError {
    AppError::new(format!("Le micro ne donne aucun son. {}", crate::meetings::capture::mic_help()))
}

/// La voix d’Alfred : l’échantillon cloné par Qwen3-TTS.
const ALFRED_REFERENCE: &[u8] = include_bytes!("alfred-majordome.wav");

/// Dossier des fichiers de la voix : environnement Python de Qwen, échantillon.
fn voice_dir(state: &AppState) -> std::path::PathBuf {
    state.data_dir.join("voice")
}

pub(crate) use graphics::fits_alfred_voice;

/// La voix qui sert vraiment, d’après les réglages enregistrés, ce qui est téléchargé et la carte graphique.
pub(crate) fn backend_in_use(state: &AppState, config: &VoiceConfig) -> String {
    let wanted = crate::ai_local::read_wanted(state, crate::ai_providers::Capability::Speech).as_deref() == Some(config::TTS_QWEN);
    graphics::backend_in_use(&config.tts_backend, speech_model::paths().is_some(), wanted, fits_alfred_voice()).to_string()
}

/// Les réglages, avec les chemins par défaut de la voix d’Alfred : le Python qu’Alfred installe, et
/// l’échantillon fourni avec l’application (écrit au besoin dans le dossier de la voix).
fn effective_config(state: &AppState) -> AppResult<VoiceConfig> {
    let mut config = load_config(state)?;
    // Niveau de Whisper choisi : son fichier dans le cache, ou ce qui manque.
    if let Some(level) = config.whisper_level.clone() {
        match dictation_models::find(&level).and_then(dictation_models::Level::path) {
            Some(path) => config.whisper_model = path,
            None => {
                config.whisper_model = std::path::PathBuf::new();
                config.whisper_missing = Some(level);
            }
        }
    }
    config.tts_backend = backend_in_use(state, &config);
    if let Some((talker, codec)) = speech_model::paths() {
        (config.qwen_talker, config.qwen_codec) = (Some(talker), Some(codec));
    }
    if config.qwen_reference.is_none() {
        let path = voice_dir(state).join("alfred-majordome.wav");
        let current =
            std::fs::metadata(&path).map(|meta| meta.len() == ALFRED_REFERENCE.len() as u64);
        if !matches!(current, Ok(true)) {
            std::fs::create_dir_all(voice_dir(state))
                .and_then(|_| std::fs::write(&path, ALFRED_REFERENCE))
                .map_err(|error| {
                    AppError::new(format!("Écriture de la voix d’Alfred impossible : {error}"))
                })?;
        }
        config.qwen_reference = Some(path);
        config.qwen_reference_text = config::ALFRED_REFERENCE_TEXT.into();
    }
    Ok(config)
}

/// Le modèle de transcription local choisi dans Réglages → Modèles d’IA : le même pour la dictée, les réunions et
/// les fichiers audio, quel que soit son moteur (Parakeet, Qwen3-ASR, Whisper ou un fichier).
#[derive(Debug, Clone, PartialEq)]
pub struct DictationChoice {
    /// Identifiant du modèle téléchargé par Alfred ; `None` : un fichier indiqué à la main.
    pub id: Option<String>,
    /// Nom montré à l’utilisateur.
    pub label: String,
    /// Son fichier, s’il est sur cet ordinateur.
    pub path: Option<std::path::PathBuf>,
}

/// Le message d’un modèle choisi mais absent : il nomme ce modèle et dit où le télécharger.
pub fn missing_model_message(label: &str) -> String {
    crate::i18n::fr(format!("Le modèle {label} n’est pas téléchargé : téléchargez-le dans Réglages › Modèles › Voir, entendre, chercher."))
}

/// Le modèle de transcription choisi, présent ou non. Rien de choisi : une erreur qui dit où choisir.
pub fn dictation_choice(state: &AppState) -> AppResult<DictationChoice> {
    let config = load_config(state)?;
    if let Some(id) = config.whisper_level {
        let level = dictation_models::find(&id)
            .ok_or_else(|| AppError::new(format!("Modèle de transcription inconnu : {id}.")))?;
        return Ok(DictationChoice { id: Some(level.id.to_string()), label: level.label.to_string(), path: level.path() });
    }
    let file = config::expand_home(&config.whisper_model);
    if file.as_os_str().is_empty() {
        return Err(AppError::new(
            "Aucun modèle de transcription n’est choisi : Réglages › Modèles › Voir, entendre, chercher.",
        ));
    }
    let label = file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| file.display().to_string());
    Ok(DictationChoice { id: None, label, path: file.is_file().then_some(file) })
}

/// La dictée locale est-elle prête (modèle choisi et présent) ? Sans écrire sur le disque.
pub fn dictation_ready(state: &AppState) -> bool {
    let Ok(mut config) = load_config(state) else { return false };
    if let Some(level) = config.whisper_level.clone() {
        match dictation_models::find(&level).and_then(dictation_models::Level::path) {
            Some(path) => config.whisper_model = path,
            None => return false,
        }
    }
    config.check().is_ok()
}

/// Range les réglages de la voix tels quels (sans relancer le moteur).
pub fn save_config(state: &AppState, config: &VoiceConfig) -> AppResult<()> {
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)
}

pub fn load_config(state: &AppState) -> AppResult<VoiceConfig> {
    let stored = app_db::get_setting(&*lock_db(state)?, SETTING)?;
    Ok(stored
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default())
}

/// Le moteur, construit au besoin, et la tâche qui relaie ses événements à l’interface.
async fn engine(state: &Arc<AppState>) -> AppResult<Arc<VoiceEngine>> {
    let mut config = effective_config(state)?;
    if !config.enabled {
        return Err(AppError::new(
            "La voix est désactivée (Réglages › Voix).",
        ));
    }
    let mut slot = voice().engine.lock().await;
    if let Some(engine) = slot.as_ref() {
        return Ok(engine.clone());
    }
    // Un service (le sien, celui d’Alfred) pour la dictée ou la voix : rien de local à charger pour elle.
    let (transcriber, speaker) = services(state, &config).await?;
    // Voix d’Alfred pas encore installée : la voix du système parle en attendant.
    if config.tts_backend == config::TTS_QWEN && config.check_speech().is_err() {
        config.tts_backend = config::TTS_SYSTEM.into();
    }
    let engine = Arc::new(VoiceEngine::start_with(&config, transcriber, speaker).map_err(voice_error)?);
    let mut events = engine.subscribe();
    let relay = Arc::downgrade(state);
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => match relay.upgrade() {
                    Some(state) => {
                        // Une erreur du moteur part dans la langue de l’utilisateur.
                        let mut value = serde_json::to_value(&event).unwrap_or(Value::Null);
                        crate::i18n::translate_fields(&mut value, &["message", "error"]);
                        state.emit(EVENT, value)
                    }
                    None => return,
                },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    *slot = Some(engine.clone());
    Ok(engine)
}

type Services = (Option<Arc<dyn stt::Transcriber>>, Option<Arc<dyn tts::Speaker>>);

/// La dictée et la voix d’un service, si l’utilisateur les y envoie (`ai_providers`).
async fn services(state: &Arc<AppState>, config: &VoiceConfig) -> AppResult<Services> {
    use crate::ai_providers::{resolve, Capability};
    let transcriber = resolve(state, Capability::Transcription)
        .await?
        .remote()
        .map(|remote| Arc::new(service::ServiceTranscriber::new(remote.clone(), &config.language)) as Arc<dyn stt::Transcriber>);
    let speaker = resolve(state, Capability::Speech)
        .await?
        .remote()
        .map(|remote| Arc::new(service::ServiceSpeaker::new(remote.clone())) as Arc<dyn tts::Speaker>);
    Ok((transcriber, speaker))
}

/// Relit les noms à savoir écrire, en arrière-plan : le micro s’ouvre sans les attendre, et la phrase se transcrit plus
/// tard, quand ils sont là.
fn refresh_names(state: &Arc<AppState>, engine: &Arc<VoiceEngine>) {
    let (state, engine) = (state.clone(), engine.clone());
    tokio::task::spawn_blocking(move || engine.set_names(names::known(&state)));
}

/// La dictée passe-t-elle par un service ?
async fn remote_dictation(state: &Arc<AppState>) -> bool {
    crate::ai_providers::resolve(state, crate::ai_providers::Capability::Transcription)
        .await
        .is_ok_and(|provider| provider.remote().is_some())
}

/// Suit ce qui coupe la voix (AP-89). Charge la voix d’Alfred et le modèle de dictée en arrière-plan, pour que la première lecture et la
/// première dictée n’attendent pas leur chargement (≈ 10 s). Rien si la voix est coupée.
pub fn preload(state: Arc<AppState>) {
    reply::watch_muted(&state);
    tokio::spawn(async move {
        let Ok(config) = effective_config(&state) else {
            return;
        };
        // Seuls les modèles lents à charger méritent d’être préparés : la voix du système parle tout de suite.
        let alfred_voice = config.tts_backend == config::TTS_QWEN && config.check_speech().is_ok();
        let dictation = config.check().is_ok() && !remote_dictation(&state).await;
        if !config.enabled || !(alfred_voice || dictation) {
            return;
        }
        // Construire le moteur lance le processus de la voix d’Alfred, qui charge et préchauffe son modèle.
        let Ok(engine) = engine(&state).await else {
            return;
        };
        if dictation {
            let _ = engine.warm_up().await;
        }
    });
}

/// Active ou coupe la voix. Coupée, le moteur s’arrête et rend sa mémoire ; activée, il se recharge.
async fn set_enabled(state: &Arc<AppState>, enabled: bool) -> AppResult<Value> {
    let mut config = load_config(state)?;
    config.enabled = enabled;
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)?;
    reset().await;
    if enabled {
        preload(state.clone());
    }
    status(state)
}

/// Bloque ou permet la dictée, et active ou non la lecture des notifications, sans recharger le moteur. Bloquer la
/// dictée ferme le micro s’il est ouvert, sans rien transcrire.
async fn set_preferences(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let dictation: Option<bool> = crate::error::opt_arg(args, "dictation")?;
    let read_notifications: Option<bool> = crate::error::opt_arg(args, "readNotifications")?;
    let pause_send_ms: Option<u64> = crate::error::opt_arg(args, "pauseSendMs")?;
    let read_pill_typed: Option<bool> = crate::error::opt_arg(args, "readPillTyped")?;
    let mut config = load_config(state)?;
    if let Some(read_pill_typed) = read_pill_typed {
        config.read_pill_typed = read_pill_typed;
    }
    if let Some(pause) = pause_send_ms {
        config.pause_send_ms = pause.min(10_000);
    }
    if let Some(dictation) = dictation {
        config.dictation = dictation;
    }
    if let Some(read_notifications) = read_notifications {
        config.read_notifications = read_notifications;
    }
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)?;
    if dictation == Some(false) && owner().is_some() {
        if let Some(engine) = voice().engine.lock().await.as_ref() {
            engine.cancel().await;
        }
        set_owner(None);
    }
    status(state)
}

/// Un fournisseur de la dictée ou de la voix a changé (`ai_providers`) : le moteur se refait au prochain usage, et
/// se recharge en arrière-plan si la voix est active.
pub async fn reload(state: &Arc<AppState>) {
    reset().await;
    preload(state.clone());
}

/// Arrête le moteur (micro, lecture, processus de dictée) ; le prochain usage le refait avec les réglages du moment.
async fn reset() {
    let engine = voice().engine.lock().await.take();
    if let Some(engine) = engine {
        engine.shutdown().await;
    }
    *voice()
        .owner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

fn owner() -> Option<String> {
    voice()
        .owner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Qui tient le micro d’Alfred. Pendant une réunion, ce que l’utilisateur lui dit ne va pas dans la transcription.
fn set_owner(value: Option<String>) {
    let mut slot = voice().owner.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    crate::meetings::alfred::dictation(value.is_some());
    *slot = value;
}

/// Joue un court extrait de réunion sur le haut-parleur, jusqu’à sa fin ou `stop`.
pub(crate) fn play_clip(samples: &[f32], rate: u32, stop: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    speech_worker::play_clip(samples, rate, stop)
}

fn describe(owner: &str) -> String {
    match owner.strip_prefix("page:") {
        Some(page) => crate::i18n::fr(format!("la page {page}")),
        None if owner == PILL_OWNER => crate::i18n::fr("la pastille").into(),
        None => crate::i18n::fr("la page Agent").into(),
    }
}

/// Un micro ouvert donne du son tout de suite ; un casque Bluetooth met deux ou trois secondes à passer en appel.
const MUTE_AFTER: Duration = Duration::from_secs(4);

/// Numéro de l’appui en cours : la veille d’un appui fini ne touche pas au suivant.
static PRESS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Ouvre le micro pour `who`, tout de suite : le modèle de dictée se charge pendant que l’utilisateur parle, et la
/// transcription l’attend. Seule l’absence du modèle, connue sans rien charger, empêche l’ouverture.
pub(crate) async fn listen_start(state: &Arc<AppState>, who: &str) -> AppResult<Value> {
    if !effective_config(state)?.dictation {
        return Err(AppError::new(DICTATION_BLOCKED));
    }
    match owner() {
        Some(current) if current == who => return Ok(Value::Null),
        Some(current) => {
            return Err(AppError::new(format!(
                "Le micro est déjà utilisé par {}.",
                describe(&current)
            )))
        }
        None => {}
    }
    let engine = engine(state).await?;
    engine.check_dictation().map_err(voice_error)?;
    refresh_names(state, &engine);
    // Une autre écoute a pu s’ouvrir pendant la construction du moteur.
    {
        let mut slot = voice()
            .owner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match slot.as_deref() {
            Some(current) if current != who => {
                return Err(AppError::new(format!(
                    "Le micro est déjà utilisé par {}.",
                    describe(current)
                )))
            }
            _ => {
                crate::meetings::alfred::dictation(true);
                *slot = Some(who.to_string());
            }
        }
    }
    if let Err(error) = engine.press().await {
        set_owner(None);
        return Err(voice_error(error));
    }
    let press = PRESS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    crate::blocking::spawn(watch_press(state.clone(), engine, who.to_string(), press));
    Ok(Value::Null)
}

/// Veille un appui : le modèle qui ne se charge pas et le micro muet se disent pendant l’écoute, pas après.
async fn watch_press(state: Arc<AppState>, engine: Arc<VoiceEngine>, who: String, press: u64) {
    let current = || PRESS.load(std::sync::atomic::Ordering::SeqCst) == press && owner().as_deref() == Some(who.as_str());
    // Une tâche à part : relâcher la touche ne coupe pas le chargement, que la transcription attend.
    let warming = crate::blocking::spawn({
        let engine = engine.clone();
        async move { engine.warm_up().await }
    });
    let loading = async {
        match warming.await.unwrap_or(Ok(())) {
            Ok(()) | Err(VoiceError::Closed) => std::future::pending().await,
            // Une page l’apprend par sa transcription en direct, qui échoue de même.
            Err(_) if who != PILL_OWNER => std::future::pending().await,
            Err(error) => voice_error(error),
        }
    };
    let mute = async {
        tokio::time::sleep(MUTE_AFTER).await;
        if engine.hears().await == Some(false) { Some(mute_error()) } else { None }
    };
    tokio::pin!(loading, mute);
    let mut listened = false;
    let mut poll = tokio::time::interval(Duration::from_millis(250));
    let error = loop {
        tokio::select! {
            error = &mut loading => break error,
            heard = &mut mute, if !listened => match heard {
                Some(error) => break error,
                None => listened = true,
            },
            _ = poll.tick() => if !current() { return },
        }
    };
    if !current() {
        return;
    }
    log::warn!("Dictée : {}", error.message);
    if who == PILL_OWNER {
        crate::pill::listening_failed(&state, &error.message).await;
    } else {
        // La page garde son écoute : elle la ferme elle-même, et la panne se dit.
        let mut value = json!({ "type": "error", "message": error.message });
        crate::i18n::translate_fields(&mut value, &["message"]);
        state.emit(EVENT, value);
    }
}

fn ensure_owner(who: &str) -> AppResult<()> {
    match owner() {
        Some(current) if current == who => Ok(()),
        Some(current) => Err(AppError::new(format!(
            "Le micro est utilisé par {}.",
            describe(&current)
        ))),
        None => Err(AppError::new("Aucune écoute n’est en cours.")),
    }
}

/// Le son de la dictée de `who`, à suivre sans le vider ; `None` tant que son micro n’est pas ouvert.
pub(crate) async fn listen_sink(state: &Arc<AppState>, who: &str) -> Option<capture::CaptureSink> {
    if owner().as_deref() != Some(who) {
        return None;
    }
    engine(state).await.ok()?.listening_sink().await
}

pub(crate) async fn listen_stop(state: &Arc<AppState>, who: &str) -> AppResult<Value> {
    let text = listen_end(state, who).await?.text().await?;
    Ok(json!({ "text": text }))
}

/// Le son d’un appui fini, micro déjà fermé.
pub(crate) struct Heard {
    engine: Arc<VoiceEngine>,
    samples: Vec<f32>,
}

impl Heard {
    /// Le texte dit ; attend le chargement du modèle s’il n’est pas fini.
    pub(crate) async fn text(self) -> AppResult<String> {
        self.engine.finish(self.samples).await.map_err(voice_error)
    }
}

/// Ferme le micro et le rend, sans attendre la transcription.
pub(crate) async fn listen_end(state: &Arc<AppState>, who: &str) -> AppResult<Heard> {
    ensure_owner(who)?;
    let engine = engine(state).await?;
    let samples = engine.end_listening().await;
    set_owner(None);
    Ok(Heard { engine, samples: samples.map_err(voice_error)? })
}

pub(crate) async fn listen_cancel(state: &Arc<AppState>, who: &str) -> AppResult<Value> {
    if owner().as_deref() != Some(who) {
        return Ok(Value::Null);
    }
    engine(state).await?.cancel().await;
    set_owner(None);
    Ok(Value::Null)
}

/// Micro ouvert pour une conversation vocale continue (AP-12) : l’appelant relève les échantillons et les transcrit
/// phrase par phrase. Rien n’est gardé ailleurs que dans ce tampon, vidé à chaque relevé.
pub(crate) struct Stream {
    engine: Arc<VoiceEngine>,
    sink: capture::CaptureSink,
    who: String,
}

impl Stream {
    /// Les échantillons arrivés depuis le dernier relevé (16 kHz mono).
    pub(crate) fn take(&self) -> Vec<f32> {
        self.sink.take()
    }

    pub(crate) async fn transcribe(&self, samples: Vec<f32>) -> AppResult<String> {
        self.engine.transcribe(samples).await.map_err(voice_error)
    }

    /// Transcrit la phrase en cours, la montre et la rend. Une panne ne se dit pas ici : la transcription de la phrase
    /// entière la dira.
    pub(crate) async fn partial(&self, state: &AppState, samples: Vec<f32>) -> Option<String> {
        match self.engine.transcribe(samples).await {
            Ok(text) if !text.is_empty() => {
                state.emit(EVENT, json!({ "type": "partial", "text": text }));
                Some(text)
            }
            Ok(_) => None,
            Err(error) => {
                log::debug!("Texte de la phrase en cours non lu : {error}");
                None
            }
        }
    }

    /// Le temps entre deux textes de la phrase en cours, comme pour la dictée.
    pub(crate) fn partial_interval(&self) -> std::time::Duration {
        self.engine.partial_interval()
    }

    /// Ferme le micro et le rend.
    pub(crate) async fn close(self) {
        self.engine.close_stream().await;
        if owner().as_deref() == Some(self.who.as_str()) {
            set_owner(None);
        }
    }
}

/// Ouvre le micro pour `who`, en continu (AP-12). Comme [`listen_start`] : dictée permise, micro libre ou déjà à
/// `who` (son appui en cours est alors fermé sans transcription). Le modèle se charge micro ouvert ; la première
/// phrase attend sa transcription.
pub(crate) async fn stream_open(state: &Arc<AppState>, who: &str) -> AppResult<Stream> {
    if !effective_config(state)?.dictation {
        return Err(AppError::new(DICTATION_BLOCKED));
    }
    if let Some(current) = owner().filter(|current| current != who) {
        return Err(AppError::new(format!("Le micro est déjà utilisé par {}.", describe(&current))));
    }
    let engine = engine(state).await?;
    engine.check_dictation().map_err(voice_error)?;
    refresh_names(state, &engine);
    {
        let mut slot = voice().owner.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match slot.as_deref() {
            Some(current) if current != who => {
                return Err(AppError::new(format!("Le micro est déjà utilisé par {}.", describe(current))))
            }
            _ => {
                crate::meetings::alfred::dictation(true);
                *slot = Some(who.to_string());
            }
        }
    }
    match engine.open_stream().await {
        Ok(sink) => {
            let loading = engine.clone();
            crate::blocking::spawn(async move { loading.warm_up().await });
            Ok(Stream { engine, sink, who: who.to_string() })
        }
        Err(error) => {
            set_owner(None);
            Err(voice_error(error))
        }
    }
}

/// Lit `text` à voix haute, après avoir coupé la lecture en cours, et attend la fin. `interrupted` : la lecture a
/// été coupée (par une autre, par l’ouverture du micro ou par « Arrêter »).
async fn speak(state: &Arc<AppState>, text: &str, speaker: &reply::Speaker) -> AppResult<Value> {
    speak_with_start(state, text, None, speaker).await
}

/// Comme [`speak`] ; `started` est prévenu quand la voix se fait entendre (mesure de la latence, AP-12).
///
/// Seul chemin de la voix d’Alfred : ce qui se fait entendre s’écrit ici dans son fil, avec son origine (AP-66).
pub(crate) async fn speak_with_start(
    state: &Arc<AppState>,
    text: &str,
    mut started_signal: Option<tokio::sync::oneshot::Sender<()>>,
    speaker: &reply::Speaker,
) -> AppResult<Value> {
    let text: String = text.chars().take(MAX_SPEECH_CHARS).collect();
    if text.trim().is_empty() {
        return Ok(json!({ "interrupted": false }));
    }
    let engine = engine(state).await?;
    let mut events = engine.subscribe();
    engine.stop_speech();
    engine.speak_delta(&text);
    engine.finish_speech();
    let mut started = false;
    let mut failure = None;
    let waited = tokio::time::timeout(MAX_SPEECH, async {
        loop {
            match events.recv().await {
                Ok(VoiceEvent::SpeechStarted) => {
                    if !started {
                        reply::keep_spoken(state, &text, speaker);
                    }
                    started = true;
                    if let Some(signal) = started_signal.take() {
                        let _ = signal.send(());
                    }
                }
                Ok(VoiceEvent::Error { message }) if started => failure = Some(message),
                Ok(VoiceEvent::SpeechFinished { interrupted }) if started => return interrupted,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return true,
            }
        }
    })
    .await;
    let interrupted = match waited {
        Ok(interrupted) => interrupted,
        Err(_) => {
            engine.stop_speech();
            true
        }
    };
    match failure {
        Some(message) if !interrupted => {
            Err(AppError::new(format!("Lecture impossible : {message}")))
        }
        _ => Ok(json!({ "interrupted": interrupted })),
    }
}

/// La voix d’Alfred joue aussi sur `also` (le micro de réunion, AP-13), ou revient à la seule sortie par défaut.
/// Seule la voix d’Alfred (Qwen, en local) sait choisir sa sortie : une autre voix est refusée avec la raison.
pub(crate) async fn route_speech(state: &Arc<AppState>, also: Option<&str>) -> AppResult<()> {
    if also.is_none() {
        if let Some(engine) = voice().engine.lock().await.as_ref() {
            engine.route_speech(None);
        }
        return Ok(());
    }
    let engine = engine(state).await?;
    if engine.route_speech(also) {
        Ok(())
    } else {
        Err(AppError::new(
            "Pour parler dans la réunion, Alfred a besoin de sa propre voix, installée sur ce poste (Réglages › Voix › Alfred parle).",
        ))
    }
}

async fn stop_speaking() -> AppResult<Value> {
    if let Some(engine) = voice().engine.lock().await.as_ref() {
        engine.stop_speech();
    }
    Ok(Value::Null)
}

/// État pour les Réglages et le bouton micro : la dictée est-elle réglée ?
fn status(state: &AppState) -> AppResult<Value> {
    use crate::ai_providers::{uses_service, Capability};
    let config = effective_config(state)?;
    // Une dictée ou une voix par un service n’a pas de modèle local à installer.
    let remote_listen = uses_service(state, Capability::Transcription);
    let remote_speak = uses_service(state, Capability::Speech);
    let listen = config
        .check()
        .err()
        .filter(|_| !remote_listen)
        .map(|error| voice_error(error).message);
    let speak = config
        .check_speech()
        .err()
        .filter(|_| !remote_speak)
        .map(|error| voice_error(error).message);
    Ok(json!({
        "configured": config.configured() || remote_listen,
        "service": { "transcription": remote_listen, "speech": remote_speak },
        "listenError": listen,
        "speakError": speak,
        "listening": owner().is_some(),
        "readReplies": config.read_replies,
        "readPillTyped": config.read_pill_typed,
        "enabled": config.enabled,
        "dictation": config.dictation,
        "readNotifications": config.read_notifications,
        "pauseSendMs": config.pause_send_ms,
        "qwenInstalled": config.qwen_talker.is_some(),
        "qwenDownload": speech_model::progress(),
    }))
}

/// Les modèles de dictée, pour Réglages.
fn whisper_levels(state: &AppState) -> AppResult<Value> {
    let config = load_config(state)?;
    Ok(dictation_models::status(
        config.whisper_level.as_deref(),
        &config.whisper_model,
    ))
}

/// Choisit un niveau déjà téléchargé : la dictée s’en sert tout de suite (le moteur est refait).
pub(crate) async fn use_whisper_level(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let level = dictation_models::find(id)
        .ok_or_else(|| AppError::new(format!("Modèle de dictée inconnu : {id}.")))?;
    if level.path().is_none() {
        return Err(AppError::new(missing_model_message(level.label)));
    }
    let mut config = load_config(state)?;
    config.whisper_level = Some(level.id.to_string());
    app_db::set_setting(&*lock_db(state)?, SETTING, &serde_json::to_value(config)?)?;
    reset().await;
    preload(state.clone());
    state.emit(dictation_models::EVENT, Value::Null);
    whisper_levels(state)
}

/// Supprime un niveau téléchargé pour libérer la place. Si c’est celui de la dictée, le moteur est arrêté : la
/// dictée dit alors que le niveau n’est plus téléchargé, jusqu’à ce qu’un autre soit choisi.
async fn remove_whisper_level(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let level = dictation_models::find(id)
        .ok_or_else(|| AppError::new(format!("Modèle de dictée inconnu : {id}.")))?;
    if dictation_models::downloading() == Some(level.id) {
        return Err(AppError::new(format!(
            "{id} est en cours de téléchargement : attendez la fin pour le supprimer."
        )));
    }
    let in_use = load_config(state)?.whisper_level.as_deref() == Some(level.id);
    if in_use {
        // Le processus de dictée lâche le fichier avant qu’il soit effacé.
        reset().await;
    }
    level
        .spec
        .remove_from_cache(&crate::model_files::hub_cache())
        .map_err(|error| AppError::new(format!("{id} n’a pas pu être supprimé : {error}.")))?;
    state.emit(dictation_models::EVENT, Value::Null);
    whisper_levels(state)
}

/// Télécharge un niveau par la source des modèles ; une fois là, la dictée s’en sert.
fn download_whisper_level(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    dictation_models::download(state.clone(), id, |state, level| async move {
        if let Err(error) = use_whisper_level(&state, level).await {
            log::warn!("[voix] niveau {level} téléchargé mais pas choisi : {}", error.message);
        }
    })?;
    whisper_levels(state)
}

/// Voix du système, pour les choisir dans les Réglages : `{ id, label, language }`.
async fn system_voices() -> AppResult<Value> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("say")
            .args(["-v", "?"])
            .output()
            .await
            .map_err(|error| AppError::new(format!("Liste des voix indisponible : {error}")))?;
        let voices: Vec<Value> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(parse_say_voice)
            .collect();
        Ok(Value::Array(voices))
    }
    #[cfg(windows)]
    {
        const SCRIPT: &str = "Add-Type -AssemblyName System.Speech; \
            (New-Object System.Speech.Synthesis.SpeechSynthesizer).GetInstalledVoices() | \
            ForEach-Object { $v = $_.VoiceInfo; [pscustomobject]@{ id = $v.Name; label = \"$($v.Name) ($($v.Gender), $($v.Age))\"; language = $v.Culture.Name } } | \
            ConvertTo-Json -Compress";
        let output = tokio::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .creation_flags(0x0800_0000)
            .output()
            .await
            .map_err(|error| AppError::new(format!("Liste des voix indisponible : {error}")))?;
        let value: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Array(vec![]));
        Ok(if value.is_object() {
            Value::Array(vec![value])
        } else {
            value
        })
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Ok(Value::Array(vec![]))
    }
}

/// Une ligne de `say -v '?'` : « Grandpa (Français (France)) fr_FR    # Bonjour… ».
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_say_voice(line: &str) -> Option<Value> {
    let (head, _) = line.split_once('#')?;
    let head = head.trim_end();
    let (name, language) = head.rsplit_once(char::is_whitespace)?;
    let name = name.trim();
    let valid = language.len() >= 5 && language.as_bytes()[2] == b'_';
    (valid && !name.is_empty())
        .then(|| json!({ "id": name, "label": name, "language": language.replace('_', "-") }))
}

/// Une page de l’espace : le micro demande l’accord de l’utilisateur, une fois.
async fn page_owner(state: &Arc<AppState>, args: &Value, microphone: bool) -> AppResult<String> {
    let subject: Subject = arg(args, "subject")?;
    if subject.kind == "function" {
        return Err(AppError::new(
            "Une fonction ne peut pas utiliser le micro : seule une page le peut.",
        ));
    }
    if microphone {
        // Dictée bloquée : refusée avant même de demander l’accord du micro.
        if !effective_config(state)?.dictation {
            return Err(AppError::new(DICTATION_BLOCKED));
        }
        permissions::ensure(state, &subject, "voice:microphone", crate::i18n::fr("le micro")).await?;
    }
    Ok(subject.key())
}

pub async fn handle(
    state: &Arc<AppState>,
    command: &str,
    args: &Value,
) -> Option<AppResult<Value>> {
    let result = match command {
        "voice.settings.get" => {
            load_config(state).and_then(|mut config| {
                config.tts_backend = backend_in_use(state, &config);
                Ok(serde_json::to_value(config)?)
            })
        }
        "voice.settings.set" => match arg::<VoiceConfig>(args, "config") {
            Ok(config) => {
                let saved = (|| {
                    // La voix d’Alfred choisie le reste jusqu’à son téléchargement, même sans carte graphique : la
                    // lecture rend la voix qui sert, donc « qwen » ici est un choix.
                    let wanted = (config.tts_backend == config::TTS_QWEN).then_some(config::TTS_QWEN);
                    crate::ai_local::write_wanted(state, crate::ai_providers::Capability::Speech, wanted)?;
                    app_db::set_setting(
                        &*lock_db(state)?,
                        SETTING,
                        &serde_json::to_value(config.expanded())?,
                    )
                })();
                reset().await;
                preload(state.clone());
                saved.and_then(|_| status(state))
            }
            Err(error) => Err(error),
        },
        "voice.enabled.set" => match arg::<bool>(args, "enabled") {
            Ok(enabled) => set_enabled(state, enabled).await,
            Err(error) => Err(error),
        },
        "voice.preferences.set" => set_preferences(state, args).await,
        "voice.meetingMic.state" | "voice.meetingMic.set" => meeting_mic::command(state, command, args).await,
        "voice.status" => status(state),
        "voice.muted" => Ok(json!({ "reason": reply::muted() })),
        "voice.qwen.install" => speech_model::download(state.clone(), |state| async move {
            reset().await;
            preload(state);
        })
        .and_then(|()| status(state)),
        "voice.whisper.levels" => whisper_levels(state),
        "voice.whisper.use" => match arg::<String>(args, "level") {
            Ok(level) => use_whisper_level(state, &level).await,
            Err(error) => Err(error),
        },
        "voice.whisper.remove" => match arg::<String>(args, "level") {
            Ok(level) => remove_whisper_level(state, &level).await,
            Err(error) => Err(error),
        },
        "voice.whisper.download" => match arg::<String>(args, "level") {
            Ok(level) => download_whisper_level(state, &level),
            Err(error) => Err(error),
        },
        "voice.voices" => system_voices().await,
        "voice.listen.start" => listen_start(state, AGENT_OWNER).await,
        "voice.listen.stop" => listen_stop(state, AGENT_OWNER).await,
        "voice.listen.cancel" => listen_cancel(state, AGENT_OWNER).await,
        // Notification lue à voix haute : jamais par-dessus une réponse d’Alfred (AP-38), ni pendant un appel (AP-62).
        "voice.speak" if args["notification"] == true && (reply::yields_notification() || reply::silenced(false).await) => Ok(json!({ "interrupted": false })),
        "voice.speak" if args["notification"] == true => match arg::<String>(args, "text") {
            Ok(text) => {
                let speaker = reply::Speaker { source: Some(crate::i18n::tr("Notification")), ..Default::default() };
                reply::until_a_call(speak(state, &text, &speaker)).await.unwrap_or_else(|| Ok(json!({ "interrupted": true })))
            }
            Err(error) => Err(error),
        },
        // L’essai d’une voix, lancé par l’utilisateur dans les Réglages : il se fait toujours entendre.
        "voice.speak" => match arg::<String>(args, "text") {
            Ok(text) => speak(state, &text, &reply::Speaker::default()).await,
            Err(error) => Err(error),
        },
        "voice.speak.stop" => stop_speaking().await,
        // Alfred est arrêté : rien de ce qu’il allait dire ne se dit (AP-80).
        "voice.hush" => {
            reply::hush().await;
            Ok(Value::Null)
        }
        // Réponse à une demande dictée : seulement l’utile (AP-11, `reply.rs`).
        "voice.reply.speak" => reply::speak_turn(state, args).await,
        "frame.voice.listen.start" => match page_owner(state, args, true).await {
            Ok(who) => listen_start(state, &who).await,
            Err(error) => Err(error),
        },
        "frame.voice.listen.stop" => match page_owner(state, args, false).await {
            Ok(who) => listen_stop(state, &who).await,
            Err(error) => Err(error),
        },
        "frame.voice.listen.cancel" => match page_owner(state, args, false).await {
            Ok(who) => listen_cancel(state, &who).await,
            Err(error) => Err(error),
        },
        // Parler n’expose rien : une page ou une fonction lit sans accord. Elle se tait comme Alfred (AP-72).
        "frame.voice.speak" if reply::silenced(true).await => Ok(json!({ "interrupted": true })),
        "frame.voice.speak" => match arg::<String>(args, "text") {
            Ok(text) => reply::until_a_call(speak(state, &text, &reply::Speaker::of_module(state, &args["subject"])))
                .await
                .unwrap_or_else(|| Ok(json!({ "interrupted": true }))),
            Err(error) => Err(error),
        },
        "frame.voice.speak.stop" => stop_speaking().await,
        "voice.transcribe" => files::of_path(state, args).await,
        "frame.voice.transcribe" => files::of_module(state, args).await,
        "frame.voice.transcribe.cancel" => files::cancel_of_module(args),
        _ => return None,
    };
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_errors_read_as_sentences() {
        let error = voice_error(VoiceError::Config("la voix Kokoro est obligatoire".into()));
        assert_eq!(
            error.message,
            "Réglages vocaux invalides : la voix Kokoro est obligatoire."
        );
    }

    #[test]
    fn say_voices_are_parsed() {
        let voice = parse_say_voice(
            "Grandpa (Français (France)) fr_FR    # Bonjour, je m’appelle Grandpa.",
        )
        .unwrap();
        assert_eq!(voice["id"], "Grandpa (Français (France))");
        assert_eq!(voice["language"], "fr-FR");
        assert_eq!(
            parse_say_voice("Jacques             fr_FR    # Bonjour").unwrap()["id"].clone(),
            json!("Jacques")
        );
        assert!(parse_say_voice("ligne sans dièse").is_none());
    }

    #[test]
    fn owners_are_named_for_the_user() {
        assert_eq!(describe("agent"), "la page Agent");
        assert_eq!(describe("page:notes/liste"), "la page notes/liste");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn settings_round_trip_and_status_explain_what_is_missing() {
        let (state, _dir) = crate::clients::testing::test_state();
        let status = handle(&state, "voice.status", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status["configured"], false);
        assert!(status["listenError"]
            .as_str()
            .unwrap()
            .contains("modèle de dictée"));
        // Par défaut, la voix d’Alfred ; tant qu’elle n’est pas téléchargée, Réglages le dit. Sans carte graphique, la
        // voix du système : rien ne manque.
        let installed = speech_model::paths().is_some();
        assert_eq!(status["qwenInstalled"], installed);
        if !installed && !fits_alfred_voice() {
            assert!(status["speakError"].is_null(), "{status}");
        } else if !installed {
            let reason = status["speakError"].as_str().unwrap();
            assert!(reason.contains("pas installée") || reason.contains("n'existe pas"), "{reason}");
        }

        let config = VoiceConfig {
            language: "en".into(),
            read_replies: false,
            ..VoiceConfig::default()
        };
        handle(&state, "voice.settings.set", &json!({ "config": config }))
            .await
            .unwrap()
            .unwrap();
        let stored = handle(&state, "voice.settings.get", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored["language"], "en");
        assert_eq!(stored["readReplies"], false);
    }

    /// La voix choisie dans Réglages › Voix reste choisie, téléchargée ou non, avec ou sans carte graphique.
    #[tokio::test]
    async fn the_voice_chosen_in_the_settings_stays_chosen() {
        let (state, _dir) = crate::clients::testing::test_state();
        let wanted = || crate::ai_local::read_wanted(&state, crate::ai_providers::Capability::Speech);
        for (backend, wish) in [(config::TTS_QWEN, Some("qwen")), (config::TTS_SYSTEM, None)] {
            let config = json!({ "ttsBackend": backend });
            handle(&state, "voice.settings.set", &json!({ "config": config })).await.unwrap().unwrap();
            let stored = handle(&state, "voice.settings.get", &json!({})).await.unwrap().unwrap();
            assert_eq!(stored["ttsBackend"], backend);
            assert_eq!(wanted().as_deref(), wish);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_disabled_voice_neither_speaks_nor_listens() {
        let (state, _dir) = crate::clients::testing::test_state();
        let status = handle(&state, "voice.enabled.set", &json!({ "enabled": false }))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status["enabled"], false);
        let error = handle(&state, "voice.speak", &json!({ "text": "Bonjour." }))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(
            error.message,
            "La voix est désactivée (Réglages › Voix)."
        );
        let error = handle(&state, "voice.listen.start", &json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(
            error.message,
            "La voix est désactivée (Réglages › Voix)."
        );
        let stored = handle(&state, "voice.settings.get", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored["enabled"], false);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn blocked_dictation_keeps_the_microphone_closed() {
        let (state, _dir) = crate::clients::testing::test_state();
        let status = handle(
            &state,
            "voice.preferences.set",
            &json!({ "dictation": false, "readNotifications": true }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(status["dictation"], false);
        assert_eq!(status["readNotifications"], true);
        assert_eq!(
            status["enabled"], true,
            "la voix reste active pour la lecture"
        );
        let error = handle(&state, "voice.listen.start", &json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, DICTATION_BLOCKED);
        let subject = json!({ "kind": "page", "module": "notes", "reference": "notes/dicter" });
        let error = handle(
            &state,
            "frame.voice.listen.start",
            &json!({ "subject": subject }),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error.message, DICTATION_BLOCKED);
        let stored = handle(&state, "voice.settings.get", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored["dictation"], false);
        assert_eq!(stored["readNotifications"], true);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_function_cannot_open_the_microphone() {
        let (state, _dir) = crate::clients::testing::test_state();
        let subject = json!({ "kind": "function", "module": "notes", "reference": "notes/dicter" });
        let error = handle(
            &state,
            "frame.voice.listen.start",
            &json!({ "subject": subject }),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert!(error.message.contains("seule une page"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn whisper_levels_are_listed_with_their_size_and_the_advice() {
        let (state, _dir) = crate::clients::testing::test_state();
        let levels = handle(&state, "voice.whisper.levels", &json!({}))
            .await
            .unwrap()
            .unwrap();
        let ids: Vec<&str> = levels["levels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|level| level["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids[0], "parakeet-ultra");
        assert!(ids.ends_with(&["tiny", "base", "small", "medium", "large-v3-turbo", "large-v3"]));
        assert_eq!(levels["levels"][0]["file"], "parakeet-ultra-Q8_0.gguf");
        assert!(levels["levels"][0]["bytes"].as_u64().unwrap() > 700_000_000);
        assert_eq!(levels["recommended"], "parakeet-ultra");
        assert_eq!(levels["current"], Value::Null);
        assert_eq!(levels["custom"], Value::Null);
        let error = handle(&state, "voice.whisper.download", &json!({ "level": "large-v2" }))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, "Modèle de dictée inconnu : large-v2.");
        let error = handle(&state, "voice.whisper.remove", &json!({ "level": "large-v2" }))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, "Modèle de dictée inconnu : large-v2.");
        // Un fichier ggml indiqué à la main reste possible, sans niveau.
        let config = VoiceConfig {
            whisper_model: "/m/ggml.bin".into(),
            ..VoiceConfig::default()
        };
        handle(&state, "voice.settings.set", &json!({ "config": config }))
            .await
            .unwrap()
            .unwrap();
        let levels = handle(&state, "voice.whisper.levels", &json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(levels["custom"], "/m/ggml.bin");
        assert_eq!(levels["current"], Value::Null);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stopping_without_listening_is_explained() {
        let (state, _dir) = crate::clients::testing::test_state();
        let error = handle(&state, "voice.listen.stop", &json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.message, "Aucune écoute n’est en cours.");
    }
}
