//! Le processus de dictée : l'exécutable d'Alfred relancé avec [`WORKER_FLAG`], qui garde le modèle chargé et
//! transcrit avec transcribe.cpp (crate `transcribe-cpp`). Une panne du pilote graphique ou du moteur ne fait tomber
//! que lui, et l'arrêter rend toute sa mémoire.
//!
//! Entrée : une ligne JSON ([`Request`]) ; `run` est suivie de `samples` nombres f32 petit-boutistes (16 kHz mono).
//! Sortie : une ligne JSON ([`Reply`]) par réponse. Le journal du moteur va sur stderr. La fin de l'entrée (Alfred
//! arrêté, même brutalement) termine le processus.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::sync::{mpsc, Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use transcribe_cpp::{
    init_backends_with, Backend, BackendMask, CancelToken, Error, Feature, Model, RunOptions, SessionOptions,
};

use crate::voice::stt::Word;

/// Premier argument qui fait de l'exécutable le processus de dictée ; suivent le modèle, puis `gpu` ou `cpu`.
pub const WORKER_FLAG: &str = "--transcribe-worker";
/// Une heure de son : au-delà, l'en-tête est tenu pour corrompu.
const MAX_SAMPLES: usize = 16_000 * 3600;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// `names` : les noms à savoir écrire (`names.rs`), si le modèle les accepte sans ralentir.
    Run {
        id: u64,
        language: String,
        samples: usize,
        #[serde(default)]
        names: Vec<String>,
    },
    /// La réponse n'intéresse plus personne : le calcul s'arrête dès que possible.
    Cancel { id: u64 },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    /// Modèle chargé, et le moteur qui calcule (`MTL0`, `Vulkan0`, `CPU`…).
    Ready { backend: String },
    /// Modèle illisible ou moteur indisponible : le processus se termine.
    Fatal { message: String },
    /// `sure` : la probabilité moyenne des mots (Parakeet seul : c’est sur lui qu’elle est mesurée, AP-173).
    Text {
        id: u64,
        text: String,
        #[serde(default)]
        sure: Option<f32>,
        #[serde(default)]
        words: Vec<Word>,
    },
    Failed { id: u64, message: String },
}

fn send(reply: &Reply) {
    let mut out = std::io::stdout().lock();
    let line = serde_json::to_string(reply).expect("réponse sérialisable");
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

/// Sort sans passer par les destructeurs globaux du moteur : un calcul peut encore être en cours.
fn quit() -> ! {
    #[cfg(unix)]
    // SAFETY : termine le processus, sans rien d'autre.
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}

/// Cœurs donnés au calcul sur le processeur : la moitié des cœurs logiques, entre 4 et 8.
fn threads() -> i32 {
    // Le banc d’essai limite la charge de la machine ; la version livrée ignore la variable.
    #[cfg(debug_assertions)]
    if let Some(threads) = std::env::var("ALFRED_BANC_FILS").ok().and_then(|n| n.parse().ok()) {
        return threads;
    }
    let logical = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
    (logical / 2).clamp(4, 8) as i32
}

/// Charge les moteurs : tous, ou le processeur seul (aucun pilote graphique n'est alors touché).
fn init(cpu_only: bool) -> Result<(), Error> {
    let mask = if cpu_only { BackendMask::for_backend(Backend::Cpu) } else { BackendMask::ALL };
    init_backends_with(None::<&std::path::Path>, mask)
}

/// Ce que l'audio en cours et les audios en attente ont d'annulé.
#[derive(Default)]
struct Cancels {
    running: Option<(u64, CancelToken)>,
    ids: HashSet<u64>,
}

/// Un audio à transcrire.
#[derive(Debug, PartialEq)]
struct Job {
    id: u64,
    language: String,
    names: Vec<String>,
    samples: Vec<f32>,
}

/// Le processus de dictée, jusqu'à la fin de son entrée. Rend le code de sortie.
pub fn main(args: Vec<std::ffi::OsString>) -> i32 {
    let Some(path) = args.first() else { return 2 };
    let cpu_only = args.get(1).is_some_and(|mode| mode == "cpu");
    let fatal = |error: Error| {
        send(&Reply::Fatal { message: error.to_string() });
        1
    };
    if let Err(error) = init(cpu_only) {
        return fatal(error);
    }
    let model = match Model::load(path) {
        Ok(model) => model,
        Err(error) => return fatal(error),
    };
    let mut session = match model.session_with(&SessionOptions { n_threads: threads(), ..Default::default() }) {
        Ok(session) => session,
        Err(error) => return fatal(error),
    };
    let languages = model.capabilities().map(|capabilities| capabilities.languages).unwrap_or_default();
    // Parakeet seul : mesuré, vocabulaire ou texte soufflé doublent presque le temps de Whisper ; Parakeet n'en perd pas.
    let parakeet = model.arch() == "parakeet";
    let takes_names = parakeet && model.supports(Feature::Vocabulary);
    send(&Reply::Ready { backend: model.backend() });

    let cancels = Arc::new(Mutex::new(Cancels::default()));
    let (queue, jobs) = mpsc::channel::<Job>();
    let seen = Arc::clone(&cancels);
    std::thread::spawn(move || {
        read_requests(BufReader::new(std::io::stdin()), &seen, &queue);
        // Alfred est parti : rien ne doit finir pour lui.
        quit();
    });
    for Job { id, language, names, samples } in jobs {
        let token = CancelToken::new();
        {
            let mut cancels = cancels.lock().unwrap_or_else(PoisonError::into_inner);
            if cancels.ids.remove(&id) {
                continue;
            }
            cancels.running = Some((id, token.clone()));
        }
        session.set_cancel_token(&token);
        let vocabulary = if takes_names { names } else { Vec::new() };
        let options = RunOptions { language: hint(&language, &languages), vocabulary, ..Default::default() };
        let result = session.run(&samples, &options);
        cancels.lock().unwrap_or_else(PoisonError::into_inner).running = None;
        match result {
            Ok(transcript) => {
                let sure = mean(transcript.tokens.iter().map(|token| token.p)).filter(|_| parakeet);
                send(&Reply::Text { id, text: transcript.text, sure, words: words(&transcript.words) })
            }
            // Coupé par la limite du modèle ou une répétition : ce qui est dit vaut mieux que rien.
            Err(Error::OutputTruncated { partial: Some(partial), .. } | Error::OutputRepetition { partial: Some(partial), .. }) => {
                send(&Reply::Text { id, text: partial.text, sure: None, words: words(&partial.words) })
            }
            Err(error) => send(&Reply::Failed { id, message: error.to_string() }),
        }
    }
    0
}

fn words(words: &[transcribe_cpp::Word]) -> Vec<Word> {
    words.iter().map(|word| Word(word.t0_ms.max(0) as u64, word.t1_ms.max(0) as u64, word.text.trim().to_string())).collect()
}

fn mean(values: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, count) = values.filter(|value| value.is_finite()).fold((0.0, 0u32), |(sum, count), value| (sum + value, count + 1));
    (count > 0).then(|| sum / count as f32)
}

