//! Qui parle quand : diarisation locale d’une réunion, sur le modèle de pyannote 3.
//!
//! 1. **Segmentation** (pyannote segmentation-3.0, ONNX, dépôt `onnx-community/pyannote-segmentation-3.0`, MIT) :
//!    des fenêtres de 10 s toutes les 2 s ; pour chaque image de 17 ms, l’une des 7 classes « personne, 1, 2, 3, 1+2,
//!    1+3, 2+3 » (trois locuteurs au plus par fenêtre, deux à la fois).
//! 2. **Empreinte de voix** (WeSpeaker ResNet34-LM, ONNX, dépôt `hbredin/wespeaker-voxceleb-resnet34-LM`, Apache 2.0) :
//!    pour chaque locuteur d’une fenêtre qui parle seul au moins 1 s, un vecteur de 256 nombres calculé sur le banc de
//!    filtres de Kaldi ([`fbank`]).
//! 3. **Regroupement** ([`cluster`]) : liaison moyenne sur la distance cosinus, petits groupes rattachés, puis vote
//!    image par image pour les tours de parole.
//!
//! Les deux modèles (32 Mo) se téléchargent comme les autres modèles locaux (`model_files.rs`), avec l’accord de
//! l’utilisateur. Le calcul se fait dans un processus à part (`--diarize-worker`), comme l’OCR, sur le même ONNX
//! Runtime (une seule bibliothèque liée) : une panne ne ferme pas Alfred. Une demande porte sur 2 minutes de son,
//! pour rester loin du délai de réponse du processus.

pub mod cluster;
pub mod fbank;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::compute_worker::Worker;
use crate::error::{AppError, AppResult};
use crate::meetings::providers::{Diarization, Diarizer};
use crate::model_files::{short_revision, unsupported, Installed, ModelSpec};
use crate::state::AppState;
use crate::voice::stt::BoxFuture;

use cluster::{Local as LocalSpeaker, Source};

pub const SEGMENTATION: ModelSpec = ModelSpec {
    repo: "onnx-community/pyannote-segmentation-3.0",
    legacy_dir: "",
    legacy_revision: "733a93b6473d019a773298e08cefa686894b1854",
    files: &["onnx/model.onnx"],
};
pub const EMBEDDING: ModelSpec = ModelSpec {
    repo: "hbredin/wespeaker-voxceleb-resnet34-LM",
    legacy_dir: "",
    legacy_revision: "0ae88dcaf48cacdf741275d6d1a8101f45eee220",
    files: &["speaker-embedding.onnx"],
};
const SEGMENTATION_BYTES: u64 = 5_986_908;
const EMBEDDING_BYTES: u64 = 26_530_309;
pub const MODEL: &str = "pyannote segmentation-3.0 et WeSpeaker ResNet34";
pub const MODEL_SIZE_MB: u64 = 31;
pub const EVENT: &str = "meetings:diarization-model";

pub const WORKER_FLAG: &str = "--diarize-worker";
const WINDOW: f64 = 10.0;
const WINDOW_SAMPLES: usize = 160_000;
/// Pas des fenêtres : 2 s, pour des changements de locuteur précis à la seconde près (pyannote en prend 1 s ; 5 s
/// collait les tours sur une grille de 5 s).
const STEP: f64 = 2.0;
/// Son traité par demande au processus.
const SPAN: f64 = 120.0;
/// Parole seule nécessaire pour une empreinte.
const MIN_EXCLUSIVE: f32 = 1.0;
pub const FRAME_SAMPLES: usize = 270;

fn model_error(error: impl std::fmt::Display) -> AppError {
    AppError::new(format!("Séparation des voix : {error}"))
}

pub fn missing_model() -> AppError {
    AppError::new(format!(
        "La séparation des voix n’est pas installée : téléchargez son modèle ({MODEL_SIZE_MB} Mo) depuis la page Réunions."
    ))
}

fn installed_pair(data_dir: &Path) -> Option<(Installed, Installed)> {
    Some((SEGMENTATION.installed(data_dir)?, EMBEDDING.installed(data_dir)?))
}

// ---------------------------------------------------------------------------------------------------------------
// Processus de calcul
// ---------------------------------------------------------------------------------------------------------------

struct Models {
    segmentation: RefCell<ort::session::Session>,
    embedding: RefCell<ort::session::Session>,
    fbank: fbank::Fbank,
}

