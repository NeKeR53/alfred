//! Des locuteurs vus fenêtre par fenêtre aux locuteurs de la réunion : regroupement hiérarchique des empreintes de
//! voix (liaison moyenne, distance cosinus), puis vote image par image et tours de parole.

use crate::meetings::providers::{Diarization, Turn};

/// Un locuteur repéré par la segmentation dans une fenêtre de 10 s.
#[derive(Clone, Debug)]
pub struct Local {
    /// Début de la fenêtre, en secondes.
    pub window_start: f64,
    /// Images (pas de `FRAME_STEP`) où il parle.
    pub active: Vec<bool>,
    /// Secondes où il parle seul : la base de son empreinte.
    pub exclusive: f32,
    pub embedding: Option<Vec<f32>>,
}

/// Pas des images de pyannote segmentation-3.0 (270 échantillons à 16 kHz).
pub const FRAME_STEP: f64 = 270.0 / 16_000.0;
/// Milieu de la première image (champ réceptif de 991 échantillons).
pub const FRAME_CENTER: f64 = 991.0 / 2.0 / 16_000.0;

/// Deux groupes dont les voix ont une similarité cosinus moyenne au-dessus de `1 - threshold` sont le même locuteur.
/// Calibré sur des voix de synthèse et des enregistrements réels (voir les tests de `mod.rs`).
pub const DISTANCE_THRESHOLD: f32 = 0.55;
/// Un groupe qui parle moins longtemps (en secondes de parole seule) est rattaché au locuteur le plus proche.
pub const MIN_SPEECH: f32 = 4.0;

pub fn normalize(vector: &mut [f32]) {
    let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        vector.iter_mut().for_each(|v| *v /= norm);
    }
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut na, mut nb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

/// Regroupement hiérarchique en liaison moyenne (algorithme de la chaîne des plus proches voisins, O(n²)) ; coupe
/// l’arbre à `threshold`. Rend le groupe de chaque empreinte, numérotés à partir de 0.
pub fn agglomerate(embeddings: &[Vec<f32>], threshold: f32) -> Vec<usize> {
    let n = embeddings.len();
    if n <= 1 {
        return vec![0; n];
    }
    let mut dist = vec![0f32; n * n];
    for i in 0..n {
        for j in i + 1..n {
            let d = 1.0 - cosine(&embeddings[i], &embeddings[j]);
            dist[i * n + j] = d;
            dist[j * n + i] = d;
        }
    }
    let mut size = vec![1usize; n];
    let mut active = vec![true; n];
    let mut remaining = n;
    let mut merges: Vec<(usize, usize, f32)> = Vec::with_capacity(n - 1);
    let mut chain: Vec<usize> = Vec::new();
    while remaining > 1 {
        if chain.is_empty() {
            chain.push(active.iter().position(|a| *a).expect("un groupe actif"));
        }
        let a = *chain.last().expect("chaîne non vide");
        let previous = chain.len().checked_sub(2).map(|i| chain[i]);
        let mut best = previous.unwrap_or(usize::MAX);
        let mut best_distance = previous.map_or(f32::INFINITY, |p| dist[a * n + p]);
        for k in 0..n {
            if active[k] && k != a && dist[a * n + k] < best_distance {
                best = k;
                best_distance = dist[a * n + k];
            }
        }
        if Some(best) == previous {
            chain.pop();
            chain.pop();
            // `best` absorbe `a` : mise à jour de Lance-Williams pour la liaison moyenne.
            let (sa, sb) = (size[a] as f32, size[best] as f32);
            for k in 0..n {
                if active[k] && k != a && k != best {
                    let d = (sa * dist[a * n + k] + sb * dist[best * n + k]) / (sa + sb);
                    dist[best * n + k] = d;
                    dist[k * n + best] = d;
                }
            }
            size[best] += size[a];
            active[a] = false;
            remaining -= 1;
            merges.push((a, best, best_distance));
        } else {
            chain.push(best);
        }
    }
    // Liaison moyenne : l’arbre est monotone, on rejoue les fusions dans l’ordre des distances.
    merges.sort_by(|x, y| x.2.total_cmp(&y.2));
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for (a, b, d) in merges {
        if d > threshold {
            break;
        }
        let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
        parent[ra] = rb;
    }
    let mut labels = vec![usize::MAX; n];
    let mut ids = std::collections::HashMap::new();
    for (i, label) in labels.iter_mut().enumerate() {
        let r = root(&mut parent, i);
        let next = ids.len();
        *label = *ids.entry(r).or_insert(next);
    }
    labels
}

