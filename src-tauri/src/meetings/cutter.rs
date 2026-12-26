//! Un enregistrement se découpe piste par piste : le micro d’un côté, le son du système de l’autre. Deux personnes qui
//! parlent en même temps, l’une dans la pièce et l’autre dans la visio, gardent ainsi chacune leur texte.
//!
//! Les morceaux des deux pistes sortent dans l’ordre où ils commencent : un morceau attend que l’autre piste n’ait plus
//! rien de plus ancien à rendre. Les numéros des passages suivent donc le temps, comme avec une seule piste.

use tokio::sync::oneshot;

use super::alfred::Item;
use super::chunker::{Chunk, Chunker, Cutting};

/// Une coupe demandée : l’instant (échantillons), et qui prévenir quand ce qui précède est transcrit.
struct Cut {
    at: u64,
    done: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
pub struct Cutter {
    /// Micro, puis son du système : l’ordre des pistes de `tracks.wav`.
    tracks: [Chunker; 2],
    /// Morceaux finis, en attente de l’autre piste.
    held: Vec<Chunk>,
    cuts: Vec<Cut>,
    received: u64,
}

impl Cutter {
    /// Les deux pistes découpées ainsi.
    pub fn cutting(cutting: Cutting) -> Self {
        Self { tracks: [Chunker::cutting(cutting), Chunker::cutting(cutting)], ..Self::default() }
    }

    /// Coupe les deux pistes dès qu’elles ont reçu `at` échantillons ; `done` est prévenu après leur transcription.
    pub fn cut_at(&mut self, at: u64, done: Option<oneshot::Sender<()>>) {
        self.cuts.push(Cut { at, done });
    }

    /// Une coupe attend du son : l’enregistreur ne le retient pas.
    pub fn waiting(&self) -> bool {
        !self.cuts.is_empty()
    }

    /// Ajoute autant de micro que de son du système ; rend ce qui est prêt, dans l’ordre du temps.
    pub fn push(&mut self, mic: &[f32], system: &[f32]) -> Vec<Item> {
        self.received += mic.len() as u64;
        for (track, samples) in [mic, system].into_iter().enumerate() {
            let chunks = self.tracks[track].push(samples);
            self.hold(track, chunks);
        }
        let (due, later) = std::mem::take(&mut self.cuts).into_iter().partition(|cut| cut.at <= self.received);
        self.cuts = later;
        self.cut(due)
    }

    /// Fin du son : tout ce qui reste.
    pub fn finish(&mut self) -> Vec<Item> {
        for track in 0..self.tracks.len() {
            let last = self.tracks[track].finish();
            self.hold(track, last);
        }
        let mut out = self.release(u64::MAX);
        out.extend(std::mem::take(&mut self.cuts).into_iter().filter_map(|cut| cut.done).map(Item::Mark));
        out
    }

    fn cut(&mut self, due: Vec<Cut>) -> Vec<Item> {
        if !due.is_empty() {
            for track in 0..self.tracks.len() {
                let running = self.tracks[track].flush();
                self.hold(track, running);
            }
        }
        let oldest = self.tracks.iter().map(Chunker::open_since).min().unwrap_or(0);
        let mut out = self.release(oldest);
        out.extend(due.into_iter().filter_map(|cut| cut.done).map(Item::Mark));
        out
    }

    fn hold(&mut self, track: usize, chunks: impl IntoIterator<Item = Chunk>) {
        self.held.extend(chunks.into_iter().map(|chunk| Chunk { track: Some(track), ..chunk }));
    }

    /// Les morceaux qui commencent au plus tard à `until`.
    fn release(&mut self, until: u64) -> Vec<Item> {
        self.held.sort_by_key(|chunk| (chunk.start, chunk.track));
        let ready = self.held.partition_point(|chunk| chunk.start <= until);
        self.held.drain(..ready).map(Item::Audio).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize).map(|i| 0.2 * (i as f32 * 0.07).sin()).collect()
    }

    fn silence(seconds: f32) -> Vec<f32> {
        vec![0.0; (seconds * 16_000.0) as usize]
    }

    fn describe(items: Vec<Item>) -> Vec<(usize, u64)> {
        items
            .into_iter()
            .filter_map(|item| match item {
                Item::Audio(chunk) => Some((chunk.track.unwrap(), chunk.start)),
                _ => None,
            })
            .collect()
    }

    /// Une longue phrase dans la visio, une réponse courte au micro pendant ce temps : les deux sortent, dans l’ordre.
    #[test]
    fn a_reply_over_a_long_sentence_keeps_its_own_passage_in_time_order() {
        let mut cutter = Cutter::default();
        let system = [tone(12.0), silence(3.0), tone(5.0), silence(3.0)].concat();
        let mic = [silence(6.0), tone(1.0), silence(9.0), silence(7.0)].concat();
        let mut out = Vec::new();
        for (mic, system) in mic.chunks(1_600).zip(system.chunks(1_600)) {
            out.extend(cutter.push(mic, system));
        }
        out.extend(cutter.finish());
        let out = describe(out);
        assert_eq!(out.iter().filter(|(track, _)| *track == 0).count(), 1, "la réponse au micro : {out:?}");
        assert_eq!(out.iter().filter(|(track, _)| *track == 1).count(), 2, "les phrases de la visio : {out:?}");
        assert!(out.windows(2).all(|pair| pair[0].1 <= pair[1].1), "dans l’ordre du temps : {out:?}");
    }

    #[test]
    fn a_requested_cut_waits_for_its_instant_then_marks_both_tracks() {
        let mut cutter = Cutter::default();
        let (done, mut told) = oneshot::channel();
        assert!(cutter.push(&tone(1.0), &tone(1.0)).is_empty());
        cutter.cut_at(24_000, Some(done));
        assert!(cutter.push(&tone(0.4), &tone(0.4)).is_empty(), "l’instant n’est pas encore arrivé");
        let mut out = cutter.push(&tone(0.1), &tone(0.1));
        let Some(Item::Mark(mark)) = out.pop() else { panic!("la marque vient en dernier") };
        mark.send(()).unwrap();
        assert!(told.try_recv().is_ok());
        assert_eq!(describe(out), [(0, 0), (1, 0)]);
    }
}
