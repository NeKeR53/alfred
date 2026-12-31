//! Qui calcule pour les réunions : le modèle local, ou un service (celui de l’utilisateur, ou le service IA d’Alfred),
//! selon le choix de Réglages (`ai_providers::resolve`). Le reste des réunions ne connaît que les traits
//! [`Transcriber`] et [`Diarizer`].
//!
//! En distant, la transcription envoie chaque morceau (5 à 25 s) au service (`POST {base}/audio/transcriptions`). La
//! séparation des voix envoie le son par parties de 10 minutes (les services limitent la taille d’un envoi, 25 Mo chez
//! OpenAI) : un même locuteur reçoit alors un numéro par partie, faute d’empreinte de voix pour les relier.

use std::path::Path;
use std::sync::Arc;

use crate::ai::api::{wav_bytes, Capability, Engines, Inference, Provider, RemoteProvider};

/// Le module qui porte les réunions : son choix de modèle (Réglages → Modèles d’IA, Par module) passe en premier.
pub const MODULE: &str = "reunions";
use super::diarize::cluster::{self, Source};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::voice::api::{BoxFuture, Transcriber, VoiceError};

/// Un tour de parole : de `start` à `end` (secondes), par le locuteur `speaker` (numéro propre à la réunion).
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub speaker: usize,
}

/// Le résultat d’une diarisation : les tours, et l’empreinte de voix moyenne de chaque locuteur (vide quand le service
/// n’en donne pas : la voix ne pourra alors pas être reconnue d’une réunion à l’autre).
#[derive(Clone, Debug, Default)]
pub struct Diarization {
    pub turns: Vec<Turn>,
    pub embeddings: Vec<Vec<f32>>,
    /// Piste de chaque locuteur (voir [`Source`]) ; vide quand le séparateur ne lit que le son entier.
    pub sources: Vec<Source>,
}

impl Diarization {
    /// Un locuteur peut-il parler sur cette piste ? Une voix de la visio ne parle jamais dans la piste du micro, et
    /// l’inverse. Piste ou source inconnue : oui.
    fn speaks_on(&self, speaker: usize, track: Option<usize>) -> bool {
        let source = self.sources.get(speaker).copied().unwrap_or_default();
        track.is_none_or(|track| !source.conflicts(Source::of_track(track)))
    }

    /// Les tours de parole d’une piste.
    pub fn turns_on(&self, track: Option<usize>) -> Vec<Turn> {
        self.turns.iter().filter(|turn| self.speaks_on(turn.speaker, track)).cloned().collect()
    }

    /// Le locuteur d’un passage de cette piste (secondes) : celui des tours, ou la seule voix de la piste quand la
    /// séparation n’a pas vu un mot trop court.
    pub fn speaker_of(&self, turns: &[Turn], track: Option<usize>, start: f64, end: f64) -> Option<usize> {
        cluster::speaker_of(turns, start, end).or_else(|| {
            let source = Source::of_track(track?);
            let mut voices = (0..self.sources.len()).filter(|&s| self.sources[s] == source && self.turns.iter().any(|turn| turn.speaker == s));
            voices.next().filter(|_| voices.next().is_none())
        })
    }
}

/// Qui sépare les locuteurs d’un WAV 16 kHz mono. `participants` : le nombre de personnes, s’il est connu (un
/// service distant l’ignore).
pub trait Diarizer: Send + Sync {
    fn diarize<'a>(&'a self, wav: &'a Path, participants: Option<usize>, progress: &'a (dyn Fn(f32) + Send + Sync)) -> BoxFuture<'a, AppResult<Diarization>>;
}

/// Le transcripteur des réunions : `local` (le processus de dictée avec le modèle choisi pour les réunions) ou le
/// service réglé pour la transcription.
pub async fn transcriber(
    state: &Arc<AppState>,
    language: &str,
    local: impl FnOnce() -> AppResult<Arc<dyn Transcriber>>,
) -> AppResult<(Arc<dyn Transcriber>, String)> {
    // Le choix fait pour le module Réunions, sinon celui de la fonctionnalité. Rien d’utilisable : cet ordinateur,
    // dont le transcripteur dit quel modèle manque.
    let provider = state.port::<dyn Engines>().resolve_for_module(state, Capability::Transcription, MODULE).await.unwrap_or(Provider::Local);
    match provider {
        Provider::Local => Ok((local()?, "local".into())),
        provider => {
            let remote = provider.remote().cloned().expect("fournisseur distant");
            let label = format!("{} ({})", remote.model, remote.host());
            Ok((Arc::new(RemoteTranscriber { inference: state.port(), remote, language: language.to_string() }), label))
        }
    }
}

/// Le séparateur de locuteurs réglé.
pub async fn diarizer(state: &Arc<AppState>, language: &str) -> AppResult<Arc<dyn Diarizer>> {
    Ok(match state.port::<dyn Engines>().resolve(state, Capability::Diarization).await? {
        Provider::Local => Arc::new(super::diarize::Local::new(state.clone())),
        provider => Arc::new(RemoteDiarizer { inference: state.port(), remote: provider.remote().cloned().expect("fournisseur distant"), language: language.to_string() }),
    })
}

struct RemoteTranscriber {
    inference: Arc<dyn Inference>,
    remote: RemoteProvider,
    language: String,
}

impl Transcriber for RemoteTranscriber {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        Box::pin(async move {
            let wav = wav_bytes(&samples, 16_000);
            let language = (self.language != "auto").then_some(self.language.as_str());
            self.inference.transcribe(&self.remote, wav, language)
                .await
                .map(|transcript| transcript.text)
                .map_err(|error| VoiceError::Transcription(error.message))
        })
    }
}

/// Son envoyé par demande au service de séparation des voix : 10 minutes (19 Mo en WAV 16 kHz).
const REMOTE_PART: u64 = 16_000 * 600;

struct RemoteDiarizer {
    inference: Arc<dyn Inference>,
    remote: RemoteProvider,
    language: String,
}

impl Diarizer for RemoteDiarizer {
    fn diarize<'a>(&'a self, wav: &'a Path, _participants: Option<usize>, progress: &'a (dyn Fn(f32) + Send + Sync)) -> BoxFuture<'a, AppResult<Diarization>> {
        Box::pin(async move {
            let total = super::audio_file::samples(wav);
            let language = (self.language != "auto").then_some(self.language.as_str());
            let mut names: Vec<String> = Vec::new();
            let mut turns = Vec::new();
            let mut start = 0;
            let mut part = 0;
            while start < total {
                let end = (start + REMOTE_PART).min(total);
                let path = wav.to_path_buf();
                let samples = crate::kernel::blocking::run(move || super::audio_file::read_range(&path, start, end).map_err(super::unreadable_sound)).map_err(crate::kernel::error::AppError::new)?;
                let offset = start as f64 / 16_000.0;
                for segment in self.inference.diarize(&self.remote, wav_bytes(&samples, 16_000), language).await? {
                    let name = format!("{part}:{}", segment.speaker.unwrap_or_default());
                    let speaker = names.iter().position(|n| *n == name).unwrap_or_else(|| {
                        names.push(name);
                        names.len() - 1
                    });
                    turns.push(Turn { start: offset + segment.start, end: offset + segment.end, speaker });
                }
                progress(end as f32 / total as f32);
                start = end;
                part += 1;
            }
            Ok(Diarization { turns, ..Default::default() })
        })
    }
}
