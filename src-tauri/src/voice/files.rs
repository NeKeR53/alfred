//! Transcription d'un fichier audio en texte (`voice.transcribe`) : un vocal reçu, un mémo. Toujours sur cet
//! ordinateur, avec le modèle de transcription choisi dans les Réglages, dans un processus à part de la dictée et des
//! réunions. Rien n'est gardé : ni réunion, ni copie du son.
//!
//! Un seul fichier à la fois, les suivants attendent leur tour ; entre deux morceaux, une dictée en cours passe devant.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::{watch, Mutex};
use tokio::time::Instant;

use super::audio::{read_range, SAMPLE_RATE};
use super::dictation::LocalDictation;
use super::stt::{BoxFuture, Transcribed, Transcriber};
use super::{VoiceConfig, VoiceError};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::accounts::api::Subject;
use crate::functions::api::ModuleData;
use crate::meetings::api::{Models, Recording};
use crate::kernel::state::AppState;

/// Un son plus court se transcrit d'un seul tenant ; au-delà, il est coupé sur ses silences, comme une réunion.
const WHOLE: u64 = 25 * SAMPLE_RATE as u64;
/// Sous ce niveau, il n'y a rien à transcrire : un modèle invente du texte sur du silence.
const SILENCE: f32 = 0.004;
/// Attente au plus derrière une dictée (une conversation vocale garde le micro ouvert longtemps).
const YIELD_AT_MOST: Duration = Duration::from_secs(20);
const YIELD_STEP: Duration = Duration::from_millis(200);
/// Début du nom des sons décodés, retirés dès la fin.
const SCRATCH: &str = "transcription-";

/// Un processus de dictée propre à son appelant (réunion, fichier), arrêté quand plus personne ne s'en sert.
struct Owned(Arc<LocalDictation>);

impl Transcriber for Owned {
    fn transcribe_timed(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<Transcribed, VoiceError>> {
        self.0.transcribe_timed(samples)
    }

    fn transcribe_scored(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<(String, Option<f32>), VoiceError>> {
        self.0.transcribe_scored(samples)
    }

    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        self.0.transcribe(samples)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        let dictation = self.0.clone();
        crate::kernel::blocking::spawn(async move { dictation.shutdown().await });
    }
}

/// Un transcripteur local à part de la dictée, avec le fichier de modèle `model`. Le modèle se charge à la première
/// transcription.
pub(crate) fn own_transcriber(state: &AppState, model: PathBuf, language: &str) -> AppResult<Arc<dyn Transcriber>> {
    let config = VoiceConfig { whisper_model: model, language: language.to_string(), ..Default::default() };
    let dictation = LocalDictation::new(&config).map_err(|error| AppError::new(error.to_string()))?;
    dictation.set_names(crate::kernel::blocking::run(|| super::names::known(state)));
    Ok(Arc::new(Owned(Arc::new(dictation))))
}

// --- Transcriptions en cours ---------------------------------------------------------------------------------------

struct Entry {
    number: u64,
    /// Qui l'a demandée (le cadre d'une page, une fonction, un agent).
    holder: String,
    file: String,
    stop: watch::Sender<bool>,
}

static RUNNING: StdMutex<Vec<Entry>> = StdMutex::new(Vec::new());

/// Retire la transcription de la liste, quelle que soit sa fin.
struct Running(u64);

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.lock().unwrap_or_else(PoisonError::into_inner).retain(|entry| entry.number != self.0);
    }
}

fn enroll(holder: &str, file: &str) -> (Running, watch::Receiver<bool>) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let (stop, stopped) = watch::channel(false);
    let entry = Entry { number, holder: holder.to_string(), file: file.to_string(), stop };
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner).push(entry);
    (Running(number), stopped)
}

/// Arrête les transcriptions de `holder` : celles de `file`, ou toutes. Rend leur nombre.
fn cancel(holder: &str, file: Option<&str>) -> usize {
    let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut stopped = 0;
    for entry in running.iter().filter(|entry| entry.holder == holder && file.is_none_or(|file| entry.file == file)) {
        entry.stop.send_replace(true);
        stopped += 1;
    }
    stopped
}

// --- Transcription -------------------------------------------------------------------------------------------------

/// Le son décodé, retiré quand plus personne ne le lit ni ne l'écrit.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        crate::kernel::adapters::best_effort::remove_file(&self.0);
    }
}

/// Lève le drapeau quand la transcription est lâchée : le décodage s'arrête.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Retire un son décodé laissé par un arrêt brutal d'Alfred.
fn sweep(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(SCRATCH) {
            crate::kernel::adapters::best_effort::remove_file(&entry.path());
        }
    }
}

