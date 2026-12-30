//! Qui parle quand : diarisation locale d’une réunion. Nemotron-3-Diarization suit les voix ([`listen`]). La méthode
//! d’avant, sur le modèle de pyannote 3, reste pour un poste qui n’a pas encore ce modèle (il arrive en arrière-plan,
//! [`ensure_after_startup`]) ou dont le fichier est abîmé :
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
//! Les modèles (129 Mo) se téléchargent comme les autres modèles locaux (`model_files.rs`), avec l’accord de
//! l’utilisateur. Le calcul se fait dans un processus à part (`--diarize-worker`), comme l’OCR, sur le même ONNX
//! Runtime (une seule bibliothèque liée) : une panne ne ferme pas Alfred. Une demande porte sur 2 minutes de son,
//! pour rester loin du délai de réponse du processus.

pub mod cluster;
pub mod fbank;
pub mod listen;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::platform::compute_worker::Worker;
use crate::kernel::error::{AppError, AppResult};
use crate::meetings::providers::{Diarization, Diarizer};
use crate::ai::api::{short_revision, unsupported, Installed, LocalModels, ModelSpec};
use crate::kernel::state::AppState;
use crate::voice::api::BoxFuture;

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
const EMBEDDING_BYTES: u64 = 26_530_309;
const DOWNLOAD_BYTES: u64 = listen::VOICES_BYTES + EMBEDDING_BYTES;
pub const MODEL: &str = "Nemotron-3-Diarization et WeSpeaker ResNet34";
pub const MODEL_SIZE_MB: u64 = DOWNLOAD_BYTES / (1024 * 1024);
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

/// Qui sépare les voix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    /// Nemotron-3-Diarization ([`listen`]).
    Voices,
    /// La méthode d’avant : des fenêtres de 10 s, puis un regroupement.
    Windows,
}

impl Engine {
    fn spec(self) -> &'static ModelSpec {
        match self {
            Engine::Voices => &listen::VOICES,
            Engine::Windows => &SEGMENTATION,
        }
    }

    fn flag(self) -> &'static str {
        match self {
            Engine::Voices => "voices",
            Engine::Windows => "windows",
        }
    }
}

/// Les modèles d’un moteur : ses voix, et l’empreinte. L’empreinte est la même pour les deux : une personne connue
/// reste reconnue.
fn installed_pair(data_dir: &Path, engine: Engine) -> Option<(Installed, Installed)> {
    Some((engine.spec().installed(data_dir)?, EMBEDDING.installed(data_dir)?))
}

/// Le moteur qui sert : Nemotron, sauf s’il manque ou n’a pas pu se charger et que celui d’avant est là.
fn engine(installed: &dyn Fn(&ModelSpec) -> Option<Installed>, voices_damaged: bool) -> Option<Engine> {
    installed(&EMBEDDING)?;
    let has = |engine: Engine| installed(engine.spec()).is_some();
    [(Engine::Voices, !voices_damaged), (Engine::Windows, true), (Engine::Voices, true)].into_iter().find(|&(engine, usable)| usable && has(engine)).map(|(engine, _)| engine)
}

fn engine_of(state: &AppState) -> Option<Engine> {
    let damaged = lock().damaged.as_ref().is_some_and(|(engine, _)| *engine == Engine::Voices);
    engine(&|spec| spec.installed(&state.data_dir), damaged)
}

// ---------------------------------------------------------------------------------------------------------------
// Processus de calcul
// ---------------------------------------------------------------------------------------------------------------

struct Models {
    segmentation: RefCell<ort::session::Session>,
    print: Print,
}

/// L’empreinte d’une voix.
struct Print {
    session: RefCell<ort::session::Session>,
    fbank: fbank::Fbank,
}

/// Les modèles de Nemotron : l’écoute des pistes et l’empreinte.
struct Voiced {
    listeners: listen::Listeners,
    print: Print,
}

fn load_voices(voices: &Path, embedding: &Path) -> AppResult<Voiced> {
    let [session] = sessions([embedding.join(EMBEDDING.files[0])])?;
    Ok(Voiced { listeners: listen::Listeners::load(voices)?, print: Print { session: RefCell::new(session), fbank: fbank::Fbank::new() } })
}

impl Print {
    fn embed(&self, samples: &[f32]) -> AppResult<Vec<f32>> {
        let (features, frames) = self.fbank.compute(samples);
        let tensor = ort::value::Tensor::from_array(([1, frames, fbank::MEL_BINS], features)).map_err(model_error)?;
        let mut session = self.session.borrow_mut();
        let outputs = session.run(ort::inputs![tensor]).map_err(model_error)?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(model_error)?;
        Ok(data.to_vec())
    }
}

impl Voiced {
    fn answer(&self, args: &Value) -> AppResult<Value> {
        if args["ranges"].is_array() {
            return Ok(json!({ "embedding": self.print.embed(&listen::ranges_of(args)?)? }));
        }
        self.listeners.listen(args)
    }
}

fn load(segmentation: &Path, embedding: &Path) -> AppResult<Models> {
    let [segmentation, session] = sessions([segmentation.join(SEGMENTATION.files[0]), embedding.join(EMBEDDING.files[0])])?;
    Ok(Models { segmentation: RefCell::new(segmentation), print: Print { session: RefCell::new(session), fbank: fbank::Fbank::new() } })
}

