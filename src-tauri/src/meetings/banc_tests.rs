//! Banc de mesure d’AP-173, sans modèle : sur les mesures du banc des voix (`diarize/banc.rs`), l’attribution d’avant et
//! celle d’aujourd’hui (passages sans parole écartés, personnes seules). Mêmes variables que lui.

use std::path::PathBuf;

use serde_json::Value;

use super::diarize::cluster::Source;
use super::diarize::{Diarization, Turn};
use super::separating::keep_people;
use super::speakers::{apply_diarization, Names};
use super::{adapters::store, chunker};
use crate::kernel::state::AppState;

fn floats(value: &Value) -> Vec<f32> {
    value.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|v| v as f32).collect()
}

fn shown(state: &AppState, id: &str) -> (Vec<String>, Vec<(i64, Option<i64>, String)>) {
    let db = state.app_db.lock().unwrap();
    let speakers = store::speakers(&db, id)
        .unwrap()
        .iter()
        .filter(|s| s["speaker"].as_i64() != Some(-1))
        .map(|s| format!("{} {:.1} s", s["name"].as_str().unwrap_or("?"), s["speechMs"].as_f64().unwrap_or(0.0) / 1000.0))
        .collect();
    let segments = store::segments(&db, id).unwrap();
    let rows = segments.iter().map(|s| (s["idx"].as_i64().unwrap(), s["speaker"].as_i64(), s["text"].as_str().unwrap_or_default().to_string())).collect();
    (speakers, rows)
}

#[test]
#[ignore = "mesure : sur les sorties du banc des voix"]
fn banc_des_personnes() {
    let root = PathBuf::from(std::env::var("ALFRED_BANC").expect("ALFRED_BANC"));
    let out = PathBuf::from(std::env::var("ALFRED_BANC_OUT").expect("ALFRED_BANC_OUT"));
    let copy = root.join("reunions.sqlite");
    let ids: Vec<String> = {
        let db = rusqlite::Connection::open(&copy).unwrap();
        let mut statement = db.prepare("select id from meetings order by id").unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    for id in ids {
        let bench: Value = serde_json::from_str(&std::fs::read_to_string(out.join(format!("{id}.json"))).unwrap()).unwrap();
        let turns: Vec<Turn> = bench["turns"].as_array().unwrap().iter().map(|t| Turn { start: t[0].as_f64().unwrap(), end: t[1].as_f64().unwrap(), speaker: t[2].as_u64().unwrap() as usize }).collect();
        let diarization = Diarization {
            turns,
            embeddings: bench["embeddings"].as_array().unwrap().iter().map(floats).collect(),
            sources: bench["sources"].as_array().unwrap().iter().map(|s| match s.as_str() { Some("micro") => Source::Mic, Some("son du système") => Source::System, _ => Source::Unknown }).collect(),
        };
        let chunks = bench["chunks"].as_array().unwrap();
        let data = tempfile::tempdir().unwrap();
        let state = AppState::new(data.path()).unwrap();
        for after in [false, true] {
            {
                let db = state.app_db.lock().unwrap();
                drop(store::segments(&db, &id));
                db.execute("ATTACH ?1 AS copie", [copy.to_string_lossy()]).unwrap();
                for table in ["meetings", "meeting_segments", "meeting_speakers", "meeting_voices"] {
                    let columns: Vec<String> = {
                        let mut statement = db.prepare(&format!("SELECT name FROM pragma_table_info('{table}', 'copie')")).unwrap();
                        let rows = statement.query_map([], |row| row.get(0)).unwrap();
                        rows.map(Result::unwrap).collect()
                    };
                    let columns = columns.join(", ");
                    let only = match table {
                        "meeting_voices" => String::new(),
                        "meetings" => format!(" WHERE id = '{id}'"),
                        _ => format!(" WHERE meeting = '{id}'"),
                    };
                    db.execute_batch(&format!("DELETE FROM {table}{only}; INSERT INTO {table} ({columns}) SELECT {columns} FROM copie.{table}{only}")).unwrap();
                }
                db.execute("DELETE FROM meeting_speakers WHERE speaker >= 0", []).unwrap();
                db.execute("UPDATE meeting_segments SET speaker = NULL WHERE speaker >= 0", []).unwrap();
                db.execute_batch("DETACH copie").unwrap();
                if after {
                    for chunk in chunks {
                        let idx = chunk["idx"].as_i64().unwrap();
                        let text: String = db.query_row("select text from meeting_segments where meeting = ?1 and idx = ?2", rusqlite::params![id, idx], |row| row.get(0)).unwrap();
                        let ps: Vec<f64> = chunk["tokens"].as_array().unwrap().iter().filter_map(|t| t[1].as_f64()).collect();
                        let sure = (!ps.is_empty()).then(|| (ps.iter().sum::<f64>() / ps.len() as f64) as f32);
                        if chunker::is_noise(&text, "fr", sure) {
                            eprintln!("  retiré [{idx}] ({sure:?}) {text}");
                            db.execute("DELETE FROM meeting_segments WHERE meeting = ?1 AND idx = ?2", rusqlite::params![id, idx]).unwrap();
                        }
                    }
                }
            }
            apply_diarization(&state, &id, &diarization, Names::Fresh, true).unwrap();
            if after {
                let print = |_: Option<usize>, start: u64, end: u64| {
                    chunks.iter().find(|c| c["start"].as_u64() == Some(start) && c["end"].as_u64() == Some(end)).map_or_else(Vec::new, |c| floats(&c["print"]))
                };
                keep_people(&state, &id, Some(&print)).unwrap();
            }
            let (speakers, rows) = shown(&state, &id);
            eprintln!("== {id} {} : {} personnes [{}]", if after { "après" } else { "avant" }, speakers.len(), speakers.join(", "));
            for (idx, speaker, text) in rows {
                eprintln!("  {idx:3} {speaker:?} {}", text.chars().take(40).collect::<String>());
            }
        }
    }
}
