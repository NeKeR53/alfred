//! Le moteur de la dictée : transcribe.cpp (crate `transcribe-cpp`).

use std::path::Path;

use transcribe_cpp::{init_backends_with, Backend, BackendMask, CancelToken, Error, Feature, Model, RunOptions, Session, SessionOptions, Transcript};

/// Arrête le calcul en cours, depuis un autre fil.
#[derive(Clone)]
pub struct Cancel(CancelToken);

impl Cancel {
    pub fn new() -> Self {
        Self(CancelToken::new())
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }
}

/// Ce que le modèle a entendu.
pub struct Heard {
    pub text: String,
    /// La probabilité de chaque morceau de texte.
    pub probabilities: Vec<f32>,
    /// Début et fin en millisecondes, et le mot.
    pub words: Vec<(i64, i64, String)>,
}

pub enum Outcome {
    Whole(Heard),
    /// Coupé par la limite du modèle ou une répétition : ce qui a été dit avant.
    Cut(Heard),
    Failed(String),
}

fn heard(transcript: Transcript) -> Heard {
    Heard {
        text: transcript.text,
        probabilities: transcript.tokens.iter().map(|token| token.p).collect(),
        words: transcript.words.into_iter().map(|word| (word.t0_ms, word.t1_ms, word.text)).collect(),
    }
}

/// Charge les moteurs : tous, ou le processeur seul (aucun pilote graphique n'est alors touché).
pub fn init(cpu_only: bool) -> Result<(), String> {
    let mask = if cpu_only { BackendMask::for_backend(Backend::Cpu) } else { BackendMask::ALL };
    init_backends_with(None::<&Path>, mask).map_err(|error| error.to_string())
}

#[cfg(test)]
pub fn processor_available() -> bool {
    transcribe_cpp::backend_available(Backend::Cpu)
}

/// Un modèle chargé et sa session.
pub struct Engine {
    model: Model,
    session: Session,
}

impl Engine {
    pub fn load(path: &Path, threads: i32) -> Result<Self, String> {
        let model = Model::load(path).map_err(|error| error.to_string())?;
        let session = model.session_with(&SessionOptions { n_threads: threads, ..Default::default() }).map_err(|error| error.to_string())?;
        Ok(Self { model, session })
    }

    pub fn languages(&self) -> Vec<String> {
        self.model.capabilities().map(|capabilities| capabilities.languages).unwrap_or_default()
    }

    pub fn architecture(&self) -> String {
        self.model.arch().to_string()
    }

    pub fn takes_vocabulary(&self) -> bool {
        self.model.supports(Feature::Vocabulary)
    }

    /// Le moteur qui calcule (`MTL0`, `Vulkan0`, `CPU`…).
    pub fn backend(&self) -> String {
        self.model.backend()
    }

    pub fn run(&mut self, samples: &[f32], language: Option<String>, vocabulary: Vec<String>, cancel: &Cancel) -> Outcome {
        self.session.set_cancel_token(&cancel.0);
        let options = RunOptions { language, vocabulary, ..Default::default() };
        match self.session.run(samples, &options) {
            Ok(transcript) => Outcome::Whole(heard(transcript)),
            Err(Error::OutputTruncated { partial: Some(partial), .. } | Error::OutputRepetition { partial: Some(partial), .. }) => Outcome::Cut(heard(*partial)),
            Err(error) => Outcome::Failed(error.to_string()),
        }
    }
}