fn sessions<const N: usize>(paths: [PathBuf; N]) -> AppResult<[ort::session::Session; N]> {
    crate::platform::onnx_runtime::ready().map_err(model_error)?;
    let environment = ort::init().with_name("alfred-diarisation").build().map_err(model_error)?;
    let threads = (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(2, 8);
    #[cfg(test)]
    let threads = std::env::var("ALFRED_BANC_FILS").ok().and_then(|n| n.parse().ok()).unwrap_or(threads);
    let session = |path: PathBuf| -> AppResult<ort::session::Session> {
        ort::session::Session::builder(&environment)
            .map_err(model_error)?
            .with_intra_threads(threads)
            .map_err(model_error)?
            .commit_from_file(path)
            .map_err(model_error)
    };
    let sessions = paths.into_iter().map(session).collect::<AppResult<Vec<_>>>()?;
    Ok(sessions.try_into().unwrap_or_else(|_| unreachable!("une session par fichier")))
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

    /// `{"wav", "from", "to", "channel"}` : les fenêtres qui commencent entre `from` et `to` (secondes). Sans
    /// `channel`, `wav` est un son mono ; avec, `wav` sont les pistes d’un enregistrement (`tracks.wav`) et `channel` la
    /// piste lue ([`MIC`] ou [`SYSTEM`]).
    fn answer(&self, args: &Value) -> AppResult<Value> {
        if args["ranges"].is_array() {
            return Ok(json!({ "embedding": self.print.embed(&listen::ranges_of(args)?)? }));
        }
        let wav = PathBuf::from(args["wav"].as_str().ok_or_else(|| AppError::new("wav manquant"))?);
        let (from, to) = (args["from"].as_f64().unwrap_or(0.0), args["to"].as_f64().unwrap_or(0.0));
        let channel = args["channel"].as_u64().map(|c| c as usize);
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
                let last = first + WINDOW_SAMPLES as u64;
                let mut samples = match channel {
                    Some(channel) => super::audio_file::read_channel(&wav, channel, first, last),
                    None => super::audio_file::read_range(&wav, first, last),
                }
                .map_err(model_error)?;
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
                    Some(self.print.embed(&voice)?)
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
    let [engine, voices, embedding] = &args[..] else { return 2 };
    if engine == Engine::Voices.flag() {
        return crate::platform::compute_worker::serve(
            || Ok((load_voices(Path::new(voices), Path::new(embedding))?, "processeur".to_string())),
            |models, args| models.answer(args),
        );
    }
    crate::platform::compute_worker::serve(
        || Ok((load(Path::new(voices), Path::new(embedding))?, "processeur".to_string())),
        |models, args| models.answer(args),
    )
}

/// Une voix vient du micro quand son énergie y est au moins `SOURCE_RATIO` fois celle du son du système sur les images
/// où elle parle (et l’inverse pour le son du système) ; entre les deux, sa source reste inconnue.
pub const SOURCE_RATIO: f32 = 4.0;
/// Le marquage micro / son du système est désactivé : il compare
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

/// Piste du micro (à gauche) et du son du système (à droite) dans `tracks.wav`.
pub const MIC: usize = 0;
pub const SYSTEM: usize = 1;

/// Les fenêtres qui commencent entre `from` et `upper` (secondes), par tranches de [`SPAN`] : `channel` absent, celles
/// du son mono `wav` ; sinon celles d’une piste des pistes `wav`. `ask` calcule une tranche (le processus de
/// diarisation, ou les modèles d’un test) ; `each` reçoit la fin de chaque tranche. Rend les fenêtres-locuteurs (source
/// inconnue) et le nombre de fenêtres.
fn windows_between(
    ask: &mut dyn FnMut(&Value) -> AppResult<Value>,
    wav: &Path,
    channel: Option<usize>,
    from: f64,
    upper: f64,
    each: &mut dyn FnMut(f64),
) -> AppResult<(Vec<LocalSpeaker>, usize)> {
    let (mut out, mut windows, mut from) = (Vec::new(), 0, from);
    while from < upper {
        let to = (from + SPAN).min(upper);
        let mut args = json!({ "wav": wav, "from": from, "to": to });
        if let Some(channel) = channel {
            args["channel"] = json!(channel);
        }
        let reply = ask(&args)?;
        windows += reply["windows"].as_array().map_or(0, Vec::len);
        out.extend(locals_of(&reply));
        each(to);
        from = to;
    }
    Ok((out, windows))
}

/// Toutes les fenêtres d’un son, jusqu’à `upper` (secondes) : avec des pistes (`stereo`), celles du son du système
/// d’abord, puis celles du micro s’il y a des voix dans la visio ; sinon celles du son mélangé `wav`. `progress` reçoit
/// la part faite, de 0 à 1, sur un son de `duration` secondes.
fn all_windows(
    ask: &mut dyn FnMut(&Value) -> AppResult<Value>,
    wav: &Path,
    stereo: bool,
    upper: f64,
    duration: f64,
    progress: &(dyn Fn(f32) + Send + Sync),
) -> AppResult<(Vec<LocalSpeaker>, Tracks)> {
    let share = |from: f32, part: f32| move |to: f64| progress(from + part * (to / duration.max(1e-9)).min(1.0) as f32);
    if stereo {
        let tracks = tracks_of(wav);
        let (system, _) = windows_between(ask, &tracks, Some(SYSTEM), 0.0, upper, &mut share(0.0, 0.4))?;
        if system_speaks(&system) {
            let (mic, _) = windows_between(ask, &tracks, Some(MIC), 0.0, upper, &mut share(0.4, 0.6))?;
            return Ok(join_tracks(mic, system));
        }
    }
    let start = if stereo { 0.4 } else { 0.0 };
    let (mono, _) = windows_between(ask, wav, None, 0.0, upper, &mut share(start, 1.0 - start))?;
    Ok((mono, Tracks { stereo, ..Tracks::default() }))
}

/// Le son du système a des voix : au moins une de ses fenêtres-locuteurs a une empreinte. Sinon (réunion sans visio,
/// son du système muet ou refusé), les voix se séparent sur le son mélangé, comme avant les pistes.
pub fn system_speaks(system: &[LocalSpeaker]) -> bool {
    system.iter().any(|local| local.embedding.is_some())
}

/// Ce que la séparation a vu des pistes, pour le journal.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tracks {
    /// Les pistes existent (enregistrement, pas import).
    pub stereo: bool,
    /// Les voix se séparent piste par piste : le son du système a des voix.
    pub per_track: bool,
    /// Fenêtres-locuteurs du micro, dont l’écho retiré, et du son du système.
    pub mic: usize,
    pub echoes: usize,
    pub system: usize,
}

impl Tracks {
    pub fn describe(&self) -> String {
        if self.per_track {
            format!(
                "séparation par piste : micro {} fenêtres-locuteurs ({} écho retirées), son du système {}",
                self.mic, self.echoes, self.system
            )
        } else if self.stereo {
            "son mélangé (aucune voix dans le son du système)".to_string()
        } else {
            "son mélangé (pas de pistes)".to_string()
        }
    }
}

/// Les fenêtres des deux pistes réunies, sur le même axe du temps : chacune prend la source de sa piste (une voix du
/// micro et une du son du système ne se regroupent jamais), et l’écho de la visio dans le micro est retiré
/// ([`cluster::drop_echoes`]). Le micro se regroupe ensuite en autant de voix qu’il en entend : plusieurs personnes
/// peuvent parler dans la salle.
pub fn join_tracks(mut mic: Vec<LocalSpeaker>, mut system: Vec<LocalSpeaker>) -> (Vec<LocalSpeaker>, Tracks) {
    mic.iter_mut().for_each(|local| local.source = Source::Mic);
    system.iter_mut().for_each(|local| local.source = Source::System);
    let echoes = cluster::drop_echoes(&mut mic, &system);
    let tracks = Tracks { stereo: true, per_track: true, mic: mic.len(), echoes, system: system.len() };
    mic.extend(system);
    (mic, tracks)
}

/// Le nombre de locuteurs de chaque source, pour le journal : « micro 1, son du système 2 ».
fn by_source(sources: &[Source]) -> String {
    let count = |kind: Source| sources.iter().filter(|s| **s == kind).count();
    let mut parts = vec![format!("micro {}", count(Source::Mic)), format!("son du système {}", count(Source::System))];
    if count(Source::Unknown) > 0 {
        parts.push(format!("inconnue {}", count(Source::Unknown)));
    }
    parts.join(", ")
}

/// Une séparation complète, avec ce qu’il faut pour le journal de la réunion.
pub struct Separation {
    pub diarization: Diarization,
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
        return Separation { diarization: Diarization::default(), locals: total, embeddings: 0, groups_before: 0 };
    }
    let embeddings: Vec<Vec<f32>> = with.iter().map(|&i| locals[i].embedding.clone().unwrap_or_default()).collect();
    let real = cluster::real_speech(&locals);
    let speech: Vec<f32> = with.iter().map(|&i| real[i]).collect();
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
        diarization: Diarization { turns, embeddings: order.iter().map(|&s| centroids[s].clone()).collect(), sources: order.iter().map(|&s| kinds[s]).collect() },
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
fn journal_separation(dir: &Path, what: &str, separation: &Separation, max_groups: Option<usize>, elapsed: std::time::Duration, levels: &str, tracks: &Tracks) {
    let count = separation.diarization.embeddings.len();
    let mut speech = vec![0f64; count];
    for turn in &separation.diarization.turns {
        if let Some(total) = speech.get_mut(turn.speaker) {
            *total += turn.end - turn.start;
        }
    }
    let speakers: Vec<String> = (0..count)
        .map(|s| format!("locuteur {} : {:.1} s, {}", s + 1, speech[s], separation.diarization.sources.get(s).copied().unwrap_or_default().label()))
        .collect();
    journal(
        dir,
        &format!(
            "{what} : {} fenêtres-locuteurs, {} empreintes, {} groupes avant fusion, {count} locuteurs (participants : {}), calcul {:.1} s. {}, locuteurs par source : {}. Pistes : {levels}. {}. Similarité des empreintes moyennes : {}",
            separation.locals,
            separation.embeddings,
            separation.groups_before,
            max_groups.map_or("inconnu".to_string(), |m| m.to_string()),
            elapsed.as_secs_f64(),
            tracks.describe(),
            by_source(&separation.diarization.sources),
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
    loaded: Option<(Engine, Arc<Worker>)>,
    downloading: Option<(u64, u64)>,
    /// Le téléchargement est celui de [`ensure_after_startup`] : la séparation d’avant sert toujours, rien à montrer.
    quiet: bool,
    error: Option<String>,
    damaged: Option<(Engine, String)>,
}

fn lock() -> std::sync::MutexGuard<'static, ModelState> {
    static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn worker(state: &AppState, engine: Engine) -> AppResult<Arc<Worker>> {
    static START: Mutex<()> = Mutex::new(());
    let _start = START.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, worker)) = lock().loaded.clone().filter(|(loaded, _)| *loaded == engine) {
        return Ok(worker);
    }
    let (voices, embedding) = installed_pair(&state.data_dir, engine).ok_or_else(missing_model)?;
    let exe = std::env::current_exe().map_err(model_error)?;
    let voices_dir = voices.dir.to_string_lossy().to_string();
    match Worker::start(&exe, &[WORKER_FLAG, engine.flag(), &voices_dir], &embedding.dir) {
        Ok(worker) => {
            let worker = Arc::new(worker);
            let mut current = lock();
            current.damaged = current.damaged.take().filter(|(damaged, _)| *damaged != engine);
            current.loaded = Some((engine, worker.clone()));
            Ok(worker)
        }
        Err(failure) => {
            let (spec, installed) = if engine == Engine::Voices { (&listen::VOICES, &voices) } else { (&EMBEDDING, &embedding) };
            let error = model_error(unsupported(spec, installed, &failure.into_error().message));
            lock().damaged = Some((engine, error.message.clone()));
            crate::meetings::live::emit(state, EVENT, Value::Null);
            Err(error)
        }
    }
}

/// Une demande au processus ; tombé, il est relancé une fois.
fn call(state: &AppState, engine: Engine, args: &Value) -> AppResult<Value> {
    let mut last = None;
    for _ in 0..2 {
        let worker = worker(state, engine)?;
        match worker.call(args) {
            Ok(reply) => return Ok(reply),
            Err(failure) => {
                let mut current = lock();
                if current.loaded.as_ref().is_some_and(|(_, loaded)| Arc::ptr_eq(loaded, &worker)) {
                    current.loaded = None;
                }
                last = Some(failure.into_error());
            }
        }
    }
    Err(model_error(last.map(|error| error.message).unwrap_or_else(|| "calcul impossible".into())))
}

/// L’empreinte d’une voix, prise sur ces plages (échantillons) d’une piste : pour garder la voix de quelqu’un après la
/// réunion, quand les empreintes sont effacées.
pub fn print(state: &AppState, wav: &Path, track: Option<usize>, ranges: &[[u64; 2]]) -> AppResult<Vec<f32>> {
    let engine = engine_of(state).ok_or_else(missing_model)?;
    let wav = if track.is_some() { tracks_of(wav) } else { wav.to_path_buf() };
    let reply = call(state, engine, &json!({ "wav": wav, "channel": track, "ranges": ranges }))?;
    let print: Vec<f32> = reply["embedding"].as_array().into_iter().flatten().map(|value| value.as_f64().unwrap_or(0.0) as f32).collect();
    if print.is_empty() {
        return Err(model_error("aucune empreinte"));
    }
    Ok(print)
}

/// Arrête le processus (fin d’une diarisation) : il rend sa mémoire.
pub fn release() {
    lock().loaded = None;
}

pub fn model_status(state: &AppState) -> Value {
    let installed = engine_of(state).and_then(|engine| installed_pair(&state.data_dir, engine));
    let current = lock();
    let downloading = current.downloading.filter(|_| !current.quiet);
    let status = if downloading.is_some() {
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
        "received": downloading.map(|(received, _)| received),
        "total": downloading.map(|(_, total)| total),
        "error": current.error,
        "damaged": current.damaged.as_ref().map(|(_, message)| message),
        "revision": installed.map(|(voices, _)| short_revision(&voices.revision)),
    })
}