fn load(segmentation: &Path, embedding: &Path) -> AppResult<Models> {
    crate::onnx_runtime::ready().map_err(model_error)?;
    let environment = ort::init().with_name("alfred-diarisation").build().map_err(model_error)?;
    let threads = (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(2, 8);
    let session = |path: PathBuf| -> AppResult<ort::session::Session> {
        ort::session::Session::builder(&environment)
            .map_err(model_error)?
            .with_intra_threads(threads)
            .map_err(model_error)?
            .commit_from_file(path)
            .map_err(model_error)
    };
    Ok(Models {
        segmentation: RefCell::new(session(segmentation.join(SEGMENTATION.files[0]))?),
        embedding: RefCell::new(session(embedding.join(EMBEDDING.files[0]))?),
        fbank: fbank::Fbank::new(),
    })
}

/// Classes de la segmentation : qui parle dans chacune.
const POWERSET: [&[usize]; 7] = [&[], &[0], &[1], &[2], &[0, 1], &[0, 2], &[1, 2]];

impl Models {
    /// Les classes de chaque image, pour chaque fenêtre.
    fn segment(&self, windows: &[Vec<f32>]) -> AppResult<Vec<Vec<usize>>> {
        let mut input = Vec::with_capacity(windows.len() * WINDOW_SAMPLES);
        windows.iter().for_each(|w| input.extend_from_slice(w));
        let tensor = ort::value::Tensor::from_array(([windows.len(), 1, WINDOW_SAMPLES], input)).map_err(model_error)?;
        let mut session = self.segmentation.borrow_mut();
        let outputs = session.run(ort::inputs![tensor]).map_err(model_error)?;
        let (shape, data) = outputs[0].try_extract_tensor::<f32>().map_err(model_error)?;
        let (frames, classes) = (shape[1] as usize, shape[2] as usize);
        Ok((0..windows.len())
            .map(|w| {
                (0..frames)
                    .map(|f| {
                        let row = &data[(w * frames + f) * classes..(w * frames + f + 1) * classes];
                        (0..classes).max_by(|&a, &b| row[a].total_cmp(&row[b])).unwrap_or(0)
                    })
                    .collect()
            })
            .collect())
    }

    fn embed(&self, samples: &[f32]) -> AppResult<Vec<f32>> {
        let (features, frames) = self.fbank.compute(samples);
        let tensor = ort::value::Tensor::from_array(([1, frames, fbank::MEL_BINS], features)).map_err(model_error)?;
        let mut session = self.embedding.borrow_mut();
        let outputs = session.run(ort::inputs![tensor]).map_err(model_error)?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(model_error)?;
        Ok(data.to_vec())
    }

    /// `{"wav", "from", "to"}` : les fenêtres qui commencent entre `from` et `to` (secondes).
    fn answer(&self, args: &Value) -> AppResult<Value> {
        let wav = PathBuf::from(args["wav"].as_str().ok_or_else(|| AppError::new("wav manquant"))?);
        let (from, to) = (args["from"].as_f64().unwrap_or(0.0), args["to"].as_f64().unwrap_or(0.0));
        let mut starts = Vec::new();
        let mut start = (from / STEP).ceil() * STEP;
        while start < to {
            starts.push(start);
            start += STEP;
        }
        let windows: Vec<Vec<f32>> = starts
            .iter()
            .map(|s| {
                let first = (s * 16_000.0) as u64;
                let mut samples = super::audio_file::read_range(&wav, first, first + WINDOW_SAMPLES as u64).map_err(model_error)?;
                samples.resize(WINDOW_SAMPLES, 0.0);
                Ok(samples)
            })
            .collect::<AppResult<_>>()?;
        if windows.is_empty() {
            return Ok(json!({ "windows": [] }));
        }
        let classes = self.segment(&windows)?;
        let mut out = Vec::new();
        for ((start, samples), classes) in starts.iter().zip(&windows).zip(&classes) {
            let mut locals = Vec::new();
            for k in 0..3 {
                let active: Vec<bool> = classes.iter().map(|c| POWERSET[*c].contains(&k)).collect();
                if !active.iter().any(|a| *a) {
                    continue;
                }
                let alone: Vec<usize> = classes.iter().enumerate().filter(|(_, c)| POWERSET[**c] == [k]).map(|(i, _)| i).collect();
                let exclusive = alone.len() as f32 * FRAME_SAMPLES as f32 / 16_000.0;
                let embedding = if exclusive >= MIN_EXCLUSIVE {
                    let mut voice = Vec::with_capacity(alone.len() * FRAME_SAMPLES);
                    for i in alone {
                        let from = (i * FRAME_SAMPLES + 360).min(WINDOW_SAMPLES);
                        voice.extend_from_slice(&samples[from..(from + FRAME_SAMPLES).min(WINDOW_SAMPLES)]);
                    }
                    Some(self.embed(&voice)?)
                } else {
                    None
                };
                locals.push(json!({ "ranges": ranges(&active), "exclusive": exclusive, "embedding": embedding }));
            }
            out.push(json!({ "start": start, "frames": classes.len(), "locals": locals }));
        }
        Ok(json!({ "windows": out }))
    }
}

/// Plages `[début, fin)` des images actives.
fn ranges(active: &[bool]) -> Vec<[usize; 2]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < active.len() {
        if active[i] {
            let start = i;
            while i < active.len() && active[i] {
                i += 1;
            }
            out.push([start, i]);
        } else {
            i += 1;
        }
    }
    out
}

