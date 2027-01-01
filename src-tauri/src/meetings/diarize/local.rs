//! La séparation des voix sur cet ordinateur.

use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(test)]
use serde_json::json;
use serde_json::Value;

use super::diarization::{Diarization, Diarizer};
use super::process::{call, engine_of, listen_with};
use super::frames::{FRAME_SAMPLES, STEP, WINDOW};
use super::listen::whole;
use super::models::{missing_model, Engine};
use super::separation::{all_windows, assign_sources, journal_separation, separate, track_levels, tracks_of};
#[cfg(test)]
use super::frames::SPAN;
#[cfg(test)]
use super::models::{EMBEDDING, SEGMENTATION};
#[cfg(test)]
use super::replies::locals_of;
#[cfg(test)]
use super::separation::assemble;
#[cfg(test)]
use super::worker::load;
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::meetings::adapters::audio_file;
use crate::voice::api::BoxFuture;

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
            let duration = audio_file::samples(wav) as f64 / 16_000.0;
            let upper = (duration - WINDOW).max(0.0) + STEP;
            let state = self.state.clone();
            let mut ask = |args: &Value| crate::kernel::blocking::run(|| call(&state, Engine::Windows, args));
            let stereo = audio_file::track_samples(&tracks_of(wav)) > 0;
            let (mut locals, tracks) = all_windows(&mut ask, wav, stereo, upper, duration, progress)?;
            let (wav, dir) = (wav.to_path_buf(), wav.parent().map(Path::to_path_buf).unwrap_or_default());
            Ok(crate::kernel::blocking::run(move || {
                let energies = audio_file::read_energies(&tracks_of(&wav), 0, FRAME_SAMPLES).unwrap_or_default();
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
            let duration = audio_file::samples(wav) as f64 / 16_000.0;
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