pub fn installed(state: &AppState) -> bool {
    engine_of(state).is_some()
}

/// Attente au démarrage d’Alfred avant le téléchargement de fond : le démarrage passe d’abord, puis l’aiguilleur.
const STARTUP_DELAY: std::time::Duration = std::time::Duration::from_secs(60);

/// Un poste qui sépare déjà les voix avec les modèles d’avant reçoit Nemotron en arrière-plan, une fois par lancement
/// d’Alfred. Ce qui est installé sert en attendant. Une panne va au journal : le prochain lancement réessaie.
pub fn ensure_after_startup(state: &Arc<AppState>) {
    if cfg!(test) {
        return;
    }
    let state = Arc::downgrade(state);
    let _ = std::thread::Builder::new().name("voices-download".into()).spawn(move || {
        std::thread::sleep(STARTUP_DELAY);
        let Some(state) = state.upgrade() else { return };
        if installed_pair(&state.data_dir, Engine::Windows).is_some() && listen::VOICES.installed(&state.data_dir).is_none() {
            log::info!("Séparation des voix : nouveau modèle, téléchargement en arrière-plan ({} Mo)", listen::VOICES_BYTES / (1024 * 1024));
            fetch(state, true);
        }
    });
}

/// Télécharge les deux modèles, en vérifiant chaque fichier.
pub fn download(state: Arc<AppState>) {
    fetch(state, false);
}