/// Laisse passer une dictée en cours.
async fn yield_to(dictating: &(dyn Fn() -> bool + Sync)) {
    let since = Instant::now();
    while dictating() && since.elapsed() < YIELD_AT_MOST {
        tokio::time::sleep(YIELD_STEP).await;
    }
}

/// Décode `input` puis le transcrit, morceau par morceau. Un morceau perdu est une erreur : un texte à trous passerait
/// pour le texte entier.
async fn read_out(
    transcriber: &dyn Transcriber,
    input: PathBuf,
    dir: PathBuf,
    dictating: &(dyn Fn() -> bool + Sync),
    meetings: Arc<dyn Recording>,
) -> AppResult<Value> {
    let stop = StopOnDrop(Arc::new(AtomicBool::new(false)));
    let scratch = Arc::new(Scratch(dir.join(format!("{SCRATCH}{}.wav", uuid::Uuid::new_v4().simple()))));
    let (output, stopped) = (scratch.clone(), stop.0.clone());
    let (mut cutter, decoder) = (meetings.cutter(), meetings.clone());
    let decoded = tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        sweep(&dir);
        let mut chunks = Vec::new();
        let total = decoder.read_sound(&input, &output.0, SAMPLE_RATE, &mut |samples| {
            chunks.extend(cutter(Some(samples)));
            !stopped.load(Ordering::SeqCst)
        })?;
        chunks.extend(cutter(None));
        Ok::<_, String>((total, chunks))
    });
    let (total, chunks) = decoded
        .await
        .map_err(|_| AppError::new("La lecture du fichier audio s’est arrêtée."))?
        .map_err(|error| AppError::new(format!("Fichier audio illisible : {error}.")))?;
    let parts: Vec<(u64, u64)> = match total {
        0..=WHOLE => vec![(0, total)],
        _ => chunks,
    };
    let mut said: Vec<String> = Vec::new();
    for (start, end) in parts {
        let source = scratch.clone();
        let samples = tokio::task::spawn_blocking(move || read_range(&source.0, start, end))
            .await
            .map_err(|_| AppError::new("La lecture du fichier audio s’est arrêtée."))?
            .map_err(|error| AppError::new(format!("Fichier audio illisible : {error}.")))?;
        if samples.iter().all(|sample| sample.abs() < SILENCE) {
            continue;
        }
        yield_to(dictating).await;
        let text = transcriber.transcribe(samples).await.map_err(super::voice_error)?;
        if !meetings.invented(&text) {
            said.push(text.trim().to_string());
        }
    }
    Ok(json!({ "text": said.join(" "), "durationMs": total * 1000 / SAMPLE_RATE as u64 }))
}

/// Transcrit `input` pour `holder`. L'absence de modèle se dit tout de suite, sans lire le fichier.
pub(super) async fn transcribe(state: &Arc<AppState>, input: PathBuf, holder: &str, file: &str) -> AppResult<Value> {
    static TURN: Mutex<()> = Mutex::const_new(());
    if !input.is_file() {
        return Err(AppError::new(format!("Fichier introuvable : {}.", input.display())));
    }
    let (_, model) = state.port::<dyn Models>().transcription_model(state)?;
    let language = super::load_config(state)?.language;
    let (_running, mut stopped) = enroll(holder, file);
    let work = async {
        let _turn = TURN.lock().await;
        let transcriber = own_transcriber(state, model, &language)?;
        let meetings = state.port::<dyn Recording>();
        read_out(transcriber.as_ref(), input, super::voice_dir(state), &|| super::owner().is_some(), meetings).await
    };
    let cancelled = async {
        let _ = stopped.wait_for(|stopped| *stopped).await;
    };
    tokio::select! {
        done = work => done,
        () = cancelled => Err(AppError::new("La transcription a été arrêtée.")),
    }
}

/// Qui demande : le cadre lui-même (`holder`), sinon la page ou la fonction.
fn holder_of(args: &Value, subject: &Subject) -> AppResult<String> {
    Ok(opt_arg::<String>(args, "holder")?.unwrap_or_else(|| subject.key()))
}

/// `voice.transcribe(id)` d'une page ou d'une fonction : un fichier de son module.
pub(super) async fn of_module(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let id: String = arg(args, "id")?;
    let holder = holder_of(args, &subject)?;
    let space = state.space()?;
    let path = crate::kernel::blocking::run(|| state.port::<dyn ModuleData>().file_path(&space, &subject.module, &id))?;
    transcribe(state, path, &holder, &id).await
}

