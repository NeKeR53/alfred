//! Démarrer et arrêter une écoute : le micro s’ouvre, l’enregistreur et les tâches de fond partent, puis s’arrêtent.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use crate::kernel::contracts::user::{Activity as Signs, MeetingSign};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::state::AppState;
use crate::voice::api::Transcriber;
use crate::meetings::api::MeetingScreen;

use super::activity::activity;
use super::adapters::{store, files};
use super::folder::dir;
use super::library::SOUND_KEPT_DAYS;
use super::preferences::{settings, transcription_model_id, local_transcriber};
use super::recording::record;
use super::separating::{finish, LiveVoices, local_diarization, diarize_live, check_participants, check_people};
use super::status::{changed, set_status, add_notice};
use super::stored::{db, still_there, meeting_of, new_id, default_title, blocking};
use super::transcribing::{transcribe_chunks, no_transcription};
use super::{alfred, capture, chunker, cutter, followup, kept_followup, providers};

/// Attente la plus longue du transcripteur : au-delà, la réunion le dit au lieu de rester « en transcription ».
pub(super) const PREPARE_WAIT: Duration = Duration::from_secs(60);

/// Une panne connue tout de suite (modèle absent, pas de son du système) part avec la réponse du démarrage.
pub(super) const KNOWN_WAIT: Duration = Duration::from_millis(1_500);

/// L’enregistrement en cours est unique dans le processus : les essais qui en lancent ou en arrêtent un passent un par
/// un, sinon l’un arrête celui de l’autre.
#[cfg(test)]
pub(crate) static ONE_RECORDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Une réunion qui commence.
pub(super) struct NewRecording {
    pub(super) kind: Kind,
    pub(super) id: String,
    pub(super) title: String,
    pub(super) model: String,
    pub(super) participants: Option<u32>,
    pub(super) people: Vec<String>,
    /// Le titre est donné par qui lance l’enregistrement.
    pub(super) titled: bool,
}

/// Ce qu’on enregistre : une réunion, ou la conversation continue avec Alfred (AP-146).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Meeting,
    /// Des morceaux courts (la phrase part à son silence, en ms) et un son qui s’efface.
    Conversation { silence_ms: u32 },
}

pub(super) fn conversation_title() -> String {
    use chrono::Datelike;
    let now = chrono::Local::now();
    let (day, month, time) = (now.day(), crate::kernel::i18n::tr(crate::kernel::text::MONTHS[now.month0() as usize]), now.format("%H:%M"));
    // Titre gardé tel quel, dans la langue du moment.
    crate::kernel::i18n::tr(&format!("Conversation du {day} {month}, {time}"))
}

/// Au-delà, le micro ne s’est pas ouvert. Le micro lui-même a 8 s ([`capture`]) ; le reste couvre l’attente d’un autre
/// démarrage et des réglages.
pub(super) const OPENING_WAIT: Duration = Duration::from_millis(if cfg!(test) { 900 } else { 10_000 });

/// Écoutes dont le micro s’ouvre encore : « Arrêter » les abandonne.
#[track_caller]
pub(super) fn openings() -> crate::kernel::held::Guard<'static, std::collections::HashMap<String, Arc<tokio::sync::Notify>>> {
    static OPENINGS: OnceLock<crate::kernel::held::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Notify>>>> = OnceLock::new();
    OPENINGS.get_or_init(|| crate::kernel::held::Mutex::new("ouvertures", Default::default())).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// L’ouverture du micro d’une réunion : la pastille la montre dès la demande, elle a une fin, et « Arrêter » l’abandonne.
pub(super) struct Opening<'a> {
    pub(super) state: &'a Arc<AppState>,
    pub(super) id: String,
    pub(super) stopped: Arc<tokio::sync::Notify>,
}

impl<'a> Opening<'a> {
    pub(super) fn new(state: &'a Arc<AppState>, title: &str) -> Self {
        let (id, stopped) = (new_id(), Arc::new(tokio::sync::Notify::new()));
        openings().insert(id.clone(), stopped.clone());
        state.port::<dyn Signs>().meeting(state, &id, MeetingSign::Opening { title });
        Self { state, id, stopped }
    }

    /// Mène `work` au plus tard à [`OPENING_WAIT`]. Abandonné, un micro qui répond ensuite se referme seul.
    pub(super) async fn within<T>(&self, work: impl std::future::Future<Output = AppResult<T>>) -> AppResult<T> {
        tokio::select! {
            done = tokio::time::timeout(OPENING_WAIT, work) => done.unwrap_or_else(|_| {
                Err(AppError::new(format!("Enregistrement impossible : le micro ne répond pas. {}", capture::mic_help())))
            }),
            () = self.stopped.notified() => Err(AppError::new("L’écoute a été arrêtée avant que le micro s’ouvre.")),
        }
    }
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        openings().remove(&self.id);
        // L’enregistrement a pris la suite : lui seul ferme l’activité.
        if activity().recording.as_ref().is_none_or(|(id, _)| *id != self.id) {
            self.state.port::<dyn Signs>().meeting(self.state, &self.id, MeetingSign::Ended);
        }
    }
}