fn fetch(state: Arc<AppState>, quiet: bool) {
    {
        let mut current = lock();
        if current.downloading.is_some() {
            // Demandé pendant le téléchargement de fond : il se montre.
            current.quiet &= quiet;
            return;
        }
        current.downloading = Some((0, DOWNLOAD_BYTES));
        current.quiet = quiet;
        current.error = None;
    }
    crate::kernel::blocking::spawn(async move {
        let mut result = Ok(String::new());
        for (spec, offset, bytes) in [(&listen::VOICES, 0, listen::VOICES_BYTES), (&EMBEDDING, listen::VOICES_BYTES, EMBEDDING_BYTES)] {
            // En arrière-plan, l’empreinte est déjà là : elle ne change pas toute seule.
            if quiet && spec.installed(&state.data_dir).is_some() {
                continue;
            }
            let notifier = state.clone();
            let notified = std::sync::atomic::AtomicU64::new(0);
            let models = state.port::<dyn LocalModels>();
            result = models.fetch(spec, &state, bytes, &model_error, Box::new(move |received, _| {
                lock().downloading = Some((offset + received, DOWNLOAD_BYTES));
                if received >= notified.load(std::sync::atomic::Ordering::Relaxed) + 2 * 1024 * 1024 {
                    notified.store(received, std::sync::atomic::Ordering::Relaxed);
                    crate::meetings::live::emit(&notifier, EVENT, Value::Null);
                }
            }))
            .await;
            if result.is_err() {
                break;
            }
        }
        {
            let mut current = lock();
            current.downloading = None;
            let error = result.err().map(|error| error.message);
            if let Some(error) = &error {
                log::warn!("{error}");
            } else {
                current.damaged = None;
            }
            current.error = error.filter(|_| !current.quiet);
        }
        crate::meetings::live::emit(&state, EVENT, Value::Null);
    });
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
            let started = std::time::Instant::now();
            if engine_of(&self.state).ok_or_else(missing_model)? == Engine::Voices {
                let mut voices = listen_with(self.state.clone(), wav.to_path_buf());
                voices.max_voices = participants;
                let result = crate::kernel::blocking::run(|| whole(&mut voices, "Séparation complète", progress));
                // Le modèle ne se charge pas : la séparation d’avant prend le relais si elle est là.
                if result.is_ok() || engine_of(&self.state) == Some(Engine::Voices) {
                    return result;
                }
            }
            let duration = super::audio_file::samples(wav) as f64 / 16_000.0;
            let upper = (duration - WINDOW).max(0.0) + STEP;
            let state = self.state.clone();
            let mut ask = |args: &Value| crate::kernel::blocking::run(|| call(&state, Engine::Windows, args));
            let stereo = super::audio_file::track_samples(&tracks_of(wav)) > 0;
            let (mut locals, tracks) = all_windows(&mut ask, wav, stereo, upper, duration, progress)?;
            let (wav, dir) = (wav.to_path_buf(), wav.parent().map(Path::to_path_buf).unwrap_or_default());
            Ok(crate::kernel::blocking::run(move || {
                let energies = super::audio_file::read_energies(&tracks_of(&wav), 0, FRAME_SAMPLES).unwrap_or_default();
                if !tracks.per_track {
                    assign_sources(&mut locals, &energies);
                }
                let separation = separate(locals, duration, participants);
                let levels = track_levels(&energies);
                journal_separation(&dir, &format!("Séparation complète ({})", wav.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), &separation, participants, started.elapsed(), &levels, &tracks);
                separation.diarization
            }))
        })
    }
}