fn locals_of(reply: &Value) -> Vec<LocalSpeaker> {
    let mut out = Vec::new();
    for window in reply["windows"].as_array().into_iter().flatten() {
        let frames = window["frames"].as_u64().unwrap_or(0) as usize;
        for local in window["locals"].as_array().into_iter().flatten() {
            let mut active = vec![false; frames];
            for range in local["ranges"].as_array().into_iter().flatten() {
                let (a, b) = (range[0].as_u64().unwrap_or(0) as usize, range[1].as_u64().unwrap_or(0) as usize);
                active[a.min(frames)..b.min(frames)].iter_mut().for_each(|v| *v = true);
            }
            out.push(LocalSpeaker {
                window_start: window["start"].as_f64().unwrap_or(0.0),
                active,
                exclusive: local["exclusive"].as_f64().unwrap_or(0.0) as f32,
                embedding: local["embedding"].as_array().map(|e| e.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect()),
                source: Source::Unknown,
            });
        }
    }
    out
}

/// Le processus de diarisation, jusqu’à la fin de son entrée.
pub fn worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    let [segmentation, embedding] = &args[..] else { return 2 };
    crate::compute_worker::serve(
        || Ok((load(Path::new(segmentation), Path::new(embedding))?, "processeur".to_string())),
        |models, args| models.answer(args),
    )
}

/// Une voix vient du micro quand son énergie y est au moins `SOURCE_RATIO` fois celle du son du système sur les images
/// où elle parle (et l’inverse pour le son du système) ; entre les deux, sa source reste inconnue.
pub const SOURCE_RATIO: f32 = 4.0;
/// Le marquage micro / son du système est désactivé : comme la porte d’écho ([`super::capture::ECHO_GATE`]), il compare
/// des niveaux sans tenir compte du bruit de fond de chaque piste, que le son du système a presque toujours sous
/// Windows. Désactivé, toutes les sources restent inconnues et le regroupement ne sépare rien d’office. À reprendre
/// avec le plancher de bruit de chaque piste ([`track_levels`] le mesure dans le journal).
pub const SOURCES: bool = false;

/// Énergie (moyenne des carrés) sous laquelle le son du système est muet : sans lui, toutes les sources restent
/// inconnues et le regroupement ne change pas.
const SILENT_SYSTEM: f32 = 1e-8;

/// La source de chaque fenêtre-locuteur, d’après l’énergie des deux pistes (`audio_file::read_energies`, images de
/// 270 échantillons depuis le début du son). Marquage désactivé ([`SOURCES`]), sans pistes ou sans son du système :
/// rien ne change (source inconnue).
pub fn assign_sources(locals: &mut [LocalSpeaker], energies: &[(f32, f32)]) {
    if SOURCES {
        classify_sources(locals, energies);
    } else {
        locals.iter_mut().for_each(|local| local.source = Source::Unknown);
    }
}

/// Le niveau des deux pistes, pour le journal : RMS médian et plancher de bruit (10e centile) du micro et du son du
/// système, sur les images de 270 échantillons de `tracks.wav`. Sans pistes : « pistes absentes ».
pub fn track_levels(energies: &[(f32, f32)]) -> String {
    if energies.is_empty() {
        return "pistes absentes".to_string();
    }
    let levels = |pick: fn(&(f32, f32)) -> f32| {
        let mut rms: Vec<f32> = energies.iter().map(|e| pick(e).max(0.0).sqrt()).collect();
        rms.sort_by(f32::total_cmp);
        let at = |q: f32| rms[((rms.len() - 1) as f32 * q) as usize];
        format!("RMS médian {:.4}, plancher (10e centile) {:.4}", at(0.5), at(0.1))
    };
    format!("micro : {} ; son du système : {}", levels(|e| e.0), levels(|e| e.1))
}

/// Le marquage lui-même, d’après le rapport des énergies ([`SOURCE_RATIO`]).
fn classify_sources(locals: &mut [LocalSpeaker], energies: &[(f32, f32)]) {
    if !energies.iter().any(|(_, system)| *system > SILENT_SYSTEM) {
        locals.iter_mut().for_each(|local| local.source = Source::Unknown);
        return;
    }
    for local in locals {
        let first = (local.window_start * 16_000.0).round() as usize;
        let (mut mic, mut system) = (0f32, 0f32);
        for (i, active) in local.active.iter().enumerate() {
            if *active {
                // Même décalage que pour l’empreinte : le milieu du champ réceptif de l’image.
                if let Some((m, s)) = energies.get((first + i * FRAME_SAMPLES + 360) / FRAME_SAMPLES) {
                    mic += m;
                    system += s;
                }
            }
        }
        local.source = if mic > 0.0 && mic > SOURCE_RATIO * system {
            Source::Mic
        } else if system > 0.0 && system > SOURCE_RATIO * mic {
            Source::System
        } else {
            Source::Unknown
        };
    }
}