/// Commence l’enregistrement d’une réunion. Rend la réunion créée ; le micro enregistre quand elle revient. Le reste
/// (son du système, transcripteur, séparation des voix) se prépare pendant que le son s’écrit.
///
/// `open` ouvre le micro, puis le son du système si demandé : [`capture::open`], ou un micro d’essai.
pub(crate) async fn start_recording(
    state: &Arc<AppState>,
    title: Option<String>,
    participants: Option<u32>,
    people: Vec<String>,
    open: impl FnOnce(bool) -> Result<capture::Opened, String> + Send + 'static,
) -> AppResult<Value> {
    start_recording_of(state, Kind::Meeting, title, participants, people, open).await
}

/// Comme [`start_recording`], pour ce genre d’enregistrement.
pub(crate) async fn start_recording_of(
    state: &Arc<AppState>,
    kind: Kind,
    title: Option<String>,
    participants: Option<u32>,
    people: Vec<String>,
    open: impl FnOnce(bool) -> Result<capture::Opened, String> + Send + 'static,
) -> AppResult<Value> {
    // Deux démarrages à la fois (la page et un agent) ouvriraient deux fois le micro.
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let free = || match activity().recording.clone() {
        Some((id, _)) => Err(AppError::with_detail("Une réunion est déjà en cours d’enregistrement.", json!({ "id": id }))),
        None => Ok(()),
    };
    check_participants(participants)?;
    free()?;
    let titled = title.as_ref().is_some_and(|title| !title.trim().is_empty());
    let title = title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| match kind {
        Kind::Meeting => default_title(&crate::kernel::i18n::tr("Réunion")),
        Kind::Conversation { .. } => conversation_title(),
    });
    let opening = Opening::new(state, title.trim());
    let prepared = async {
        let starting = STARTING.lock().await;
        free()?;
        let (people, settings, model) = blocking(state, move |state| {
            // La base se relâche avant `settings`, qui la reprend : dans une même expression, ce fil s’attendrait
            // lui-même et tout Alfred avec lui.
            let people = check_people(&*db(state)?, people)?;
            Ok((people, settings(state)?, transcription_model_id(state)))
        })
        .await?;
        let system = settings.system_audio;
        let opened = tokio::task::spawn_blocking(move || open(system))
            .await
            .map_err(|_| AppError::new("Le micro ne s’ouvre pas."))?
            .map_err(|error| AppError::new(format!("Enregistrement impossible : {error}. {}", capture::mic_help())))?;
        Ok((starting, people, settings, model, opened))
    };
    let (_starting, people, settings, model, opened) = opening.within(prepared).await?;
    let transcriber = {
        let (state, settings) = (state.clone(), settings.clone());
        async move { providers::transcriber(&state, &settings.language, || local_transcriber(&state, &settings)).await.map(|(transcriber, _)| transcriber) }
    };
    let voices = {
        let state = state.clone();
        async move { local_diarization(&state).await }
    };
    let new = NewRecording { kind, id: opening.id.clone(), title: title.trim().to_string(), model, participants, people, titled };
    record_opened(state, &settings.language, new, opened, transcriber, voices).await
}