fn listen_with(state: Arc<AppState>, wav: PathBuf) -> listen::Voices {
    listen::Voices::new(Box::new(move |args: &Value| call(&state, Engine::Voices, args)), wav)
}

/// Écoute tout ce qui reste d’une réunion et rend la séparation finale.
fn whole(voices: &mut listen::Voices, what: &str, progress: &dyn Fn(f32)) -> AppResult<Diarization> {
    let started = std::time::Instant::now();
    voices.advance(true, progress)?;
    let diarization = voices.diarization()?;
    journal_voices(voices, what, started);
    Ok(diarization)
}

fn journal_voices(voices: &listen::Voices, what: &str, started: std::time::Instant) {
    let line = format!("{what} : calcul {:.1} s. {}", started.elapsed().as_secs_f64(), voices.describe());
    journal(voices.wav().parent().unwrap_or(Path::new("")), &line);
}

/// Calcule une tranche : le processus de séparation (ou les modèles d’un essai).
type Ask = Box<dyn FnMut(&Value) -> AppResult<Value> + Send>;

/// La séparation des voix pendant l’enregistrement, avec le moteur choisi au début de la réunion.
pub enum Live {
    Voices(Box<listen::Voices>),
    Windows(Box<LiveWindows>),
}

impl Live {
    pub fn new(state: Arc<AppState>, wav: PathBuf) -> Self {
        if engine_of(&state) == Some(Engine::Voices) {
            Live::Voices(Box::new(listen_with(state, wav)))
        } else {
            Live::Windows(Box::new(LiveWindows::with(Box::new(move |args: &Value| call(&state, Engine::Windows, args)), wav)))
        }
    }

    /// Le nombre de participants, s’il est connu : la séparation ne rend pas plus de locuteurs.
    pub fn set_participants(&mut self, participants: Option<usize>) {
        match self {
            Live::Voices(voices) => voices.max_voices = participants,
            Live::Windows(windows) => windows.tracker.max_groups = participants,
        }
    }