/// Les pistes micro / son du système d’une réunion, à côté de son son.
fn tracks_of(wav: &Path) -> PathBuf {
    wav.with_file_name("tracks.wav")
}

/// Une séparation complète, avec ce qu’il faut pour le journal de la réunion.
pub struct Separation {
    pub diarization: Diarization,
    /// Source de chaque locuteur final.
    pub sources: Vec<Source>,
    pub locals: usize,
    pub embeddings: usize,
    /// Groupes avant la fusion des groupes proches.
    pub groups_before: usize,
}

/// Des fenêtres aux locuteurs de la réunion : regroupement complet, au plus `max_groups` locuteurs s’il est connu.
pub fn separate(locals: Vec<LocalSpeaker>, duration: f64, max_groups: Option<usize>) -> Separation {
    let total = locals.len();
    let with: Vec<usize> = (0..locals.len()).filter(|&i| locals[i].embedding.is_some()).collect();
    if with.is_empty() {
        return Separation { diarization: Diarization::default(), sources: Vec::new(), locals: total, embeddings: 0, groups_before: 0 };
    }
    let embeddings: Vec<Vec<f32>> = with.iter().map(|&i| locals[i].embedding.clone().unwrap_or_default()).collect();
    let speech: Vec<f32> = with.iter().map(|&i| locals[i].exclusive).collect();
    let sources: Vec<Source> = with.iter().map(|&i| locals[i].source).collect();
    let (labels, groups_before) = cluster::regroup(&embeddings, &speech, &sources, max_groups);
    let count = labels.iter().copied().max().map_or(0, |m| m + 1);
    let centroids = cluster::centroids(&labels, &embeddings, count);
    let kinds = cluster::group_sources(&labels, &sources, count);
    let mut labelled: Vec<(LocalSpeaker, Option<usize>)> = locals.into_iter().map(|local| (local, None)).collect();
    for (&i, &label) in with.iter().zip(&labels) {
        labelled[i].1 = Some(label);
    }
    let mut turns = cluster::turns(&labelled, count, duration);
    // Locuteurs numérotés dans l’ordre où ils prennent la parole ; ceux qui n’ont aucun tour disparaissent.
    let mut order: Vec<usize> = Vec::new();
    for turn in &turns {
        if !order.contains(&turn.speaker) {
            order.push(turn.speaker);
        }
    }
    for turn in &mut turns {
        turn.speaker = order.iter().position(|s| *s == turn.speaker).unwrap_or(0);
    }
    Separation {
        diarization: Diarization { turns, embeddings: order.iter().map(|&s| centroids[s].clone()).collect() },
        sources: order.iter().map(|&s| kinds[s]).collect(),
        locals: total,
        embeddings: with.len(),
        groups_before,
    }
}

/// Des fenêtres aux locuteurs de la réunion. Rend les tours et l’empreinte moyenne de chaque locuteur.
#[cfg(test)]
pub fn assemble(locals: Vec<LocalSpeaker>, duration: f64, max_groups: Option<usize>) -> Diarization {
    separate(locals, duration, max_groups).diarization
}

/// Ajoute une ligne horodatée au journal de la séparation des voix de la réunion (`separation.log`, dans son
/// dossier) : ce qu’on relit pour comprendre une séparation ratée, sur un autre poste. Une écriture qui échoue est
/// seulement signalée dans le journal d’Alfred.
pub fn journal(dir: &Path, line: &str) {
    use std::io::Write as _;
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("separation.log"))
        .and_then(|mut file| writeln!(file, "{stamp} {line}"));
    if let Err(error) = written {
        log::warn!("Journal de la séparation des voix non écrit ({}) : {error}", dir.display());
    }
}

/// La ligne du journal d’une séparation complète : locuteurs, temps de parole et source de chacun.
fn journal_separation(dir: &Path, what: &str, separation: &Separation, max_groups: Option<usize>, elapsed: std::time::Duration, levels: &str) {
    let count = separation.diarization.embeddings.len();
    let mut speech = vec![0f64; count];
    for turn in &separation.diarization.turns {
        if let Some(total) = speech.get_mut(turn.speaker) {
            *total += turn.end - turn.start;
        }
    }
    let speakers: Vec<String> = (0..count)
        .map(|s| format!("locuteur {} : {:.1} s, {}", s + 1, speech[s], separation.sources.get(s).copied().unwrap_or_default().label()))
        .collect();
    journal(
        dir,
        &format!(
            "{what} : {} fenêtres-locuteurs, {} empreintes, {} groupes avant fusion, {count} locuteurs (participants : {}), calcul {:.1} s. Pistes : {levels}. {}. Similarité des empreintes moyennes : {}",
            separation.locals,
            separation.embeddings,
            separation.groups_before,
            max_groups.map_or("inconnu".to_string(), |m| m.to_string()),
            elapsed.as_secs_f64(),
            speakers.join(" ; "),
            similarities(&separation.diarization.embeddings)
        ),
    );
}

