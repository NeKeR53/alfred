//! Le moteur d’écoute de Nemotron (transcribe.cpp) : un flux par piste, sur son fil, avec son modèle.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use serde_json::{json, Value};
use transcribe_cpp::{
    init_backends_with, Backend, BackendMask, DiarizeExtension, DiarizeOptions, DiarizeSessionOptions, Model, ModelOptions, Nemotron3DiarDiarizeOptions,
    Nemotron3DiarPreset,
};

use crate::kernel::error::AppResult;
use crate::meetings::diarize::model_error;

/// Prépare le moteur et charge le modèle une fois : un fichier abîmé se dit ici.
pub(in crate::meetings) fn check(model: &Path) -> AppResult<()> {
    init_backends_with(None::<&Path>, BackendMask::for_backend(Backend::Cpu)).map_err(model_error)?;
    open_model(model)?;
    Ok(())
}

/// Le flux emprunte sa session : il vit sur son fil.
pub(in crate::meetings) struct Stream {
    sound: mpsc::Sender<Option<Vec<f32>>>,
    heard: mpsc::Receiver<Result<Value, String>>,
}

impl Stream {
    pub(in crate::meetings) fn open(model: PathBuf, threads: usize) -> AppResult<Self> {
        let (sound, sounds) = mpsc::channel::<Option<Vec<f32>>>();
        let (answers, heard) = mpsc::channel();
        std::thread::Builder::new()
            .name("alfred-voices".into())
            .spawn(move || {
                if let Err(error) = follow(&model, threads, &sounds, &answers) {
                    let _ = answers.send(Err(error));
                }
            })
            .map_err(model_error)?;
        Ok(Self { sound, heard })
    }

    /// Un son de plus (`None` : la fin), et les tours entendus depuis le début. `None` : le fil s’est arrêté.
    pub(in crate::meetings) fn feed(&self, sound: Option<Vec<f32>>) -> Option<Result<Value, String>> {
        self.sound.send(sound).ok().and_then(|()| self.heard.recv().ok())
    }
}

fn open_model(path: &Path) -> AppResult<Model> {
    Model::load_with(path, &ModelOptions { backend: Backend::Cpu, ..Default::default() }).map_err(model_error)
}

/// Le fil d’une piste : chaque son reçu donne une réponse ; `None` finit l’écoute.
fn follow(path: &Path, threads: usize, sounds: &mpsc::Receiver<Option<Vec<f32>>>, answers: &mpsc::Sender<Result<Value, String>>) -> Result<(), String> {
    let text = |error: transcribe_cpp::Error| error.to_string();
    let model = open_model(path).map_err(|error| error.message)?;
    #[cfg(test)]
    let threads = std::env::var("ALFRED_BANC_FILS").ok().and_then(|n| n.parse().ok()).unwrap_or(threads);
    let mut session = model.diarize_session_with(&DiarizeSessionOptions { n_threads: threads as i32, ..Default::default() }).map_err(text)?;
    let mut preset = Nemotron3DiarDiarizeOptions::default();
    // Le plus précis : il rend les tours par blocs de 27 s.
    preset.preset = Some(Nemotron3DiarPreset::VeryHighLatency);
    let mut options = DiarizeOptions::default();
    options.family = Some(DiarizeExtension::Nemotron3Diar(preset));
    let mut stream = session.stream(&options).map_err(text)?;
    for sound in sounds {
        let last = sound.is_none();
        let update = match sound {
            Some(samples) => stream.feed(&samples),
            None => stream.flush(),
        }
        .map_err(text)?;
        let turns: Vec<Value> = update.segments.iter().map(|turn| json!([turn.t0_ms, turn.t1_ms, turn.speaker_id])).collect();
        if answers.send(Ok(json!({ "turns": turns }))).is_err() || last {
            break;
        }
    }
    Ok(())
}