/// Rattache les petits groupes (moins de `min_speech` secondes de parole seule) au grand groupe le plus proche, puis
/// renumérote les groupes de 0 à k-1.
pub fn absorb_small(labels: &mut [usize], embeddings: &[Vec<f32>], speech: &[f32], min_speech: f32) {
    let count = labels.iter().copied().max().map_or(0, |m| m + 1);
    let mut total = vec![0f32; count];
    for (label, s) in labels.iter().zip(speech) {
        total[*label] += s;
    }
    let centroids = centroids(labels, embeddings, count);
    let large: Vec<usize> = (0..count).filter(|&c| total[c] >= min_speech).collect();
    if !large.is_empty() {
        for label in labels.iter_mut() {
            if total[*label] < min_speech {
                let here = &centroids[*label];
                *label = *large
                    .iter()
                    .max_by(|&&a, &&b| cosine(here, &centroids[a]).total_cmp(&cosine(here, &centroids[b])))
                    .expect("au moins un grand groupe");
            }
        }
    }
    let mut ids = std::collections::HashMap::new();
    for label in labels.iter_mut() {
        let next = ids.len();
        *label = *ids.entry(*label).or_insert(next);
    }
}

/// Empreinte moyenne (normée) de chaque groupe.
pub fn centroids(labels: &[usize], embeddings: &[Vec<f32>], count: usize) -> Vec<Vec<f32>> {
    let dim = embeddings.first().map_or(0, Vec::len);
    let mut sums = vec![vec![0f32; dim]; count];
    for (label, embedding) in labels.iter().zip(embeddings) {
        let mut e = embedding.clone();
        normalize(&mut e);
        sums[*label].iter_mut().zip(&e).for_each(|(s, v)| *s += v);
    }
    sums.iter_mut().for_each(|s| normalize(s));
    sums
}

/// Les tours de parole : chaque image prend le locuteur qui y a le plus de voix, sur toutes les fenêtres qui la
/// couvrent ; les silences courts entre deux tours d’un même locuteur sont comblés, les tours très courts écartés.
pub fn turns(locals: &[(Local, Option<usize>)], speakers: usize, duration: f64) -> Vec<Turn> {
    let frames = (duration / FRAME_STEP).ceil() as usize + 1;
    if speakers == 0 || frames == 0 {
        return Vec::new();
    }
    // Chaque fenêtre vote avec un poids de Hamming, comme l’agrégation de pyannote : ses bords, où le modèle voit
    // peu de contexte, comptent moins que son milieu.
    let mut votes = vec![0f32; frames * speakers];
    for (local, label) in locals {
        let Some(label) = label else { continue };
        let last = local.active.len().saturating_sub(1).max(1) as f64;
        for (i, active) in local.active.iter().enumerate() {
            if *active {
                let t = local.window_start + FRAME_CENTER + i as f64 * FRAME_STEP;
                let g = (t / FRAME_STEP) as usize;
                if g < frames {
                    let weight = 0.54 - 0.46 * (2.0 * std::f64::consts::PI * i as f64 / last).cos();
                    votes[g * speakers + label] += weight as f32;
                }
            }
        }
    }
    // À égalité, le locuteur de l’image précédente garde la parole ; sinon le plus petit numéro.
    let mut top: Vec<Option<usize>> = Vec::with_capacity(frames);
    for g in 0..frames {
        let row = &votes[g * speakers..(g + 1) * speakers];
        let best = row.iter().copied().fold(0f32, f32::max);
        let choice = if best <= 0.0 {
            None
        } else {
            let tied = |s: usize| best - row[s] <= best * 1e-4;
            match top.last().copied().flatten() {
                Some(previous) if tied(previous) => Some(previous),
                _ => (0..speakers).find(|&s| tied(s)),
            }
        };
        top.push(choice);
    }
    let mut out: Vec<Turn> = Vec::new();
    let mut g = 0;
    while g < frames {
        let Some(speaker) = top[g] else {
            g += 1;
            continue;
        };
        let start = g;
        while g < frames && top[g] == Some(speaker) {
            g += 1;
        }
        let turn = Turn { start: start as f64 * FRAME_STEP, end: (g as f64 * FRAME_STEP).min(duration), speaker };
        match out.last_mut() {
            Some(last) if last.speaker == speaker && turn.start - last.end < 0.5 => last.end = turn.end,
            _ => out.push(turn),
        }
    }
    out.retain(|turn| turn.end - turn.start >= 0.25);
    // Après le retrait des tours trop courts, deux tours voisins d’un même locuteur se rejoignent.
    let mut merged: Vec<Turn> = Vec::with_capacity(out.len());
    for turn in out {
        match merged.last_mut() {
            Some(last) if last.speaker == turn.speaker && turn.start - last.end < 1.0 => last.end = turn.end,
            _ => merged.push(turn),
        }
    }
    merged
}