/// La similarité cosinus de chaque paire d’empreintes moyennes, pour le journal : « 1-2 0.31, 1-3 0.12, … ».
pub fn similarities(embeddings: &[Vec<f32>]) -> String {
    let mut pairs = Vec::new();
    for (i, a) in embeddings.iter().enumerate() {
        for (j, b) in embeddings.iter().enumerate().skip(i + 1) {
            pairs.push(format!("{}-{} {:.2}", i + 1, j + 1, cluster::cosine(a, b)));
        }
    }
    if pairs.is_empty() {
        "aucune paire".to_string()
    } else {
        pairs.join(", ")
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Dans Alfred : modèle, processus, diarisation
// ---------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct ModelState {
    loaded: Option<Arc<Worker>>,
    downloading: Option<(u64, u64)>,
    error: Option<String>,
    damaged: Option<String>,
}

fn lock() -> std::sync::MutexGuard<'static, ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn worker(state: &AppState) -> AppResult<Arc<Worker>> {
    static START: Mutex<()> = Mutex::new(());
    let _start = START.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(worker) = lock().loaded.clone() {
        return Ok(worker);
    }
    let (segmentation, embedding) = installed_pair(&state.data_dir).ok_or_else(missing_model)?;
    let exe = std::env::current_exe().map_err(model_error)?;
    let segmentation_dir = segmentation.dir.to_string_lossy().to_string();
    match Worker::start(&exe, &[WORKER_FLAG, &segmentation_dir], &embedding.dir) {
        Ok(worker) => {
            let worker = Arc::new(worker);
            let mut current = lock();
            current.damaged = None;
            current.loaded = Some(worker.clone());
            Ok(worker)
        }
        Err(failure) => {
            let error = model_error(unsupported(&EMBEDDING, &embedding, &failure.into_error().message));
            lock().damaged = Some(error.message.clone());
            crate::meetings::live::emit(&state, EVENT, Value::Null);
            Err(error)
        }
    }
}

/// Une demande au processus ; tombé, il est relancé une fois.
fn call(state: &AppState, args: &Value) -> AppResult<Value> {
    let mut last = None;
    for _ in 0..2 {
        let worker = worker(state)?;
        match worker.call(args) {
            Ok(reply) => return Ok(reply),
            Err(failure) => {
                let mut current = lock();
                if current.loaded.as_ref().is_some_and(|loaded| Arc::ptr_eq(loaded, &worker)) {
                    current.loaded = None;
                }
                last = Some(failure.into_error());
            }
        }
    }
    Err(model_error(last.map(|error| error.message).unwrap_or_else(|| "calcul impossible".into())))
}

/// Arrête le processus (fin d’une diarisation) : il rend sa mémoire.
pub fn release() {
    lock().loaded = None;
}

pub fn model_status(state: &AppState) -> Value {
    let current = lock();
    let installed = installed_pair(&state.data_dir);
    let status = if current.downloading.is_some() {
        "downloading"
    } else if current.damaged.is_some() {
        "damaged"
    } else if installed.is_some() {
        "ready"
    } else {
        "missing"
    };
    json!({
        "model": MODEL,
        "sizeMb": MODEL_SIZE_MB,
        "status": status,
        "received": current.downloading.map(|(received, _)| received),
        "total": current.downloading.map(|(_, total)| total),
        "error": current.error,
        "damaged": current.damaged,
        "revision": installed.map(|(_, embedding)| short_revision(&embedding.revision)),
    })
}

pub fn installed(state: &AppState) -> bool {
    installed_pair(&state.data_dir).is_some()
}

/// Télécharge les deux modèles, en vérifiant chaque fichier ; `done` est appelé une fois qu’ils sont là.
pub fn download<F, Fut>(state: Arc<AppState>, done: F) -> AppResult<()>
where
    F: FnOnce(Arc<AppState>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    {
        let mut current = lock();
        if current.downloading.is_some() {
            return Ok(());
        }
        current.downloading = Some((0, SEGMENTATION_BYTES + EMBEDDING_BYTES));
        current.error = None;
    }
    crate::blocking::spawn(async move {
        let mut result = Ok(String::new());
        for (spec, offset, bytes) in [(&SEGMENTATION, 0, SEGMENTATION_BYTES), (&EMBEDDING, SEGMENTATION_BYTES, EMBEDDING_BYTES)] {
            let notifier = state.clone();
            let notified = std::sync::atomic::AtomicU64::new(0);
            result = crate::model_files::fetch(spec, &state, bytes, model_error, move |received, _| {
                lock().downloading = Some((offset + received, SEGMENTATION_BYTES + EMBEDDING_BYTES));
                if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 2 * 1024 * 1024 {
                    notified.store(received, std::sync::atomic::Ordering::Relaxed);
                    crate::meetings::live::emit(&notifier, EVENT, Value::Null);
                }
            })
            .await;
            if result.is_err() {
                break;
            }
        }
        {
            let mut current = lock();
            current.downloading = None;
            current.error = result.as_ref().err().map(|error| error.message.clone());
            if result.is_ok() {
                current.damaged = None;
                current.loaded = None;
            }
        }
        crate::meetings::live::emit(&state, EVENT, Value::Null);
        if result.is_ok() {
            done(state).await;
        }
    });
    Ok(())
}

