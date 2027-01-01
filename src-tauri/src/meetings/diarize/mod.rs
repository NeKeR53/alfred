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

mod diarization;
mod fetching;
mod following;
mod frames;
mod local;
mod models;
mod process;
mod replies;
mod separation;
mod source;
mod window_answers;
mod worker;

pub use diarization::{Diarization, Diarizer, Turn};
pub use fetching::{download, ensure_after_startup, handle, model_status};
pub use process::{installed, print, release};
pub use following::Live;
pub(super) use frames::WINDOW_SAMPLES;
pub use frames::FRAME_SAMPLES;
pub use local::Local;
#[cfg(test)]
pub(crate) use local::diarize_with_hub_models;
pub use models::{EMBEDDING, SEGMENTATION, WORKER_FLAG};
pub use separation::{journal, track_levels};
pub use source::{MIC, SYSTEM};
pub use worker::worker_main;

#[cfg(test)]
use crate::ai::api::ModelSpec;
#[cfg(test)]
use crate::kernel::error::AppResult;
#[cfg(test)]
use crate::meetings::adapters::voice_models::{Models, Voiced};
#[cfg(test)]
use cluster::Local as LocalSpeaker;
#[cfg(test)]
use process::engine;
#[cfg(test)]
use frames::{SPAN, STEP, WINDOW};
#[cfg(test)]
use models::Engine;
#[cfg(test)]
use replies::{locals_of, ranges};
#[cfg(test)]
use separation::{all_windows, assemble, assign_sources, classify_sources, separate, tracks_of, SOURCES};
#[cfg(test)]
use serde_json::{json, Value};
#[cfg(test)]
use source::Source;
#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use worker::{load, load_voices};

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
        assert!(same.iter().all(|same| *same >= crate::meetings::api::VOICE_MATCH) && other < crate::meetings::known_voices::EXPECTED_VOICE_MATCH);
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
