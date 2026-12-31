//! Ce qu’une demande au processus calcule : les fenêtres de la séparation d’avant et leurs voix, ou une empreinte.

use super::*;

impl Voiced {
    pub(super) fn answer(&self, args: &Value) -> AppResult<Value> {
        if args["ranges"].is_array() {
            return Ok(json!({ "embedding": self.print.embed(&listen::ranges_of(args)?).map_err(model_error)? }));
        }
        self.listeners.listen(args)
    }
}

/// Classes de la segmentation : qui parle dans chacune.
pub(super) const POWERSET: [&[usize]; 7] = [&[], &[0], &[1], &[2], &[0, 1], &[0, 2], &[1, 2]];

impl Models {
    /// `{"wav", "from", "to", "channel"}` : les fenêtres qui commencent entre `from` et `to` (secondes). Sans
    /// `channel`, `wav` est un son mono ; avec, `wav` sont les pistes d’un enregistrement (`tracks.wav`) et `channel` la
    /// piste lue ([`MIC`] ou [`SYSTEM`]).
    pub(super) fn answer(&self, args: &Value) -> AppResult<Value> {
        if args["ranges"].is_array() {
            return Ok(json!({ "embedding": self.print.embed(&listen::ranges_of(args)?).map_err(model_error)? }));
        }
        let wav = PathBuf::from(args["wav"].as_str().ok_or_else(|| AppError::new("wav manquant"))?);
        let (from, to) = (args["from"].as_f64().unwrap_or(0.0), args["to"].as_f64().unwrap_or(0.0));
        let channel = args["channel"].as_u64().map(|c| c as usize);
        let mut starts = Vec::new();
        let mut start = (from / STEP).ceil() * STEP;
        while start < to {
            starts.push(start);
            start += STEP;
        }
        let windows: Vec<Vec<f32>> = starts
            .iter()
            .map(|s| {
                let first = (s * 16_000.0) as u64;
                let last = first + WINDOW_SAMPLES as u64;
                let mut samples = match channel {
                    Some(channel) => super::audio_file::read_channel(&wav, channel, first, last),
                    None => super::audio_file::read_range(&wav, first, last),
                }
                .map_err(|error| model_error(crate::meetings::unreadable_sound(error)))?;
                samples.resize(WINDOW_SAMPLES, 0.0);
                Ok(samples)
            })
            .collect::<AppResult<_>>()?;
        if windows.is_empty() {
            return Ok(json!({ "windows": [] }));
        }
        let classes = self.segment(&windows).map_err(model_error)?;
        let mut out = Vec::new();
        for ((start, samples), classes) in starts.iter().zip(&windows).zip(&classes) {
            let mut locals = Vec::new();
            for k in 0..3 {
                let active: Vec<bool> = classes.iter().map(|c| POWERSET[*c].contains(&k)).collect();
                if !active.iter().any(|a| *a) {
                    continue;
                }
                let alone: Vec<usize> = classes.iter().enumerate().filter(|(_, c)| POWERSET[**c] == [k]).map(|(i, _)| i).collect();
                let exclusive = alone.len() as f32 * FRAME_SAMPLES as f32 / 16_000.0;
                let embedding = if exclusive >= MIN_EXCLUSIVE {
                    let mut voice = Vec::with_capacity(alone.len() * FRAME_SAMPLES);
                    for i in alone {
                        let from = (i * FRAME_SAMPLES + 360).min(WINDOW_SAMPLES);
                        voice.extend_from_slice(&samples[from..(from + FRAME_SAMPLES).min(WINDOW_SAMPLES)]);
                    }
                    Some(self.print.embed(&voice).map_err(model_error)?)
                } else {
                    None
                };
                locals.push(json!({ "ranges": ranges(&active), "exclusive": exclusive, "embedding": embedding }));
            }
            out.push(json!({ "start": start, "frames": classes.len(), "locals": locals }));
        }
        Ok(json!({ "windows": out }))
    }
}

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