/// La diarisation sur cet ordinateur.
pub struct Local {
    state: Arc<AppState>,
}

impl Local {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }
}

impl Diarizer for Local {
    fn diarize<'a>(&'a self, wav: &'a Path, participants: Option<usize>, progress: &'a (dyn Fn(f32) + Send + Sync)) -> BoxFuture<'a, AppResult<Diarization>> {
        Box::pin(async move {
            if !installed(&self.state) {
                return Err(missing_model());
            }
            let started = std::time::Instant::now();
            let duration = super::audio_file::samples(wav) as f64 / 16_000.0;
            let mut locals = Vec::new();
            let mut from = 0.0;
            while from < (duration - WINDOW).max(0.0) + STEP {
                let to = from + SPAN;
                let state = self.state.clone();
                let args = json!({ "wav": wav, "from": from, "to": to });
                let reply = crate::blocking::run(move || call(&state, &args))?;
                locals.extend(locals_of(&reply));
                progress((to / duration).min(1.0) as f32);
                from = to;
            }
            let (wav, dir) = (wav.to_path_buf(), wav.parent().map(Path::to_path_buf).unwrap_or_default());
            Ok(crate::blocking::run(move || {
                let energies = super::audio_file::read_energies(&tracks_of(&wav), 0, FRAME_SAMPLES).unwrap_or_default();
                assign_sources(&mut locals, &energies);
                let separation = separate(locals, duration, participants);
                let levels = track_levels(&energies);
                journal_separation(&dir, &format!("Séparation complète ({})", wav.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), &separation, participants, started.elapsed(), &levels);
                separation.diarization
            }))
        })
    }
}

/// La séparation des voix pendant l’enregistrement : chaque passe calcule les fenêtres complètes du son écrit
/// depuis la précédente, puis regroupe tout ce qui a été vu ([`cluster::Tracker`], numéros stables). À l’arrêt,
/// [`Live::finish`] calcule les dernières fenêtres puis regroupe toutes les fenêtres à neuf : la séparation finale ne
/// recalcule aucune empreinte, mais ne garde rien des erreurs des passes en direct.
pub struct Live {
    state: Arc<AppState>,
    wav: PathBuf,
    /// Début de la prochaine fenêtre à calculer, en secondes.
    next: f64,
    tracker: cluster::Tracker,
    /// Énergie du micro et du son du système, image par image, lue au fil de l’eau dans `tracks.wav`.
    energies: Vec<(f32, f32)>,
}

impl Live {
    pub fn new(state: Arc<AppState>, wav: PathBuf) -> Self {
        Self { state, wav, next: 0.0, tracker: cluster::Tracker::default(), energies: Vec::new() }
    }

    /// Le nombre de participants, s’il est connu : la séparation ne rend pas plus de locuteurs.
    pub fn set_participants(&mut self, participants: Option<usize>) {
        self.tracker.max_groups = participants;
    }