    /// Une passe, sur ce fil (bloquant). Rend `None` quand il n’y a rien de neuf.
    pub fn advance(&mut self) -> AppResult<Option<Diarization>> {
        match self {
            Live::Voices(voices) => {
                let started = std::time::Instant::now();
                if !voices.advance(false, &|_| {})? {
                    return Ok(None);
                }
                let diarization = voices.diarization()?;
                journal_voices(voices, "Passe en direct", started);
                Ok(Some(diarization))
            }
            Live::Windows(windows) => windows.advance(false),
        }
    }

    /// La séparation finale. Seul le son pas encore entendu se calcule.
    pub fn finish(self) -> AppResult<Diarization> {
        match self {
            Live::Voices(mut voices) => whole(&mut voices, "Séparation finale", &|_| {}),
            Live::Windows(windows) => windows.finish(),
        }
    }
}

/// La séparation d’avant pendant l’enregistrement : chaque passe calcule les fenêtres complètes du son écrit
/// depuis la précédente, puis regroupe tout ce qui a été vu ([`cluster::Tracker`], numéros stables). À l’arrêt,
/// [`LiveWindows::finish`] calcule les dernières fenêtres puis regroupe toutes les fenêtres à neuf : la séparation finale ne
/// recalcule aucune empreinte, mais ne garde rien des erreurs des passes en direct.
pub struct LiveWindows {
    /// Calcule une tranche de fenêtres : le processus de diarisation (ou les modèles d’un essai).
    ask: Ask,
    wav: PathBuf,
    /// Début de la prochaine fenêtre à calculer, en secondes.
    next: f64,
    tracker: cluster::Tracker,
    /// Énergie du micro et du son du système, image par image, lue au fil de l’eau dans `tracks.wav`.
    energies: Vec<(f32, f32)>,
    /// Toutes les fenêtres-locuteurs du son du système : l’écho du micro se reconnaît contre elles.
    system: Vec<LocalSpeaker>,
    /// Ce que la séparation a vu des pistes. Tant que le son du système n’a pas de voix, les voix se séparent sur le
    /// son mélangé ; dès qu’il en a, le micro est calculé depuis le début et les voix se séparent par piste.
    tracks: Tracks,
}

impl LiveWindows {
    fn with(ask: Ask, wav: PathBuf) -> Self {
        Self { ask, wav, next: 0.0, tracker: cluster::Tracker::default(), energies: Vec::new(), system: Vec::new(), tracks: Tracks::default() }
    }