/// Le locuteur d’un passage : celui qui y parle le plus longtemps ; à défaut, le tour le plus proche à moins de 2 s.
pub fn speaker_of(turns: &[Turn], start: f64, end: f64) -> Option<usize> {
    let mut overlap: Vec<(usize, f64)> = Vec::new();
    for turn in turns {
        let shared = turn.end.min(end) - turn.start.max(start);
        if shared > 0.0 {
            match overlap.iter_mut().find(|(s, _)| *s == turn.speaker) {
                Some((_, total)) => *total += shared,
                None => overlap.push((turn.speaker, shared)),
            }
        }
    }
    if let Some((speaker, _)) = overlap.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
        return Some(*speaker);
    }
    turns
        .iter()
        .map(|turn| (turn.speaker, (turn.start - end).max(start - turn.end)))
        .filter(|(_, gap)| *gap < 2.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(speaker, _)| speaker)
}

/// Parole d’un autre locuteur qui justifie de couper un passage, en secondes.
pub const MIN_SPLIT_SPEECH: f64 = 1.0;

/// Les morceaux d’un passage `[start, end]` (secondes) quand plusieurs locuteurs y parlent chacun au moins
/// `min_speech` secondes de suite : `(début, fin, locuteur)`, bout à bout de `start` à `end`, coupés au milieu du
/// silence entre deux locuteurs. Rend une liste vide quand le passage reste entier.
///
/// Une prise de parole plus courte reste dans le morceau voisin. Les coupes tombent entre les tours : appliqué de
/// nouveau sur un morceau, avec les mêmes tours, le calcul ne le coupe plus.
pub fn pieces(turns: &[Turn], start: f64, end: f64, min_speech: f64) -> Vec<(f64, f64, usize)> {
    // (début, fin, locuteur, parole) des suites de tours d’un même locuteur, à l’intérieur du passage.
    let mut runs: Vec<(f64, f64, usize, f64)> = Vec::new();
    for turn in turns {
        let (a, b) = (turn.start.max(start), turn.end.min(end));
        if b <= a {
            continue;
        }
        match runs.last_mut() {
            Some(last) if last.2 == turn.speaker => {
                last.1 = b;
                last.3 += b - a;
            }
            _ => runs.push((a, b, turn.speaker, b - a)),
        }
    }
    // La plus courte des prises de parole trop courtes rejoint la suite qui la précède (sinon celle qui la suit) ;
    // deux suites voisines d’un même locuteur se rejoignent.
    while runs.len() > 1 {
        let Some(short) = (0..runs.len()).filter(|&i| runs[i].3 < min_speech).min_by(|&a, &b| runs[a].3.total_cmp(&runs[b].3)) else {
            break;
        };
        let into = if short > 0 { short - 1 } else { 1 };
        let removed = runs.remove(short);
        let into = if into > short { into - 1 } else { into };
        runs[into].0 = runs[into].0.min(removed.0);
        runs[into].1 = runs[into].1.max(removed.1);
        let mut merged: Vec<(f64, f64, usize, f64)> = Vec::with_capacity(runs.len());
        for run in runs.drain(..) {
            match merged.last_mut() {
                Some(last) if last.2 == run.2 => {
                    last.1 = run.1;
                    last.3 += run.3;
                }
                _ => merged.push(run),
            }
        }
        runs = merged;
    }
    if runs.len() < 2 {
        return Vec::new();
    }
    let cuts: Vec<f64> = runs.windows(2).map(|pair| (pair[0].1 + pair[1].0) / 2.0).collect();
    runs.iter()
        .enumerate()
        .map(|(i, run)| (if i == 0 { start } else { cuts[i - 1] }, if i + 1 == runs.len() { end } else { cuts[i] }, run.2))
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Pendant l’enregistrement : des locuteurs aux numéros stables
// ---------------------------------------------------------------------------------------------------------------

/// Un groupe recalculé reprend le numéro d’un locuteur déjà suivi quand leurs empreintes moyennes ont au moins cette
/// similarité cosinus (la même voix, vue sur plus de son, en est bien au-dessus).
pub const SAME_SPEAKER: f32 = 0.6;
/// Empreintes au-delà desquelles une passe ne regroupe plus tout (la matrice des distances pèserait 36 Mo et plus) :
/// chaque nouvelle empreinte rejoint le locuteur suivi le plus proche, ou un nouveau locuteur.
pub const MAX_RECLUSTER: usize = 3_000;

/// La séparation des voix au fil de l’enregistrement. Chaque passe regroupe toutes les empreintes vues depuis le
/// début (une voix nouvelle corrige aussi les passages d’avant), puis chaque groupe reprend le numéro du locuteur suivi
/// dont il est le plus proche : un nom donné pendant la réunion reste sur la même voix d’une passe à l’autre.
#[derive(Default)]
pub struct Tracker {
    locals: Vec<Local>,
    /// Étiquette de chaque fenêtre-locuteur à empreinte, en numéros stables, après la dernière passe.
    labels: Vec<usize>,
    /// Empreinte moyenne de chaque locuteur suivi ; l’indice est son numéro.
    centroids: Vec<Vec<f32>>,
}

impl Tracker {
    pub fn add(&mut self, locals: impl IntoIterator<Item = Local>) {
        self.locals.extend(locals);
    }

    /// Les tours de parole et les empreintes, numéros stables, pour un son de `duration` secondes.
    pub fn diarize(&mut self, duration: f64) -> Diarization {
        let with: Vec<usize> = (0..self.locals.len()).filter(|&i| self.locals[i].embedding.is_some()).collect();
        if with.is_empty() {
            return Diarization { turns: Vec::new(), embeddings: self.centroids.clone() };
        }
        let embeddings: Vec<Vec<f32>> = with.iter().map(|&i| self.locals[i].embedding.clone().unwrap_or_default()).collect();
        let speech: Vec<f32> = with.iter().map(|&i| self.locals[i].exclusive).collect();
        let groups = if embeddings.len() <= MAX_RECLUSTER || self.centroids.is_empty() {
            let mut groups = agglomerate(&embeddings, DISTANCE_THRESHOLD);
            absorb_small(&mut groups, &embeddings, &speech, MIN_SPEECH);
            groups
        } else {
            self.extend_groups(&embeddings, &speech)
        };
        let count = groups.iter().copied().max().map_or(0, |m| m + 1);
        let group_centroids = centroids(&groups, &embeddings, count);
        let stable = self.match_groups(&group_centroids);
        self.labels = groups.iter().map(|g| stable[*g]).collect();
        for (g, centroid) in group_centroids.into_iter().enumerate() {
            self.centroids[stable[g]] = centroid;
        }
        let mut labelled: Vec<(Local, Option<usize>)> = self.locals.iter().cloned().map(|local| (local, None)).collect();
        for (&i, &label) in with.iter().zip(&self.labels) {
            labelled[i].1 = Some(label);
        }
        Diarization { turns: turns(&labelled, self.centroids.len(), duration), embeddings: self.centroids.clone() }
    }

    /// Le numéro stable de chaque groupe : les paires groupe–locuteur suivi les plus proches d’abord, au-dessus de
    /// [`SAME_SPEAKER`] ; un groupe sans locuteur suivi devient un nouveau locuteur.
    fn match_groups(&mut self, groups: &[Vec<f32>]) -> Vec<usize> {
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            for (s, tracked) in self.centroids.iter().enumerate() {
                let similarity = cosine(group, tracked);
                if similarity >= SAME_SPEAKER {
                    pairs.push((similarity, g, s));
                }
            }
        }
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut stable = vec![usize::MAX; groups.len()];
        let mut taken = vec![false; self.centroids.len()];
        for (_, g, s) in pairs {
            if stable[g] == usize::MAX && !taken[s] {
                taken[s] = true;
                stable[g] = s;
            }
        }
        for (g, label) in stable.iter_mut().enumerate() {
            if *label == usize::MAX {
                *label = self.centroids.len();
                self.centroids.push(groups[g].clone());
            }
        }
        stable
    }

    /// Très longue réunion : les empreintes déjà étiquetées gardent leur locuteur ; une nouvelle rejoint le locuteur
    /// suivi le plus proche (distance sous [`DISTANCE_THRESHOLD`]). Les autres sont regroupées entre elles : un groupe
    /// qui a assez parlé est une nouvelle voix, les autres rejoignent le locuteur le plus proche.
    fn extend_groups(&self, embeddings: &[Vec<f32>], speech: &[f32]) -> Vec<usize> {
        let tracked = self.centroids.len();
        let nearest = |e: &[f32]| {
            (0..tracked).map(|s| (s, cosine(e, &self.centroids[s]))).max_by(|a, b| a.1.total_cmp(&b.1)).expect("un locuteur suivi")
        };
        let mut groups: Vec<usize> = Vec::with_capacity(embeddings.len());
        let mut unmatched: Vec<usize> = Vec::new();
        for (i, embedding) in embeddings.iter().enumerate() {
            match self.labels.get(i) {
                Some(&label) => groups.push(label),
                None => {
                    let (s, similarity) = nearest(embedding);
                    if 1.0 - similarity <= DISTANCE_THRESHOLD {
                        groups.push(s);
                    } else {
                        groups.push(usize::MAX);
                        unmatched.push(i);
                    }
                }
            }
        }
        if !unmatched.is_empty() {
            let new: Vec<Vec<f32>> = unmatched.iter().map(|&i| embeddings[i].clone()).collect();
            let sub = agglomerate(&new, DISTANCE_THRESHOLD);
            let mut total = vec![0f32; sub.iter().copied().max().map_or(0, |m| m + 1)];
            for (&g, &i) in sub.iter().zip(&unmatched) {
                total[g] += speech[i];
            }
            for (&g, &i) in sub.iter().zip(&unmatched) {
                groups[i] = if total[g] >= MIN_SPEECH { tracked + g } else { nearest(&embeddings[i]).0 };
            }
        }
        // Numéros de groupe sans trou, pour `centroids`.
        let mut ids = std::collections::HashMap::new();
        for group in groups.iter_mut() {
            let next = ids.len();
            *group = *ids.entry(*group).or_insert(next);
        }
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn around(base: &[f32], noise: f32, seed: u32) -> Vec<f32> {
        base.iter().enumerate().map(|(i, v)| v + noise * (((i as u32).wrapping_mul(2_654_435_761u32) ^ seed) % 1000) as f32 / 1000.0).collect()
    }

    #[test]
    fn similar_voices_are_grouped_and_distinct_ones_kept_apart() {
        let a = vec![1.0, 0.2, 0.0, 0.0, 0.0, 0.0];
        let b = vec![0.0, 0.0, 1.0, 0.3, 0.0, 0.0];
        let c = vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.4];
        let embeddings = vec![around(&a, 0.3, 1), around(&b, 0.3, 2), around(&a, 0.3, 3), around(&c, 0.3, 4), around(&b, 0.3, 5), around(&a, 0.3, 6)];
        let labels = agglomerate(&embeddings, DISTANCE_THRESHOLD);
        assert_eq!(labels[0], labels[2]);
        assert_eq!(labels[0], labels[5]);
        assert_eq!(labels[1], labels[4]);
        assert_ne!(labels[0], labels[1]);
        assert_ne!(labels[3], labels[0]);
        assert_ne!(labels[3], labels[1]);
        assert_eq!(labels.iter().max(), Some(&2));
    }

    #[test]
    fn a_short_stray_group_joins_its_closest_speaker() {
        let embeddings = vec![vec![1.0, 0.0], vec![1.0, 0.1], vec![0.0, 1.0], vec![0.6, 0.4]];
        let mut labels = vec![0, 0, 1, 2];
        absorb_small(&mut labels, &embeddings, &[5.0, 5.0, 6.0, 1.0], MIN_SPEECH);
        assert_eq!(labels, vec![0, 0, 1, 0]);
    }

    #[test]
    fn turns_follow_the_votes_and_segments_take_their_main_speaker() {
        let frames = (10.0 / FRAME_STEP) as usize;
        let half = frames / 2;
        let local = |start: f64, from: usize, to: usize| Local {
            window_start: start,
            active: (0..frames).map(|i| i >= from && i < to).collect(),
            exclusive: 5.0,
            embedding: None,
        };
        let locals = vec![(local(0.0, 0, half), Some(0)), (local(0.0, half, frames), Some(1)), (local(5.0, 0, half), Some(1))];
        let turns = turns(&locals, 2, 10.0);
        assert_eq!(turns.len(), 2, "{turns:?}");
        assert_eq!(turns[0].speaker, 0);
        assert!((turns[0].end - 5.0).abs() < 0.1, "{turns:?}");
        assert_eq!(speaker_of(&turns, 0.0, 6.0), Some(0));
        assert_eq!(speaker_of(&turns, 4.0, 9.0), Some(1));
        assert_eq!(speaker_of(&turns, 10.5, 11.0), Some(1));
        assert_eq!(speaker_of(&turns, 30.0, 31.0), None);
    }

    fn turn(start: f64, end: f64, speaker: usize) -> Turn {
        Turn { start, end, speaker }
    }

    #[test]
    fn a_passage_is_cut_where_another_voice_speaks_long_enough() {
        // Passage de 32,4 à 51,7 s ; l’autre voix parle de 41 à 46 s.
        let turns = vec![turn(24.8, 41.0, 0), turn(41.0, 46.0, 1), turn(46.1, 59.1, 0)];
        let pieces = pieces(&turns, 32.4, 51.7, MIN_SPLIT_SPEECH);
        assert_eq!(pieces.iter().map(|p| p.2).collect::<Vec<_>>(), vec![0, 1, 0]);
        assert_eq!(pieces[0].0, 32.4);
        assert!((pieces[1].0 - 41.0).abs() < 1e-9 && (pieces[1].1 - 46.05).abs() < 1e-9, "{pieces:?}");
        assert_eq!(pieces[2].1, 51.7);
        // Chaque morceau, de nouveau : plus de coupe.
        for (a, b, _) in &pieces {
            assert!(super::pieces(&turns, *a, *b, MIN_SPLIT_SPEECH).is_empty());
        }
    }

    #[test]
    fn a_short_reply_or_a_single_voice_keeps_the_passage_whole() {
        let turns = vec![turn(0.0, 12.0, 0), turn(12.0, 12.8, 1), turn(12.8, 30.0, 0)];
        assert!(pieces(&turns, 0.0, 30.0, MIN_SPLIT_SPEECH).is_empty());
        assert!(pieces(&[turn(0.0, 30.0, 2)], 5.0, 9.0, MIN_SPLIT_SPEECH).is_empty());
        assert!(pieces(&[], 5.0, 9.0, MIN_SPLIT_SPEECH).is_empty());
        // Deux courtes répliques de part et d’autre d’une longue : elles restent dans les morceaux voisins.
        let turns = vec![turn(0.0, 0.5, 1), turn(0.6, 6.0, 0), turn(6.0, 6.4, 1), turn(6.5, 9.0, 2)];
        let cut = pieces(&turns, 0.0, 9.0, MIN_SPLIT_SPEECH);
        assert_eq!(cut.iter().map(|p| p.2).collect::<Vec<_>>(), vec![0, 2], "{cut:?}");
        assert_eq!((cut[0].0, cut[1].1), (0.0, 9.0));
    }

    #[test]
    fn a_tie_between_windows_keeps_the_current_speaker() {
        let frames = (10.0 / FRAME_STEP) as usize;
        let local = |start: f64| Local { window_start: start, active: vec![true; frames], exclusive: 9.0, embedding: None };
        // Deux fenêtres identiques et deux locuteurs : à égalité partout, pas de va-et-vient ni de dernier indice.
        let turns = turns(&[(local(0.0), Some(1)), (local(0.0), Some(0))], 2, 10.0);
        assert_eq!(turns.len(), 1, "{turns:?}");
        assert_eq!(turns[0].speaker, 0);
        // Le milieu d’une fenêtre l’emporte sur le bord d’une autre.
        let turns = super::turns(&[(local(0.0), Some(0)), (local(8.0), Some(1))], 2, 18.0);
        let change = turns.iter().find(|t| t.speaker == 1).map(|t| t.start).unwrap();
        assert!((change - 9.0).abs() < 0.2, "{turns:?}");
    }
    fn speaking(start: f64, voice: &[f32], seed: u32) -> Local {
        let frames = (10.0 / FRAME_STEP) as usize;
        Local { window_start: start, active: vec![true; frames], exclusive: 9.0, embedding: Some(around(voice, 0.2, seed)) }
    }

    #[test]
    fn a_tracked_voice_keeps_its_number_when_a_new_voice_arrives() {
        let a = [1.0, 0.2, 0.0, 0.0, 0.0, 0.0];
        let b = [0.0, 0.0, 1.0, 0.3, 0.0, 0.0];
        let c = [0.0, 0.0, 0.0, 0.0, 1.0, 0.4];
        let mut tracker = Tracker::default();
        // Première passe : B parle d’abord, puis A.
        tracker.add([speaking(0.0, &b, 1), speaking(10.0, &b, 2), speaking(20.0, &a, 3), speaking(30.0, &a, 4)]);
        let first = tracker.diarize(40.0);
        assert_eq!(first.embeddings.len(), 2);
        let speaker_b = speaker_of(&first.turns, 0.0, 10.0).unwrap();
        let speaker_a = speaker_of(&first.turns, 20.0, 30.0).unwrap();
        assert_ne!(speaker_a, speaker_b);
        // Deuxième passe : C arrive, A reparle. Les numéros de A et B ne bougent pas, C en reçoit un nouveau.
        tracker.add([speaking(40.0, &c, 5), speaking(50.0, &c, 6), speaking(60.0, &a, 7)]);
        let second = tracker.diarize(70.0);
        assert_eq!(second.embeddings.len(), 3);
        assert_eq!(speaker_of(&second.turns, 0.0, 10.0), Some(speaker_b));
        assert_eq!(speaker_of(&second.turns, 20.0, 30.0), Some(speaker_a));
        assert_eq!(speaker_of(&second.turns, 60.0, 70.0), Some(speaker_a));
        assert_eq!(speaker_of(&second.turns, 40.0, 50.0), Some(2));
    }

    #[test]
    fn a_very_long_meeting_extends_the_groups_without_reclustering() {
        let a = [1.0, 0.2, 0.0, 0.0, 0.0, 0.0];
        let b = [0.0, 0.0, 1.0, 0.3, 0.0, 0.0];
        let c = [0.0, 0.0, 0.0, 0.0, 1.0, 0.4];
        let mut tracker = Tracker::default();
        tracker.add([speaking(0.0, &a, 1), speaking(10.0, &b, 2)]);
        tracker.diarize(20.0);
        // Au-delà de la limite, la passe suivante passe par `extend_groups`.
        let labels = tracker.labels.clone();
        let extended = tracker.extend_groups(
            &[around(&a, 0.2, 1), around(&b, 0.2, 2), around(&a, 0.2, 3), around(&c, 0.2, 4), around(&c, 0.2, 5), around(&b, 0.2, 6)],
            &[9.0, 9.0, 9.0, 3.0, 3.0, 0.5],
        );
        assert_eq!(extended[0], labels[0]);
        assert_eq!(extended[1], labels[1]);
        assert_eq!(extended[2], extended[0]);
        assert_eq!(extended[5], extended[1]);
        // C a parlé 6 s en tout : une nouvelle voix.
        assert_eq!(extended[3], extended[4]);
        assert!(extended[3] != extended[0] && extended[3] != extended[1]);
    }
}