/// La langue à indiquer au modèle : rien en détection automatique, ou s'il ne la connaît pas sous ce nom.
fn hint(language: &str, known: &[String]) -> Option<String> {
    (language != "auto" && known.iter().any(|code| code == language)).then(|| language.to_string())
}

/// Lit les demandes jusqu'à la fin de l'entrée ou une demande illisible.
fn read_requests(mut input: impl BufRead, cancels: &Mutex<Cancels>, queue: &mpsc::Sender<Job>) {
    let mut line = String::new();
    loop {
        line.clear();
        if !matches!(input.read_line(&mut line), Ok(read) if read > 0) {
            return;
        }
        match serde_json::from_str(&line) {
            Ok(Request::Run { id, language, samples, names }) if samples <= MAX_SAMPLES => {
                let mut bytes = vec![0u8; samples * 4];
                if input.read_exact(&mut bytes).is_err() {
                    return;
                }
                let samples = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                if queue.send(Job { id, language, names, samples }).is_err() {
                    return;
                }
            }
            Ok(Request::Cancel { id }) => {
                let mut cancels = cancels.lock().unwrap_or_else(PoisonError::into_inner);
                match &cancels.running {
                    Some((running, token)) if *running == id => token.cancel(),
                    _ => {
                        cancels.ids.insert(id);
                    }
                }
            }
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les moteurs se chargent avec l'application, DLL comprises sous Windows.
    #[test]
    fn the_engines_load_with_the_application() {
        init(true).unwrap();
        assert!(transcribe_cpp::backend_available(Backend::Cpu));
    }

    #[test]
    fn requests_carry_their_audio_and_cancels_are_kept() {
        let mut input = b"{\"op\":\"run\",\"id\":1,\"language\":\"fr\",\"samples\":2,\"names\":[\"Siobhan\"]}\n".to_vec();
        input.extend(0.5f32.to_le_bytes());
        input.extend((-1.0f32).to_le_bytes());
        input.extend(b"{\"op\":\"cancel\",\"id\":2}\n");
        let cancels = Mutex::new(Cancels::default());
        let (queue, jobs) = mpsc::channel();
        read_requests(&input[..], &cancels, &queue);
        drop(queue);
        assert_eq!(jobs.recv().unwrap(), Job { id: 1, language: "fr".into(), names: vec!["Siobhan".into()], samples: vec![0.5, -1.0] });
        assert!(jobs.recv().is_err());
        assert!(cancels.lock().unwrap().ids.contains(&2));
    }

    #[test]
    fn the_language_is_only_hinted_when_the_model_knows_it() {
        let known = ["fr".to_string(), "en".to_string()];
        assert_eq!(hint("fr", &known).as_deref(), Some("fr"));
        assert_eq!(hint("auto", &known), None);
        assert_eq!(hint("ja", &known), None);
    }
}
