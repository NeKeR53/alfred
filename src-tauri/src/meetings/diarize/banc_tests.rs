//! Banc de mesure d’AP-173 : rejoue sur des COPIES d’enregistrements la transcription (passage par passage, avec la
//! probabilité des mots), l’empreinte de chaque passage et la séparation des voix, et écrit le tout en JSON.
//! `ALFRED_BANC=<dossier avec meetings/ et reunions.sqlite> ALFRED_BANC_OUT=<dossier> [ALFRED_BANC_IDS=a,b]
//! cargo test --lib banc_des_voix -- --ignored --nocapture`. Rien ne sort du Mac, rien n’entre dans le dépôt.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{json, Value};

use super::listen::{Voices, VOICES};
use super::{load_voices, Voiced, EMBEDDING};
use crate::ai::model_files::ModelSpec;

/// Un seul environnement ONNX par processus : les modèles se partagent. L’essai n’a qu’un fil.
struct Shared(Rc<Voiced>);

// SAFETY : créé et lu par le seul fil de l’essai.
unsafe impl Send for Shared {}

impl Shared {
    fn answer(&self, args: &Value) -> crate::kernel::error::AppResult<Value> {
        self.0.answer(args)
    }
}

#[test]
#[ignore = "mesure : modèles locaux et copies d’enregistrements"]
fn banc_des_voix() {
    let root = PathBuf::from(std::env::var("ALFRED_BANC").expect("ALFRED_BANC"));
    let out = PathBuf::from(std::env::var("ALFRED_BANC_OUT").expect("ALFRED_BANC_OUT"));
    let db = rusqlite::Connection::open(root.join("reunions.sqlite")).unwrap();
    let ids: Vec<(String, String)> = match std::env::var("ALFRED_BANC_IDS") {
        Ok(ids) => ids.split(',').map(|id| (id.to_string(), "fr".into())).collect(),
        Err(_) => {
            let mut statement = db.prepare("select id, language from meetings order by id").unwrap();
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
            rows.map(Result::unwrap).collect()
        }
    };
    let cache = crate::ai::model_files::hub_cache();
    let installed = |spec: &ModelSpec| spec.installed_in(Path::new("/nonexistent"), &cache).expect("modèle dans le cache").dir;
    let voices_models = Rc::new(load_voices(&installed(&VOICES), &installed(&EMBEDDING)).unwrap());
    let speech = crate::voice::dictation_models::find("parakeet-ultra").and_then(|level| level.path()).expect("Parakeet Ultra dans le cache");
    let model = transcribe_cpp::Model::load(&speech).unwrap();
    let mut session = model.session_with(&Default::default()).unwrap();
    for (id, language) in ids {
        let started = std::time::Instant::now();
        let folder = root.join("meetings").join(&id);
        let tracks = folder.join("tracks.wav");
        let spans: Vec<(i64, u64, u64, Option<usize>)> = {
            let mut statement = db.prepare("select idx, start_ms, end_ms, track, speaker from meeting_segments where meeting = ?1 order by idx").unwrap();
            let rows = statement
                .query_map([&id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u64>(1)?, row.get::<_, u64>(2)?, row.get::<_, Option<usize>>(3)?, row.get::<_, Option<i64>>(4)?)))
                .unwrap();
            // La voix d’Alfred n’est pas dans le son.
            rows.map(Result::unwrap).filter(|row| row.4 != Some(-1)).map(|row| (row.0, row.1, row.2, row.3)).collect()
        };
        let read = |track: Option<usize>, from: u64, to: u64| match track {
            Some(channel) => crate::meetings::audio_file::read_channel(&tracks, channel, from, to).unwrap(),
            None => crate::meetings::audio_file::read_range(&folder.join("audio.wav"), from, to).unwrap(),
        };
        let mut chunks = Vec::new();
        for (idx, start_ms, end_ms, track) in spans {
            let samples = read(track, start_ms * 16, end_ms * 16);
            let level = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt();
            let padded = crate::voice::audio::pad_short(&samples);
            let options = transcribe_cpp::RunOptions { language: (language != "auto").then(|| language.clone()), ..Default::default() };
            let said = session.run(&padded, &options).unwrap();
            let tokens: Vec<Value> = said.tokens.iter().map(|t| json!([t.text, (t.p * 1000.0).round() / 1000.0])).collect();
            let print = (end_ms - start_ms >= 500).then(|| {
                let mono = folder.join("audio.wav");
                let reply = voices_models.answer(&json!({ "wav": if track.is_some() { &tracks } else { &mono }, "channel": track, "ranges": [[start_ms * 16, end_ms * 16]] })).unwrap();
                reply["embedding"].clone()
            });
            chunks.push(json!({ "idx": idx, "start": start_ms, "end": end_ms, "track": track, "text": said.text, "language": said.language, "level": level, "tokens": tokens, "print": print }));
        }
        let asked = Shared(voices_models.clone());
        let mut voices = Voices::new(Box::new(move |args| asked.answer(args)), folder.join("audio.wav"));
        voices.advance(true, &|_| {}).unwrap();
        let found = voices.diarization().unwrap();
        eprintln!("=== {id} : {:.0} s\n{}", started.elapsed().as_secs_f64(), voices.describe());
        let turns: Vec<Value> = found.turns.iter().map(|t| json!([t.start, t.end, t.speaker])).collect();
        let sources: Vec<&str> = found.sources.iter().map(|s| s.label()).collect();
        std::fs::write(out.join(format!("{id}.json")), json!({ "chunks": chunks, "turns": turns, "embeddings": found.embeddings, "sources": sources }).to_string()).unwrap();
    }
}