    fn dir(&self) -> PathBuf {
        self.wav.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// Calcule les fenêtres complètes encore à faire, puis la source de chacune. Rend le nombre de fenêtres calculées.
    fn compute(&mut self, finished: bool) -> AppResult<usize> {
        let duration = super::audio_file::samples(&self.wav) as f64 / 16_000.0;
        // Une fenêtre ne se calcule qu’entière : elle commence au plus tard à `duration - WINDOW`.
        let upper = if finished { (duration - WINDOW).max(0.0) + STEP } else { duration - WINDOW + 1e-6 };
        let mut windows = 0;
        while self.next < upper {
            let to = (self.next + SPAN).min(upper);
            let reply = call(&self.state, &json!({ "wav": self.wav, "from": self.next, "to": to }))?;
            windows += reply["windows"].as_array().map_or(0, Vec::len);
            self.tracker.add(locals_of(&reply));
            self.next = to;
        }
        if windows > 0 || finished {
            let read = super::audio_file::read_energies(&tracks_of(&self.wav), self.energies.len() as u64, FRAME_SAMPLES).unwrap_or_default();
            self.energies.extend(read);
            // Toutes les fenêtres : le son du système a pu commencer après les premières.
            assign_sources(self.tracker.locals_mut(), &self.energies);
        }
        Ok(windows)
    }

    /// Une passe, sur ce fil (bloquant). `finished` : le son est complet, les dernières fenêtres sont complétées de
    /// silence comme dans la séparation d’une réunion terminée. Rend `None` quand aucune fenêtre n’est neuve.
    pub fn advance(&mut self, finished: bool) -> AppResult<Option<Diarization>> {
        let started = std::time::Instant::now();
        let windows = self.compute(finished)?;
        if windows == 0 && !finished {
            return Ok(None);
        }
        let duration = super::audio_file::samples(&self.wav) as f64 / 16_000.0;
        let diarization = self.tracker.diarize(duration);
        let sources = self.tracker.locals_mut().iter().fold([0usize; 3], |mut count, local| {
            count[local.source as usize] += 1;
            count
        });
        let pass = &self.tracker.last;
        journal(
            &self.dir(),
            &format!(
                "Passe en direct à {duration:.0} s : {windows} fenêtres calculées, {} empreintes, {} groupes avant fusion, {} après, {} numéros suivis ({} nouveaux), participants : {}, sources (inconnue/micro/système) {}/{}/{}, calcul {:.1} s. Pistes : {}. Groupes : {}. Similarité des locuteurs suivis : {}",
                pass.embeddings,
                pass.groups_before,
                pass.groups_after,
                pass.tracked,
                pass.created,
                self.tracker.max_groups.map_or("inconnu".to_string(), |m| m.to_string()),
                sources[0],
                sources[1],
                sources[2],
                started.elapsed().as_secs_f64(),
                track_levels(&self.energies),
                pass.matches.iter().enumerate().map(|(g, m)| m.describe(g)).collect::<Vec<_>>().join(" ; "),
                similarities(&diarization.embeddings)
            ),
        );
        Ok(Some(diarization))
    }

    /// La séparation finale : les dernières fenêtres, puis un regroupement complet et neuf de toutes les fenêtres de
    /// la réunion (les numéros changent ; les noms donnés suivent leur voix, voir `apply_diarization`).
    pub fn finish(mut self) -> AppResult<Diarization> {
        let started = std::time::Instant::now();
        self.compute(true)?;
        let duration = super::audio_file::samples(&self.wav) as f64 / 16_000.0;
        let dir = self.dir();
        let participants = self.tracker.max_groups;
        let separation = separate(self.tracker.into_locals(), duration, participants);
        let levels = track_levels(&self.energies);
        journal_separation(&dir, "Séparation finale", &separation, participants, started.elapsed(), &levels);
        Ok(separation.diarization)
    }
}

pub async fn handle(state: &Arc<AppState>, command: &str, _args: &Value) -> Option<AppResult<Value>> {
    match command {
        "meetings.diarization.model" => Some(Ok(model_status(state))),
        "meetings.diarization.download" => Some(download(state.clone(), |_| async {}).map(|()| model_status(state))),
        _ => None,
    }
}

/// Pour les essais sur de vrais enregistrements : la diarisation complète de chaque son dans ce processus (ONNX
/// Runtime n’y charge les modèles qu’une fois), avec les modèles du cache de Hugging Face. Rend aussi le temps de calcul.
#[cfg(test)]
pub(crate) fn diarize_with_hub_models(wavs: &[PathBuf]) -> Vec<(Diarization, std::time::Duration)> {
    let cache = crate::model_files::hub_cache();
    let segmentation = SEGMENTATION.installed_in(Path::new("/nonexistent"), &cache).expect("segmentation dans le cache");
    let embedding = EMBEDDING.installed_in(Path::new("/nonexistent"), &cache).expect("empreinte dans le cache");
    let models = load(&segmentation.dir, &embedding.dir).unwrap();
    wavs.iter()
        .map(|wav| {
            let started = std::time::Instant::now();
            let duration = super::audio_file::samples(wav) as f64 / 16_000.0;
            let mut locals = Vec::new();
            let mut from = 0.0;
            while from < (duration - WINDOW).max(0.0) + STEP {
                locals.extend(locals_of(&models.answer(&json!({ "wav": wav, "from": from, "to": from + SPAN })).unwrap()));
                from += SPAN;
            }
            let diarization = assemble(locals, duration, None);
            (diarization, started.elapsed())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_frames_become_ranges_and_back() {
        let active = [false, true, true, false, true];
        assert_eq!(ranges(&active), vec![[1, 3], [4, 5]]);
        let reply = json!({ "windows": [{ "start": 5.0, "frames": 5, "locals": [{ "ranges": [[1, 3], [4, 5]], "exclusive": 1.5, "embedding": [0.5, 0.5] }] }] });
        let locals = locals_of(&reply);
        assert_eq!(locals[0].active, active);
        assert_eq!(locals[0].embedding.as_deref(), Some(&[0.5f32, 0.5][..]));
    }

    #[test]
    fn each_window_speaker_takes_the_track_where_it_speaks() {
        let frames = 10;
        let local = |from: usize, to: usize| LocalSpeaker {
            window_start: 0.0,
            active: (0..frames).map(|i| i >= from && i < to).collect(),
            exclusive: 1.0,
            embedding: None,
            source: Source::Unknown,
        };
        let mut locals = vec![local(0, 4), local(5, 9), local(3, 6)];
        // Images 0-4 : le micro ; 5-9 : le son du système (avec un peu d’écho dans le micro).
        let mut energies: Vec<(f32, f32)> = (0..12).map(|i| if i <= 4 { (0.01, 0.0) } else { (0.001, 0.02) }).collect();
        // Le marquage, gardé pour le jour où il tiendra compte du bruit de fond.
        classify_sources(&mut locals, &energies);
        assert_eq!(locals.iter().map(|l| l.source).collect::<Vec<_>>(), vec![Source::Mic, Source::System, Source::Unknown]);
        // Désactivé : tout reste inconnu, le regroupement ne sépare rien d’office.
        assert!(!SOURCES);
        assign_sources(&mut locals, &energies);
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
        // Sans son du système : tout reste inconnu.
        energies.iter_mut().for_each(|e| e.1 = 0.0);
        classify_sources(&mut locals, &energies);
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
        // Sans pistes (import) : de même.
        classify_sources(&mut locals, &[]);
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
    }

    #[test]
    fn the_journal_gives_the_median_and_floor_of_each_track() {
        // Micro : RMS 0,1 sur 9 images, 0,01 sur 1 ; système : bruit constant de RMS 0,02.
        let energies: Vec<(f32, f32)> = (0..10).map(|i| (if i == 0 { 1e-4 } else { 1e-2 }, 4e-4)).collect();
        assert_eq!(
            track_levels(&energies),
            "micro : RMS médian 0.1000, plancher (10e centile) 0.0100 ; son du système : RMS médian 0.0200, plancher (10e centile) 0.0200"
        );
        assert_eq!(track_levels(&[]), "pistes absentes");
    }

    /// Bout à bout sur les vrais modèles, s’ils sont dans le cache de Hugging Face, et un son de test :
    /// `MEETING_TEST_WAV=… cargo test diarize_a_real_recording -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn diarize_a_real_recording() {
        let wav = PathBuf::from(std::env::var("MEETING_TEST_WAV").expect("MEETING_TEST_WAV"));
        let cache = crate::model_files::hub_cache();
        let segmentation = SEGMENTATION.installed_in(Path::new("/nonexistent"), &cache).expect("segmentation dans le cache");
        let embedding = EMBEDDING.installed_in(Path::new("/nonexistent"), &cache).expect("empreinte dans le cache");
        let started = std::time::Instant::now();
        let models = load(&segmentation.dir, &embedding.dir).unwrap();
        let run = |wav: &Path| {
            let duration = super::super::audio_file::samples(wav) as f64 / 16_000.0;
            let mut locals = Vec::new();
            let mut from = 0.0;
            while from < (duration - WINDOW).max(0.0) + STEP {
                locals.extend(locals_of(&models.answer(&json!({ "wav": wav, "from": from, "to": from + SPAN })).unwrap()));
                from += SPAN;
            }
            (locals, duration)
        };
        let (locals, duration) = run(&wav);
        let computed = started.elapsed();
        let embeddings: Vec<&Vec<f32>> = locals.iter().filter_map(|l| l.embedding.as_ref()).collect();
        let result = assemble(locals.clone(), duration, None);
        eprintln!("{duration:.1} s de son : {} fenêtres-locuteurs, {} empreintes, calcul {:.2} s, {} locuteurs", locals.len(), embeddings.len(), computed.as_secs_f64(), result.embeddings.len());
        for turn in &result.turns {
            eprintln!("  {:7.2} → {:7.2}  locuteur {}", turn.start, turn.end, turn.speaker + 1);
        }
        // Une seconde réunion avec les mêmes voix : similarité des empreintes moyennes, pour calibrer `VOICE_MATCH`.
        if let Ok(other) = std::env::var("MEETING_TEST_WAV2") {
            let (locals2, duration2) = run(Path::new(&other));
            let second = assemble(locals2, duration2, None);
            for (i, a) in result.embeddings.iter().enumerate() {
                let row: Vec<String> = second.embeddings.iter().map(|b| format!("{:.2}", cluster::cosine(a, b))).collect();
                eprintln!("  locuteur {} / seconde réunion : {}", i + 1, row.join("  "));
            }
            for (i, a) in result.embeddings.iter().enumerate() {
                let row: Vec<String> = result.embeddings.iter().map(|b| format!("{:.2}", cluster::cosine(a, b))).collect();
                eprintln!("  locuteur {} / même réunion : {}", i + 1, row.join("  "));
            }
        }
        if let Ok(expected) = std::env::var("MEETING_TEST_SPEAKERS") {
            assert_eq!(result.embeddings.len(), expected.parse::<usize>().unwrap());
        }
    }
}