    fn dir(&self) -> PathBuf {
        self.wav.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// Calcule les fenêtres complètes encore à faire, puis la source de chacune. Rend le nombre de fenêtres calculées.
    fn compute(&mut self, finished: bool) -> AppResult<usize> {
        let tracks = tracks_of(&self.wav);
        let stereo = super::audio_file::track_samples(&tracks) > 0;
        // Les pistes sont écrites en même temps que le son mélangé : on s’arrête au plus court des deux.
        let samples = super::audio_file::samples(&self.wav);
        let samples = if stereo { samples.min(super::audio_file::track_samples(&tracks)) } else { samples };
        let duration = samples as f64 / 16_000.0;
        // Une fenêtre ne se calcule qu’entière : elle commence au plus tard à `duration - WINDOW`.
        let upper = if finished { (duration - WINDOW).max(0.0) + STEP } else { duration - WINDOW + 1e-6 };
        if self.next >= upper {
            if finished {
                self.read_energies();
            }
            return Ok(0);
        }
        let (from, dir) = (self.next, self.dir());
        let ask = &mut *self.ask;
        self.tracks.stereo = stereo;
        let windows = if !stereo {
            let (mono, windows) = windows_between(&mut *ask, &self.wav, None, from, upper, &mut |_| {})?;
            self.tracker.add(mono);
            windows
        } else {
            let (mut system, windows) = windows_between(&mut *ask, &tracks, Some(SYSTEM), from, upper, &mut |_| {})?;
            system.iter_mut().for_each(|local| local.source = Source::System);
            self.system.extend(system.iter().cloned());
            if self.tracks.per_track {
                let (mut mic, _) = windows_between(&mut *ask, &tracks, Some(MIC), from, upper, &mut |_| {})?;
                mic.iter_mut().for_each(|local| local.source = Source::Mic);
                // L’écho se reconnaît contre le son du système de ce moment, fenêtres d’avant comprises.
                let near = self.system.partition_point(|local| local.window_start < from - 2.0 * WINDOW);
                self.tracks.echoes += cluster::drop_echoes(&mut mic, &self.system[near..]);
                self.tracks.mic += mic.len();
                self.tracks.system += system.len();
                self.tracker.add(mic);
                self.tracker.add(system);
            } else if system_speaks(&self.system) {
                // Les premières voix de la visio : le micro est calculé depuis le début, et toutes les fenêtres sont
                // remplacées par celles des deux pistes.
                let started = std::time::Instant::now();
                let (mic, mic_windows) = windows_between(&mut *ask, &tracks, Some(MIC), 0.0, upper, &mut |_| {})?;
                let (joined, counts) = join_tracks(mic, self.system.clone());
                self.tracks = counts;
                self.tracker.replace(joined);
                journal(
                    &dir,
                    &format!(
                        "Voix dans le son du système à {duration:.0} s : séparation par piste, micro calculé depuis le début ({mic_windows} fenêtres, {:.1} s)",
                        started.elapsed().as_secs_f64()
                    ),
                );
            } else {
                let (mono, _) = windows_between(&mut *ask, &self.wav, None, from, upper, &mut |_| {})?;
                self.tracker.add(mono);
            }
            windows
        };
        self.next = upper;
        self.read_energies();
        Ok(windows)
    }

    /// Lit la suite de l’énergie des pistes (journal) ; sur le son mélangé, la source de chaque fenêtre en dépend.
    fn read_energies(&mut self) {
        let read = super::audio_file::read_energies(&tracks_of(&self.wav), self.energies.len() as u64, FRAME_SAMPLES).unwrap_or_default();
        self.energies.extend(read);
        if !self.tracks.per_track {
            // Toutes les fenêtres : le son du système a pu commencer après les premières.
            assign_sources(self.tracker.locals_mut(), &self.energies);
        }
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
                "Passe en direct à {duration:.0} s : {windows} fenêtres calculées, {} empreintes, {} groupes avant fusion, {} après, {} numéros suivis ({} nouveaux), participants : {}, sources (inconnue/micro/système) {}/{}/{}, calcul {:.1} s. {}, locuteurs suivis par source : {}. Pistes : {}. Groupes : {}. Similarité des locuteurs suivis : {}",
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
                self.tracks.describe(),
                by_source(self.tracker.kinds()),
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
        journal_separation(&dir, "Séparation finale", &separation, participants, started.elapsed(), &levels, &self.tracks);
        Ok(separation.diarization)
    }
}

pub async fn handle(state: &Arc<AppState>, command: &str, _args: &Value) -> Option<AppResult<Value>> {
    match command {
        "meetings.diarization.model" => Some(Ok(model_status(state))),
        "meetings.diarization.download" => Some({
            download(state.clone());
            Ok(model_status(state))
        }),
        _ => None,
    }
}

/// Pour les essais sur de vrais enregistrements : la diarisation complète de chaque son dans ce processus (ONNX
/// Runtime n’y charge les modèles qu’une fois), avec les modèles du cache de Hugging Face. Rend aussi le temps de calcul.
#[cfg(test)]
pub(crate) fn diarize_with_hub_models(wavs: &[PathBuf]) -> Vec<(Diarization, std::time::Duration)> {
    let cache = crate::ai::api::hub_cache();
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

    /// Nemotron sert dès qu’il est là. Absent ou abîmé, la séparation d’avant prend le relais ; rien n’est perdu.
    #[test]
    fn the_former_engine_serves_until_the_new_one_works() {
        let (data, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let chosen = |damaged| engine(&|spec| spec.installed_in(data.path(), cache.path()), damaged);
        let install = |spec: &ModelSpec| {
            for file in spec.files {
                let path = spec.snapshot_dir(cache.path(), spec.legacy_revision).join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "modèle").unwrap();
            }
        };
        install(&EMBEDDING);
        assert_eq!(chosen(false), None);
        install(&SEGMENTATION);
        assert_eq!(chosen(false), Some(Engine::Windows));
        install(&listen::VOICES);
        assert_eq!(chosen(false), Some(Engine::Voices));
        assert_eq!(chosen(true), Some(Engine::Windows));
        SEGMENTATION.remove_from_cache(cache.path()).unwrap();
        assert_eq!(chosen(true), Some(Engine::Voices), "seul moteur : l’erreur se dit");
    }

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
        const { assert!(!SOURCES) };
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

    /// Un faux processus de diarisation : une fenêtre par pas de 2 s. Le son du système a une voix distante (ou rien
    /// qu’un bruit sans empreinte) ; le micro, la voix de la personne au micro, l’écho de la voix distante et une
    /// personne de la salle qui parle surtout en même temps que la visio ; le son mélangé, une seule voix.
    fn fake_worker(system_voice: bool, calls: &mut Vec<Option<u64>>) -> impl FnMut(&Value) -> AppResult<Value> + '_ {
        move |args: &Value| {
            let channel = args["channel"].as_u64();
            calls.push(channel);
            let locals = match channel {
                Some(1) if system_voice => json!([{ "ranges": [[150, 300]], "exclusive": 2.5, "embedding": [0.0, 1.0, 0.0, 0.0] }]),
                Some(1) => json!([{ "ranges": [[150, 160]], "exclusive": 0.1, "embedding": null }]),
                Some(_) => json!([
                    { "ranges": [[0, 150]], "exclusive": 2.5, "embedding": [1.0, 0.0, 0.0, 0.0] },
                    { "ranges": [[180, 330]], "exclusive": 2.5, "embedding": [0.0, 0.0, 1.0, 0.0] },
                    { "ranges": [[154, 304]], "exclusive": 2.5, "embedding": [0.1, 1.0, 0.0, 0.1] }
                ]),
                None => json!([{ "ranges": [[0, 300]], "exclusive": 3.0, "embedding": [1.0, 0.0, 0.0, 0.0] }]),
            };
            let (from, to) = (args["from"].as_f64().unwrap(), args["to"].as_f64().unwrap());
            let mut windows = Vec::new();
            let mut start = (from / STEP).ceil() * STEP;
            while start < to {
                windows.push(json!({ "start": start, "frames": 589, "locals": locals }));
                start += STEP;
            }
            Ok(json!({ "windows": windows }))
        }
    }