/// L’enregistreur part tout de suite sur les flux ouverts. `transcriber` et `voices` (la séparation suit-elle
/// l’enregistrement ?) se préparent en arrière-plan : les morceaux attendent dans leur file, relus dans le WAV.
pub(super) async fn record_opened(
    state: &Arc<AppState>,
    language: &str,
    new: NewRecording,
    opened: capture::Opened,
    transcriber: impl std::future::Future<Output = AppResult<Arc<dyn Transcriber>>> + Send + 'static,
    voices: impl std::future::Future<Output = bool> + Send + 'static,
) -> AppResult<Value> {
    let id = new.id.clone();
    files::create_meeting_folder(dir(state, &id)).await.map_err(|error| AppError::new(format!("Dossier des réunions inaccessible : {error}")))?;
    {
        let db = db(state)?;
        store::create(&db, &store::NewMeeting { id: &id, title: &new.title, source: "record", status: "recording", language, model: &new.model })?;
        if matches!(new.kind, Kind::Conversation { .. }) {
            store::set_kind(&db, &id, "conversation")?;
        }
        still_there(store::set_participants(&db, &id, new.participants)?)?;
        still_there(store::set_people(&db, &id, &new.people)?)?;
        if new.titled {
            kept_followup::set_titled(&db, &id)?;
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    activity().recording = Some((id.clone(), stop.clone()));
    // AP-13 : la pastille peut couper le morceau en cours et masquer la voix d’Alfred.
    let control = alfred::started(&id, &new.title);
    activity().busy.insert(id.clone(), 0.0);
    let (sender, receiver) = mpsc::unbounded_channel();
    let (prepared, transcriber_known) = tokio::sync::oneshot::channel();
    let (settled, system_known) = tokio::sync::oneshot::channel();
    let transcription = {
        let (state, id) = (state.clone(), id.clone());
        crate::kernel::blocking::spawn(async move {
            let transcriber = tokio::time::timeout(PREPARE_WAIT, transcriber)
                .await
                .unwrap_or_else(|_| Err(AppError::new("Le modèle de transcription ne répond pas : vérifiez-le dans Réglages › Modèles › Voir, entendre, chercher.")));
            if let Err(error) = &transcriber {
                add_notice(&state, &id, &no_transcription(error));
            }
            let _ = prepared.send(());
            transcribe_chunks(state, id, transcriber, receiver).await;
        })
    };
    let voices = {
        let (state, id, stop) = (state.clone(), id.clone(), stop.clone());
        crate::kernel::blocking::spawn(async move { if voices.await { diarize_live(state, id, stop).await } else { None } })
    };
    // Le fil de l’enregistrement n’est pas un fil de Tokio : il garde le runtime pour lancer la suite.
    let runtime = tokio::runtime::Handle::current();
    let recorder_state = state.clone();
    let recorder_id = id.clone();
    let cutter = match new.kind {
        Kind::Meeting => cutter::Cutter::default(),
        Kind::Conversation { silence_ms } => cutter::Cutter::cutting(chunker::Cutting::conversation(silence_ms)),
    };
    let recorder = std::thread::Builder::new().name("alfred-meeting-recorder".into()).spawn(move || {
        let result = record(&recorder_state, &recorder_id, opened, cutter, &stop, &sender, &control, settled);
        drop(sender);
        after_recording(&runtime, recorder_state, recorder_id, result, transcription, Some(voices));
    });
    if let Err(error) = recorder {
        activity().recording = None;
        activity().busy.remove(&id);
        alfred::ended(&id);
        let error = AppError::new(format!("Enregistrement impossible : {error}."));
        set_status(state, &id, "failed", Some(&error.message));
        return Err(error);
    }
    changed(state, &id);
    // AP-10 : l’enregistrement se voit dans la pastille, avec les niveaux du son, jusqu’à son arrêt.
    state.port::<dyn Signs>().meeting(state, &id, MeetingSign::Started { title: &new.title, continuous: new.kind != Kind::Meeting });
    let _ = tokio::time::timeout(KNOWN_WAIT, async { tokio::join!(transcriber_known, system_known) }).await;
    meeting_of(&*db(state)?, &id)
}

/// Après la boucle d’enregistrement, sur son fil (hors de Tokio) : la réunion passe en transcription, puis la
/// séparation des voix part sur `runtime`. Sans lui, `tokio::spawn` panique ici, et en release (`panic = "abort"`)
/// la panique fermait Alfred à chaque arrêt d’un enregistrement.
pub(super) fn after_recording(
    runtime: &tokio::runtime::Handle,
    state: Arc<AppState>,
    id: String,
    result: Result<(), String>,
    transcription: tokio::task::JoinHandle<()>,
    voices: Option<LiveVoices>,
) -> tokio::task::JoinHandle<()> {
    if let Err(error) = &result {
        add_notice(&state, &id, &format!("Enregistrement interrompu : {error}"));
    }
    activity().recording.take_if(|(current, _)| *current == id);
    alfred::ended(&id);
    keep_sound_until(&state, &id, chrono::Utc::now() + chrono::Duration::days(SOUND_KEPT_DAYS));
    // Dite tout de suite : l’analyse d’une heure peut durer.
    state.port::<dyn MeetingScreen>().recording_kept(&state, &id);
    followup::mark_pending(&state, &id);
    state.port::<dyn Signs>().meeting(&state, &id, MeetingSign::Ended);
    set_status(&state, &id, "transcribing", None);
    let _runtime = runtime.enter();
    crate::kernel::blocking::spawn(async move {
        let _ = transcription.await;
        finish(state.clone(), id.clone(), voices).await;
        followup::run(state, id).await;
    })
}

/// Une conversation : son son s’efface à `until`. Une réunion n’est pas touchée (la requête ne lit que les conversations).
pub(super) fn keep_sound_until(state: &AppState, id: &str, until: chrono::DateTime<chrono::Utc>) {
    if let Ok(db) = db(state) {
        let _ = store::set_audio_until(&db, id, &until.to_rfc3339());
    }
}

/// « Arrêter » de l’activité de la pastille (AP-10) : comme le bouton de la page des réunions.
pub fn stop_recording_from_pill(state: &AppState) -> AppResult<Value> {
    stop_recording(state)
}

pub(super) fn stop_recording(state: &AppState) -> AppResult<Value> {
    let Some((id, stop)) = activity().recording.clone() else {
        // Le micro s’ouvre encore : l’écoute s’abandonne.
        let opening: Vec<Arc<tokio::sync::Notify>> = openings().values().cloned().collect();
        if !opening.is_empty() {
            opening.iter().for_each(|opening| opening.notify_one());
            return Ok(json!({ "status": "cancelled" }));
        }
        return Err(AppError::new("Aucune réunion n’est en cours d’enregistrement."));
    };
    stop.store(true, Ordering::SeqCst);
    meeting_of(&*db(state)?, &id)
}
