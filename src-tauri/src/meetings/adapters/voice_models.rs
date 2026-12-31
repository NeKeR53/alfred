//! Les modèles de la séparation des voix (ONNX Runtime) et le processus à part qui les calcule.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::kernel::error::AppResult;
use crate::meetings::diarize::{fbank, listen, EMBEDDING, SEGMENTATION, WINDOW_SAMPLES};
use crate::platform::compute_worker::{self, Failure, Worker};

fn raw(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub(in crate::meetings) struct Models {
    segmentation: RefCell<ort::session::Session>,
    pub(in crate::meetings) print: Print,
}

/// L’empreinte d’une voix.
pub(in crate::meetings) struct Print {
    session: RefCell<ort::session::Session>,
    fbank: fbank::Fbank,
}

/// Les modèles de Nemotron : l’écoute des pistes et l’empreinte.
pub(in crate::meetings) struct Voiced {
    pub(in crate::meetings) listeners: listen::Listeners,
    pub(in crate::meetings) print: Print,
}

/// Le modèle d’empreinte seul.
pub(in crate::meetings) fn load_print(embedding: &Path) -> Result<Print, String> {
    let [session] = sessions([embedding.join(EMBEDDING.files[0])])?;
    Ok(Print { session: RefCell::new(session), fbank: fbank::Fbank::new() })
}

impl Print {
    pub(in crate::meetings) fn embed(&self, samples: &[f32]) -> Result<Vec<f32>, String> {
        let (features, frames) = self.fbank.compute(samples);
        let tensor = ort::value::Tensor::from_array(([1, frames, fbank::MEL_BINS], features)).map_err(raw)?;
        let mut session = self.session.borrow_mut();
        let outputs = session.run(ort::inputs![tensor]).map_err(raw)?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(raw)?;
        Ok(data.to_vec())
    }
}

pub(in crate::meetings) fn load(segmentation: &Path, embedding: &Path) -> Result<Models, String> {
    let [segmentation, session] = sessions([segmentation.join(SEGMENTATION.files[0]), embedding.join(EMBEDDING.files[0])])?;
    Ok(Models { segmentation: RefCell::new(segmentation), print: Print { session: RefCell::new(session), fbank: fbank::Fbank::new() } })
}

fn sessions<const N: usize>(paths: [PathBuf; N]) -> Result<[ort::session::Session; N], String> {
    crate::platform::onnx_runtime::ready().map_err(raw)?;
    let environment = ort::init().with_name("alfred-diarisation").build().map_err(raw)?;
    let threads = (std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get) / 2).clamp(2, 8);
    #[cfg(test)]
    let threads = std::env::var("ALFRED_BANC_FILS").ok().and_then(|n| n.parse().ok()).unwrap_or(threads);
    let session = |path: PathBuf| -> Result<ort::session::Session, String> {
        ort::session::Session::builder(&environment)
            .map_err(raw)?
            .with_intra_threads(threads)
            .map_err(raw)?
            .commit_from_file(path)
            .map_err(raw)
    };
    let sessions = paths.into_iter().map(session).collect::<Result<Vec<_>, _>>()?;
    Ok(sessions.try_into().unwrap_or_else(|_| unreachable!("une session par fichier")))
}

impl Models {
    /// Les classes de chaque image, pour chaque fenêtre.
    pub(in crate::meetings) fn segment(&self, windows: &[Vec<f32>]) -> Result<Vec<Vec<usize>>, String> {
        let mut input = Vec::with_capacity(windows.len() * WINDOW_SAMPLES);
        windows.iter().for_each(|w| input.extend_from_slice(w));
        let tensor = ort::value::Tensor::from_array(([windows.len(), 1, WINDOW_SAMPLES], input)).map_err(raw)?;
        let mut session = self.segmentation.borrow_mut();
        let outputs = session.run(ort::inputs![tensor]).map_err(raw)?;
        let (shape, data) = outputs[0].try_extract_tensor::<f32>().map_err(raw)?;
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
}

/// Le processus de séparation, vu d’Alfred.
pub(in crate::meetings) struct VoiceProcess(Worker);

impl VoiceProcess {
    pub(in crate::meetings) fn start(program: &Path, args: &[&str], dir: &Path) -> AppResult<Self> {
        Worker::start(program, args, dir).map(Self).map_err(Failure::into_error)
    }

    pub(in crate::meetings) fn call(&self, args: &Value) -> AppResult<Value> {
        self.0.call(args).map_err(Failure::into_error)
    }
}

/// Le côté processus : charge les modèles, puis répond jusqu’à la fin de son entrée.
pub(in crate::meetings) fn serve<M>(load: impl FnOnce() -> AppResult<(M, String)>, answer: impl Fn(&M, &Value) -> AppResult<Value>) -> i32 {
    compute_worker::serve(load, answer)
}