/// `voice.cancelTranscription(id)` : `id` omis, toutes celles de l'appelant.
pub(super) fn cancel_of_module(args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let file: Option<String> = opt_arg(args, "id")?;
    Ok(json!({ "cancelled": cancel(&holder_of(args, &subject)?, file.as_deref()) }))
}

/// Un fichier de l'ordinateur, pour un agent (`transcribe_audio` avec `textOnly`).
pub(super) async fn of_path(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let path: String = arg(args, "path")?;
    transcribe(state, PathBuf::from(&path), "agent", &path).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::audio_file;

    fn meetings() -> Arc<dyn Recording> {
        crate::accounts::clients::testing::test_state().0.port::<dyn Recording>()
    }

    /// Un vocal comme ceux de Telegram : OGG, Opus, 48 kHz mono, paquets de 20 ms. Deux secondes d'un son à 440 Hz.
    const VOCAL: &[u8] = include_bytes!("essai-vocal.ogg");

    /// Rend la longueur de chaque morceau reçu, ou la réponse donnée.
    struct Fake {
        heard: StdMutex<Vec<Vec<f32>>>,
        reply: Result<&'static str, &'static str>,
    }

    impl Fake {
        fn new(reply: Result<&'static str, &'static str>) -> Self {
            Self { heard: StdMutex::default(), reply }
        }
    }

    impl Transcriber for Fake {
        fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
            self.heard.lock().unwrap().push(samples);
            let reply = self.reply.map(str::to_string).map_err(|error| VoiceError::Transcription(error.to_string()));
            Box::pin(async move { reply })
        }
    }

    fn wav(path: &Path, seconds: &[(f32, f32)]) {
        let mut writer = audio_file::create(path, 1).unwrap();
        for (length, level) in seconds {
            for index in 0..(length * SAMPLE_RATE as f32) as usize {
                writer.write_sample(audio_file::to_i16((index as f32 * 0.2).sin() * level)).unwrap();
            }
        }
        writer.finalize().unwrap();
    }

    fn left(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(SCRATCH)).count()
    }

    #[tokio::test]
    async fn a_telegram_voice_message_is_decoded_and_transcribed_whole() {
        let dir = tempfile::tempdir().unwrap();
        // Sans extension utile : Telegram nomme ses vocaux `file_12.oga`.
        let input = dir.path().join("file_12.oga");
        std::fs::write(&input, VOCAL).unwrap();
        // Un reste d'un arrêt brutal part au passage.
        std::fs::write(dir.path().join(format!("{SCRATCH}vieux.wav")), b"x").unwrap();
        let fake = Fake::new(Ok(" Bonjour Alfred. "));
        let read = read_out(&fake, input, dir.path().to_path_buf(), &|| false, meetings()).await.unwrap();
        assert_eq!(read["text"], json!("Bonjour Alfred."));
        let duration = read["durationMs"].as_u64().unwrap();
        assert!((1_900..=2_100).contains(&duration), "{duration} ms");
        let heard = fake.heard.lock().unwrap();
        assert_eq!(heard.len(), 1, "un vocal court se transcrit d'un seul tenant");
        // Le son décodé est bien le 440 Hz d'origine : deux passages par zéro par période.
        let middle = &heard[0][8_000..24_000];
        let crossings = middle.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count();
        assert!((860..=900).contains(&crossings), "{crossings} passages par zéro en une seconde");
        let level = super::super::audio::rms(middle);
        assert!((0.05..0.5).contains(&level), "niveau {level}");
        assert_eq!(left(dir.path()), 0, "le son décodé ne reste pas sur le disque");
    }

    #[tokio::test]
    async fn a_long_sound_is_cut_and_a_lost_piece_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("long.wav");
        wav(&input, &[(1.0, 0.0), (10.0, 0.3), (1.0, 0.0), (10.0, 0.3), (1.0, 0.0), (10.0, 0.3)]);
        let fake = Fake::new(Ok("mot"));
        let read = read_out(&fake, input.clone(), dir.path().to_path_buf(), &|| false, meetings()).await.unwrap();
        let pieces = fake.heard.lock().unwrap().len();
        assert!(pieces >= 2, "{pieces} morceau(x)");
        assert_eq!(read["text"], json!(vec!["mot"; pieces].join(" ")));
        assert!(fake.heard.lock().unwrap().iter().all(|piece| piece.len() as u64 <= WHOLE + SAMPLE_RATE as u64));

        let error = read_out(&Fake::new(Err("moteur tombé")), input, dir.path().to_path_buf(), &|| false, meetings()).await.unwrap_err();
        assert!(error.message.contains("oteur tombé"), "{}", error.message);
        assert_eq!(left(dir.path()), 0);
    }

    #[tokio::test]
    async fn silence_gives_an_empty_text_and_a_broken_file_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let silent = dir.path().join("silence.wav");
        wav(&silent, &[(2.0, 0.0)]);
        let fake = Fake::new(Ok("Sous-titres réalisés par"));
        let read = read_out(&fake, silent, dir.path().to_path_buf(), &|| false, meetings()).await.unwrap();
        assert_eq!((read["text"].clone(), fake.heard.lock().unwrap().len()), (json!(""), 0));

        let broken = dir.path().join("vocal.ogg");
        std::fs::write(&broken, b"pas du son").unwrap();
        let error = read_out(&fake, broken, dir.path().to_path_buf(), &|| false, meetings()).await.unwrap_err();
        assert!(error.message.starts_with("Fichier audio illisible"), "{}", error.message);
    }

    #[tokio::test(start_paused = true)]
    async fn a_dictation_goes_first_but_does_not_block_forever() {
        let asked = AtomicU64::new(0);
        yield_to(&|| asked.fetch_add(1, Ordering::SeqCst) < 3).await;
        assert_eq!(asked.load(Ordering::SeqCst), 4, "reprend dès la fin de la dictée");
        // Une conversation vocale garde le micro ouvert : le fichier passe quand même.
        let since = Instant::now();
        yield_to(&|| true).await;
        assert!((YIELD_AT_MOST..YIELD_AT_MOST + Duration::from_secs(1)).contains(&since.elapsed()));
    }

    #[tokio::test]
    async fn a_missing_model_is_said_before_reading_the_file() {
        let (state, dir) = crate::accounts::clients::testing::test_state();
        let input = dir.path().join("vocal.ogg");
        std::fs::write(&input, b"pas du son").unwrap();
        crate::kernel::app_db::set_setting(
            &state.app_db.lock().unwrap(),
            super::super::SETTING,
            &json!({ "whisperModel": dir.path().join("absent.bin") }),
        )
        .unwrap();
        let error = of_path(&state, &json!({ "path": input })).await.unwrap_err();
        assert!(error.message.contains("Réglages › Modèles"), "{}", error.message);
        let error = of_path(&state, &json!({ "path": dir.path().join("rien.ogg") })).await.unwrap_err();
        assert!(error.message.contains("introuvable"), "{}", error.message);
    }

    /// Un vrai vocal, le vrai processus et un vrai modèle (ignoré par défaut) : `ALFRED_TEST_WORKER` (l'exécutable
    /// d'Alfred), `ALFRED_TEST_MODEL`, `ALFRED_TEST_AUDIO` et `ALFRED_TEST_SAYS` (des mots attendus, séparés par `|`).
    #[tokio::test]
    #[ignore]
    async fn a_real_voice_message_becomes_text() {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} absent"));
        let config = VoiceConfig { whisper_model: var("ALFRED_TEST_MODEL").into(), ..VoiceConfig::default() };
        let transcriber = Owned(Arc::new(LocalDictation::with_program(&config, var("ALFRED_TEST_WORKER").into())));
        let dir = tempfile::tempdir().unwrap();
        for pass in ["premier vocal, modèle à charger", "vocal suivant"] {
            let started = std::time::Instant::now();
            let read = read_out(&transcriber, var("ALFRED_TEST_AUDIO").into(), dir.path().into(), &|| false, meetings()).await.unwrap();
            println!("{pass} : {:?} pour {} ms de son", started.elapsed(), read["durationMs"]);
            let text = read["text"].as_str().unwrap().to_lowercase();
            for word in var("ALFRED_TEST_SAYS").split('|') {
                assert!(text.contains(word), "« {word} » absent : {text}");
            }
        }
        transcriber.0.shutdown().await;
    }

    #[test]
    fn a_holder_stops_its_own_transcriptions_only() {
        let (_mine, stopped) = enroll("page:essai/a", "f_1");
        let (_other_file, second) = enroll("page:essai/a", "f_2");
        let (_other, theirs) = enroll("page:essai/b", "f_1");
        assert_eq!(cancel("page:essai/a", Some("f_1")), 1);
        assert!(*stopped.borrow() && !*second.borrow() && !*theirs.borrow());
        assert_eq!(cancel("page:essai/a", None), 2);
        assert!(*second.borrow() && !*theirs.borrow());
        drop(_other);
        assert_eq!(cancel("page:essai/b", None), 0, "une transcription finie n'est plus dans la liste");
    }
}
