//! Ce que dit la réponse du processus sur une fenêtre : les plages où chacun parle, et les locuteurs qu’on en lit.

use serde_json::Value;

use super::cluster::Local as LocalSpeaker;
use super::source::Source;

/// Plages `[début, fin)` des images actives.
pub(super) fn ranges(active: &[bool]) -> Vec<[usize; 2]> {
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

pub(super) fn locals_of(reply: &Value) -> Vec<LocalSpeaker> {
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