    #[test]
    fn voices_are_separated_track_by_track_and_the_microphone_can_hold_several_people() {
        let (duration, wav) = (40.0, Path::new("/réunion/audio.wav"));
        let upper = (duration - WINDOW).max(0.0) + STEP;
        let mut calls = Vec::new();
        let (locals, tracks) = all_windows(&mut fake_worker(true, &mut calls), wav, true, upper, duration, &|_| {}).unwrap();
        // Le son du système d’abord, puis le micro ; jamais le son mélangé.
        assert_eq!(calls, vec![Some(1), Some(0)]);
        assert!(tracks.per_track);
        assert_eq!((tracks.mic, tracks.system, tracks.echoes), (48, 16, 16));
        assert!(tracks.describe().contains("16 écho retirées"), "{}", tracks.describe());
        let separation = separate(locals, duration, None);
        // Deux voix au micro (la personne au micro et une personne de la salle), une dans la visio ; l’écho ne fait
        // pas de voix de plus.
        let mut sources = separation.diarization.sources.clone();
        sources.sort_by_key(|s| *s as usize);
        assert_eq!(sources, vec![Source::Mic, Source::Mic, Source::System]);
        // Le nombre de participants reste global : deux, et jamais le micro avec la visio.
        let capped = separate(all_windows(&mut fake_worker(true, &mut Vec::new()), wav, true, upper, duration, &|_| {}).unwrap().0, duration, Some(2));
        let mut capped_sources = capped.diarization.sources.clone();
        capped_sources.sort_by_key(|s| *s as usize);
        assert_eq!(capped_sources, vec![Source::Mic, Source::System]);
    }

    #[test]
    fn without_voices_in_the_system_sound_the_mixed_sound_is_separated_as_before() {
        let (duration, wav) = (40.0, Path::new("/réunion/audio.wav"));
        let upper = (duration - WINDOW).max(0.0) + STEP;
        let mut calls = Vec::new();
        let (locals, tracks) = all_windows(&mut fake_worker(false, &mut calls), wav, true, upper, duration, &|_| {}).unwrap();
        assert_eq!(calls, vec![Some(1), None]);
        assert!(!tracks.per_track && tracks.stereo);
        assert_eq!(tracks.describe(), "son mélangé (aucune voix dans le son du système)");
        assert!(locals.iter().all(|l| l.source == Source::Unknown));
        assert_eq!(separate(locals, duration, None).diarization.embeddings.len(), 1);
        // Sans pistes (import) : le son mélangé seul.
        let mut calls = Vec::new();
        let (_, tracks) = all_windows(&mut fake_worker(true, &mut calls), wav, false, upper, duration, &|_| {}).unwrap();
        assert_eq!(calls, vec![None]);
        assert_eq!(tracks.describe(), "son mélangé (pas de pistes)");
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

    /// Une empreinte effacée à la fin de la réunion se recalcule depuis le son : elle reconnaît la même personne, et pas une
    /// autre. Deux voix de synthèse, un fichier chacune : `ALFRED_PRINT_A=… ALFRED_PRINT_B=… cargo test --lib
    /// a_print_comes_back_from_the_sound -- --ignored --nocapture`.
    #[test]
    #[ignore = "vrais modèles : lit le cache de Hugging Face"]
    fn a_print_comes_back_from_the_sound() {
        let installed = |spec: &ModelSpec| spec.installed_in(Path::new("/nonexistent"), &crate::ai::api::hub_cache()).expect("modèle dans le cache").dir;
        let models = load(&installed(&SEGMENTATION), &installed(&EMBEDDING)).unwrap();
        // Les deux moitiés d’un son : ce qu’il a dit d’abord, puis le reste.
        let halves = |name: &str| {
            let wav = PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name}")));
            let end = super::super::audio_file::samples(&wav) as u64;
            [[0, end / 2], [end / 2, end]].map(|range| {
                let reply = models.answer(&json!({ "wav": wav, "channel": null, "ranges": [range] })).unwrap();
                reply["embedding"].as_array().unwrap().iter().map(|value| value.as_f64().unwrap() as f32).collect::<Vec<f32>>()
            })
        };
        let (a, b) = (halves("ALFRED_PRINT_A"), halves("ALFRED_PRINT_B"));
        let (same, other) = ([cluster::cosine(&a[0], &a[1]), cluster::cosine(&b[0], &b[1])], cluster::cosine(&a[0], &b[1]));
        eprintln!("même voix : {same:.2?} ; l’autre : {other:.2}");
        assert!(same.iter().all(|same| *same >= super::super::VOICE_MATCH) && other < super::super::EXPECTED_VOICE_MATCH);
    }

    /// Bout à bout sur les vrais modèles, s’ils sont dans le cache de Hugging Face, et un son de test :
    /// `MEETING_TEST_WAV=… cargo test diarize_a_real_recording -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn diarize_a_real_recording() {
        let wav = PathBuf::from(std::env::var("MEETING_TEST_WAV").expect("MEETING_TEST_WAV"));
        let cache = crate::ai::api::hub_cache();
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

// En fin de fichier : `rust-messages.mjs` arrête de lire au premier module de test.
#[cfg(test)]
#[path = "banc_tests.rs"]
mod banc;
#[cfg(test)]
#[path = "banc_corpus_tests.rs"]
mod banc_corpus;
