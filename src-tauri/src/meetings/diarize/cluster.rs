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
    /// D’où vient la voix : micro, son du système, ou inconnu (import, pas de son du système, les deux pistes).
    pub source: Source,
}

/// D’où vient une voix, d’après les deux pistes de l’enregistrement (`tracks.wav` : micro à gauche, son du système à
/// droite). Une voix du micro et une voix du son du système ne sont jamais la même personne : elles ne se regroupent
/// jamais. Une voix d’origine inconnue reste libre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Unknown,
    Mic,
    System,
}

impl Source {
    /// La source d’une piste de `tracks.wav`.
    pub fn of_track(track: usize) -> Source {
        if track == super::MIC { Source::Mic } else { Source::System }
    }

    /// Micro d’un côté, son du système de l’autre.
    pub fn conflicts(self, other: Source) -> bool {
        matches!((self, other), (Source::Mic, Source::System) | (Source::System, Source::Mic))
    }

    /// La source d’un groupe qui réunit les deux : la connue l’emporte sur l’inconnue.
    pub fn join(self, other: Source) -> Source {
        if self == Source::Unknown {
            other
        } else {
            self
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Unknown => "inconnue",
            Source::Mic => "micro",
            Source::System => "son du système",
        }
    }
}

/// Pas des images de pyannote segmentation-3.0 (270 échantillons à 16 kHz).
pub const FRAME_STEP: f64 = 270.0 / 16_000.0;
/// Milieu de la première image (champ réceptif de 991 échantillons).
pub const FRAME_CENTER: f64 = 991.0 / 2.0 / 16_000.0;

/// Deux groupes dont les voix ont une similarité cosinus moyenne au-dessus de `1 - threshold` sont le même locuteur.
/// Calibré sur des voix de synthèse et des enregistrements réels (voir les tests de `mod.rs`).
pub const DISTANCE_THRESHOLD: f32 = 0.55;
/// Un groupe qui parle moins longtemps (en secondes réelles de parole seule, [`real_speech`]) est rattaché au locuteur
/// le plus proche. Mesuré sur 15 extraits de réunions françaises (SUMM-RE) : en dessous, des voix fantômes restent ;
/// une personne qui dit 3 s en tout garde sa voix.
pub const MIN_SPEECH: f32 = 2.5;
/// Après le regroupement, deux groupes dont les empreintes moyennes ont au moins cette similarité cosinus sont la même
/// voix : ils fusionnent. Le regroupement en liaison moyenne laisse parfois une même voix en plusieurs groupes quand
/// elle change de ton, de micro ou passe par l’écho des haut-parleurs ; leurs moyennes, elles, restent très proches.
/// Mesuré sur des réunions réelles à deux voix : deux personnes différentes sont entre 0,04 et 0,42 ; une empreinte
/// est à 0,77-0,99 de la moyenne de sa voix. À 0,7, deux personnes proches au même micro risquaient de fusionner.
pub const MERGE_SIMILAR: f32 = 0.8;
/// Distance entre une voix du micro et une voix du son du système : au-delà de toute coupe, elles ne se regroupent
/// jamais, même pour respecter un nombre de participants.
pub const CANNOT_LINK: f32 = 2.0;

/// Une voix du micro est l’écho du son du système (sans casque, la visio sort des haut-parleurs et revient dans le
/// micro) quand plus de cette part de ses images actives tombe pendant la parole du son du système…
pub const ECHO_OVERLAP: f32 = 0.5;
/// … et que son empreinte ressemble au moins à ce point (similarité cosinus) à celle d’une voix du son du système qui
/// parle en même temps. Sinon, c’est une personne de la salle qui parle en même temps que la visio : elle reste.
pub const ECHO_SIMILAR: f32 = 0.6;
/// Retard toléré entre une voix du son du système et son écho dans le micro, en secondes (sortie audio, haut-parleurs,
/// réverbération de la pièce).
pub const ECHO_DELAY: f64 = 0.3;

/// L’image de la réunion (pas de [`FRAME_STEP`]) de l’image `i` d’une fenêtre qui commence à `window_start` : le même
/// calcul que pour le vote de [`turns`].
fn frame_at(window_start: f64, i: usize) -> i64 {
    ((window_start + FRAME_CENTER + i as f64 * FRAME_STEP) / FRAME_STEP) as i64
}

/// Les secondes réelles de parole seule de chaque fenêtre-locuteur. Les fenêtres se recouvrent (10 s, toutes les 2 s) :
/// une même seconde y est vue jusqu’à 5 fois. Chaque image compte donc pour sa part, 1 / nombre de fenêtres qui la
/// couvrent ; les bords du son, vus par moins de fenêtres, gardent leur vraie durée.
pub fn real_speech(locals: &[Local]) -> Vec<f32> {
    let mut windows: Vec<(i64, i64)> =
        locals.iter().map(|l| (frame_at(l.window_start, 0).max(0), frame_at(l.window_start, l.active.len()).max(0))).collect();
    windows.sort_unstable();
    windows.dedup();
    let end = windows.iter().map(|w| w.1).max().unwrap_or(0) as usize;
    let mut change = vec![0i32; end + 1];
    for (from, to) in windows {
        change[from as usize] += 1;
        change[to as usize] -= 1;
    }
    let mut open = 0;
    let seen: Vec<i32> = change
        .iter()
        .map(|c| {
            open += c;
            open.max(1)
        })
        .collect();
    let share = |local: &Local| {
        let (mut sum, mut count) = (0f32, 0usize);
        for (i, _) in local.active.iter().enumerate().filter(|(_, active)| **active) {
            let frame = frame_at(local.window_start, i).clamp(0, end as i64) as usize;
            sum += 1.0 / seen[frame] as f32;
            count += 1;
        }
        if count == 0 { 1.0 } else { sum / count as f32 }
    };
    locals.iter().map(|local| local.exclusive * share(local)).collect()
}

/// Retire l’écho des voix du micro : une fenêtre-locuteur du micro qui parle surtout pendant la parole du son du
/// système ([`ECHO_OVERLAP`], d’après l’activité de la segmentation, pas le volume) et dont l’empreinte ressemble à
/// une voix du son du système de ce moment ([`ECHO_SIMILAR`]) perd son empreinte : elle ne compte ni dans le
/// regroupement ni dans le vote des tours. Rend le nombre de fenêtres-locuteurs retirées.
pub fn drop_echoes(mic: &mut [Local], system: &[Local]) -> usize {
    let delay = (ECHO_DELAY / FRAME_STEP).round() as i64;
    let Some(last) = system.iter().map(|l| frame_at(l.window_start, l.active.len())).max() else { return 0 };
    let size = (last + delay + 1).max(0) as usize;
    // Images où le son du système parle, prolongées du retard de l’écho.
    let mut speaking = vec![false; size];
    for local in system {
        for (i, _) in local.active.iter().enumerate().filter(|(_, a)| **a) {
            let g = frame_at(local.window_start, i);
            for f in g.max(0)..=(g + delay).min(size as i64 - 1) {
                speaking[f as usize] = true;
            }
        }
    }
    let mut voices: Vec<&Local> = system.iter().filter(|l| l.embedding.is_some()).collect();
    voices.sort_by(|a, b| a.window_start.total_cmp(&b.window_start));
    let mut dropped = 0;
    for local in mic.iter_mut() {
        let Some(embedding) = &local.embedding else { continue };
        let frames: Vec<i64> = local.active.iter().enumerate().filter(|(_, a)| **a).map(|(i, _)| frame_at(local.window_start, i)).collect();
        let (Some(&first), Some(&end)) = (frames.first(), frames.last()) else { continue };
        let shared = frames.iter().filter(|&&g| g >= 0 && (g as usize) < size && speaking[g as usize]).count();
        if shared as f32 <= ECHO_OVERLAP * frames.len() as f32 {
            continue;
        }
        // Les voix du son du système des fenêtres voisines qui parlent pendant celle-ci.
        let span = local.active.len() as f64 * FRAME_STEP;
        let from = voices.partition_point(|v| v.window_start < local.window_start - span);
        let echo = voices[from..]
            .iter()
            .take_while(|v| v.window_start <= local.window_start + span)
            .filter(|v| {
                v.active.iter().enumerate().any(|(i, a)| {
                    let g = frame_at(v.window_start, i);
                    *a && g + delay >= first && g <= end
                })
            })
            .any(|v| v.embedding.as_ref().is_some_and(|e| cosine(embedding, e) >= ECHO_SIMILAR));
        if echo {
            local.embedding = None;
            dropped += 1;
        }
    }
    dropped
}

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
/// l’arbre à `threshold`. `sources` (une par empreinte, ou vide) : une voix du micro et une voix du son du système sont
/// à [`CANNOT_LINK`] l’une de l’autre. `max_groups` (le nombre de participants, s’il est connu) : les fusions continuent
/// au-delà du seuil tant qu’il reste plus de groupes. Rend le groupe de chaque empreinte, numérotés à partir de 0.
pub fn agglomerate(embeddings: &[Vec<f32>], sources: &[Source], threshold: f32, max_groups: Option<usize>) -> Vec<usize> {
    let n = embeddings.len();
    if n <= 1 {
        return vec![0; n];
    }
    let mut source: Vec<Source> = (0..n).map(|i| sources.get(i).copied().unwrap_or_default()).collect();
    let mut dist = vec![0f32; n * n];
    for i in 0..n {
        for j in i + 1..n {
            let d = if source[i].conflicts(source[j]) { CANNOT_LINK } else { 1.0 - cosine(&embeddings[i], &embeddings[j]) };
            dist[i * n + j] = d;
            dist[j * n + i] = d;
        }
    }
    let mut size = vec![1usize; n];
    let mut active = vec![true; n];
    let mut remaining = n;
    let mut merges: Vec<(usize, usize, f32)> = Vec::with_capacity(n - 1);
    let mut chain: Vec<usize> = Vec::new();
    // Un groupe n’entre qu’une fois dans la chaîne : avec les distances forcées micro/système, la liaison n’est plus
    // tout à fait réductible, et la chaîne pourrait sinon tourner en rond.
    let mut in_chain = vec![false; n];
    while remaining > 1 {
        if chain.is_empty() {
            let first = active.iter().position(|a| *a).expect("un groupe actif");
            chain.push(first);
            in_chain[first] = true;
        }
        let a = *chain.last().expect("chaîne non vide");
        let previous = chain.len().checked_sub(2).map(|i| chain[i]);
        let mut best = previous.unwrap_or(usize::MAX);
        let mut best_distance = previous.map_or(f32::INFINITY, |p| dist[a * n + p]);
        for k in 0..n {
            if active[k] && k != a && !in_chain[k] && dist[a * n + k] < best_distance {
                best = k;
                best_distance = dist[a * n + k];
            }
        }
        if best == usize::MAX {
            // Tous les autres groupes sont déjà dans la chaîne : on repart de celui-ci seul.
            chain.iter().for_each(|&c| in_chain[c] = false);
            chain.clear();
            chain.push(a);
            in_chain[a] = true;
            continue;
        }
        if Some(best) == previous {
            chain.pop();
            chain.pop();
            in_chain[a] = false;
            in_chain[best] = false;
            // `best` absorbe `a` : mise à jour de Lance-Williams pour la liaison moyenne.
            let (sa, sb) = (size[a] as f32, size[best] as f32);
            source[best] = source[best].join(source[a]);
            for k in 0..n {
                if active[k] && k != a && k != best {
                    let d = if source[best].conflicts(source[k]) { CANNOT_LINK } else { (sa * dist[a * n + k] + sb * dist[best * n + k]) / (sa + sb) };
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
            in_chain[best] = true;
        }
    }
    // On rejoue les fusions dans l’ordre des distances : sous le seuil, ou tant qu’il reste plus de groupes que de
    // participants (jamais entre le micro et le son du système).
    merges.sort_by(|x, y| x.2.total_cmp(&y.2));
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut groups = n;
    for (a, b, d) in merges {
        let too_many = max_groups.is_some_and(|max| groups > max.max(1));
        if d >= CANNOT_LINK || (d > threshold && !too_many) {
            break;
        }
        let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
        if ra != rb {
            parent[ra] = rb;
            groups -= 1;
        }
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

/// La source de chaque groupe : celle de ses voix connues.
pub fn group_sources(labels: &[usize], sources: &[Source], count: usize) -> Vec<Source> {
    let mut out = vec![Source::Unknown; count];
    for (i, label) in labels.iter().enumerate() {
        out[*label] = out[*label].join(sources.get(i).copied().unwrap_or_default());
    }
    out
}

/// Renumérote les groupes de 0 à k-1, dans l’ordre de première apparition.
fn renumber(labels: &mut [usize]) {
    let mut ids = std::collections::HashMap::new();
    for label in labels.iter_mut() {
        let next = ids.len();
        *label = *ids.entry(*label).or_insert(next);
    }
}

/// Fusionne, deux par deux et les plus proches d’abord, les groupes dont les empreintes moyennes ont au moins
/// [`MERGE_SIMILAR`] de similarité (jamais le micro avec le son du système), puis renumérote.
pub fn merge_close(labels: &mut [usize], embeddings: &[Vec<f32>], sources: &[Source]) {
    loop {
        let count = labels.iter().copied().max().map_or(0, |m| m + 1);
        let centroids = centroids(labels, embeddings, count);
        let kinds = group_sources(labels, sources, count);
        let mut best: Option<(f32, usize, usize)> = None;
        for a in 0..count {
            for b in a + 1..count {
                let similarity = cosine(&centroids[a], &centroids[b]);
                if similarity >= MERGE_SIMILAR && !kinds[a].conflicts(kinds[b]) && best.is_none_or(|(s, _, _)| similarity > s) {
                    best = Some((similarity, a, b));
                }
            }
        }
        let Some((_, a, b)) = best else { break };
        labels.iter_mut().filter(|label| **label == b).for_each(|label| *label = a);
        renumber(labels);
    }
}

/// Empreintes comparées deux à deux par la séparation finale, au plus. La matrice des distances grandit au carré :
/// 256 Mo ici (plus de deux heures de parole), 5 Go pour une réunion oubliée toute une journée, de quoi fermer Alfred.
pub const MAX_TOGETHER: usize = 8_000;

/// [`agglomerate`] sans jamais comparer plus de `limit` empreintes deux à deux : au-delà, des empreintes prises du
/// début à la fin forment les groupes, et les autres rejoignent le groupe compatible le plus proche. Une par tranche,
/// jamais à la même place : les voix d’une fenêtre se suivent toujours dans le même ordre.
fn agglomerate_within(embeddings: &[Vec<f32>], sources: &[Source], limit: usize) -> Vec<usize> {
    let every = embeddings.len().div_ceil(limit.max(1));
    if every <= 1 {
        return agglomerate(embeddings, sources, DISTANCE_THRESHOLD, None);
    }
    let source = |i: usize| sources.get(i).copied().unwrap_or_default();
    let taken: Vec<usize> = (0..embeddings.len())
        .step_by(every)
        .map(|start| start + ((start as u32).wrapping_mul(2_654_435_761) >> 16) as usize % every.min(embeddings.len() - start))
        .collect();
    let picked: Vec<Vec<f32>> = taken.iter().map(|&i| embeddings[i].clone()).collect();
    let picked_sources: Vec<Source> = taken.iter().map(|&i| source(i)).collect();
    let labels = agglomerate(&picked, &picked_sources, DISTANCE_THRESHOLD, None);
    let count = labels.iter().copied().max().map_or(0, |m| m + 1);
    let centroids = centroids(&labels, &picked, count);
    let kinds = group_sources(&labels, &picked_sources, count);
    (0..embeddings.len())
        .map(|i| {
            if taken[i / every] == i {
                return labels[i / every];
            }
            (0..count)
                .filter(|&group| !kinds[group].conflicts(source(i)))
                .map(|group| (group, cosine(&embeddings[i], &centroids[group])))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                // Aucun groupe de cette piste parmi les empreintes prises : elles en forment un.
                .map_or(count, |(group, _)| group)
        })
        .collect()
}

/// Le regroupement complet : liaison moyenne, petits groupes rattachés, groupes proches fusionnés. Rend le groupe de
/// chaque empreinte et le nombre de groupes avant la fusion des groupes proches.
///
/// Le nombre de participants (`max_groups`) ne compte que les groupes qui restent après le rattachement des petits
/// groupes : appliqué pendant la liaison moyenne, il réunissait deux vraies voix pour garder un groupe de quelques
/// empreintes isolées, rattaché ensuite (mesuré : deux participants donnés, un seul locuteur trouvé). Il s’applique
/// aussi après la fusion des groupes proches : un groupe de trop est d’abord une même voix scindée.
pub fn regroup(embeddings: &[Vec<f32>], speech: &[f32], sources: &[Source], max_groups: Option<usize>) -> (Vec<usize>, usize) {
    let mut labels = agglomerate_within(embeddings, sources, MAX_TOGETHER);
    absorb_small(&mut labels, embeddings, speech, sources, MIN_SPEECH);
    let before = labels.iter().copied().max().map_or(0, |m| m + 1);
    merge_close(&mut labels, embeddings, sources);
    if let Some(max) = max_groups {
        cap_groups(&mut labels, embeddings, speech, sources, max.max(1));
    }
    (labels, before)
}

/// Tant qu’il y a plus de `max` groupes, le groupe qui parle le moins (en secondes de parole seule) rejoint le groupe
/// compatible dont l’empreinte moyenne est la plus proche (jamais le micro avec le son du système). Fusionner d’abord
/// les deux groupes les plus proches réunissait deux vraies voix de la visio pour garder un reste d’écho du micro
/// (mesuré : trois participants donnés, une voix distante perdue).
pub fn cap_groups(labels: &mut [usize], embeddings: &[Vec<f32>], speech: &[f32], sources: &[Source], max: usize) {
    loop {
        let count = labels.iter().copied().max().map_or(0, |m| m + 1);
        if count <= max {
            break;
        }
        let centroids = centroids(labels, embeddings, count);
        let kinds = group_sources(labels, sources, count);
        let mut total = vec![0f32; count];
        for (label, s) in labels.iter().zip(speech) {
            total[*label] += s;
        }
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|&a, &b| total[a].total_cmp(&total[b]));
        let merge = order.iter().find_map(|&small| {
            (0..count)
                .filter(|&other| other != small && !kinds[small].conflicts(kinds[other]))
                .max_by(|&a, &b| cosine(&centroids[small], &centroids[a]).total_cmp(&cosine(&centroids[small], &centroids[b])))
                .map(|into| (small, into))
        });
        let Some((small, into)) = merge else { break };
        labels.iter_mut().filter(|label| **label == small).for_each(|label| *label = into);
        renumber(labels);
    }
}

/// Rattache les petits groupes (moins de `min_speech` secondes de parole seule) au grand groupe compatible le plus
/// proche (jamais le micro au son du système), puis renumérote les groupes de 0 à k-1.
pub fn absorb_small(labels: &mut [usize], embeddings: &[Vec<f32>], speech: &[f32], sources: &[Source], min_speech: f32) {
    let count = labels.iter().copied().max().map_or(0, |m| m + 1);
    let mut total = vec![0f32; count];
    for (label, s) in labels.iter().zip(speech) {
        total[*label] += s;
    }
    let centroids = centroids(labels, embeddings, count);
    let kinds = group_sources(labels, sources, count);
    let large: Vec<usize> = (0..count).filter(|&c| total[c] >= min_speech).collect();
    for label in labels.iter_mut() {
        if total[*label] < min_speech {
            let here = &centroids[*label];
            let kind = kinds[*label];
            if let Some(&into) = large
                .iter()
                .filter(|&&c| !kind.conflicts(kinds[c]))
                .max_by(|&&a, &&b| cosine(here, &centroids[a]).total_cmp(&cosine(here, &centroids[b])))
            {
                *label = into;
            }
        }
    }
    renumber(labels);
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
/// similarité cosinus (la même voix, vue sur plus de son, en est bien au-dessus). Un locuteur suivi ne va qu’à un
/// groupe : le plus proche.
pub const SAME_SPEAKER: f32 = 0.6;
/// Un second groupe ne rejoint un locuteur suivi déjà pris qu’à partir de cette similarité : une voix scindée en deux
/// groupes par une passe (écho, changement de ton) reste au-dessus, alors qu’une autre personne peut dépasser
/// [`SAME_SPEAKER`] avec un locuteur suivi dont l’empreinte mêlait les deux voix (mesuré sur un débat : les deux voix
/// n’étaient qu’un locuteur suivi pendant les 30 premières secondes, et la seconde voix l’a rejoint ensuite à chaque
/// passe). Sert aussi à donner un même nom à un second locuteur.
pub const SAME_SPEAKER_AGAIN: f32 = 0.8;
/// Empreintes au-delà desquelles une passe ne regroupe plus tout (la matrice des distances pèserait 36 Mo et plus) :
/// chaque nouvelle empreinte rejoint le locuteur suivi le plus proche, ou un nouveau locuteur.
pub const MAX_RECLUSTER: usize = 3_000;

/// Ce qu’a fait la dernière passe de [`Tracker::diarize`], pour le journal de la réunion.
#[derive(Clone, Debug, Default)]
pub struct Pass {
    pub embeddings: usize,
    /// Groupes après la liaison moyenne et le rattachement des petits groupes, puis après la fusion des groupes proches.
    pub groups_before: usize,
    pub groups_after: usize,
    /// Numéros suivis depuis le début, et numéros créés par cette passe.
    pub tracked: usize,
    pub created: usize,
    /// Ce qu’est devenu chaque groupe.
    pub matches: Vec<Match>,
}

/// Ce que devient un groupe d’une passe en direct.
#[derive(Clone, Debug)]
pub struct Match {
    pub speaker: usize,
    /// Le locuteur suivi le plus proche et sa similarité, s’il y en avait un.
    pub nearest: Option<(usize, f32)>,
    pub how: &'static str,
}

impl Match {
    pub fn describe(&self, group: usize) -> String {
        let nearest = self.nearest.map_or(String::new(), |(s, similarity)| format!(", plus proche {} à {similarity:.2}", s + 1));
        format!("groupe {} → {} ({}{nearest})", group + 1, self.speaker + 1, self.how)
    }
}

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
    /// Source de chaque locuteur suivi.
    kinds: Vec<Source>,
    /// Nombre de participants, s’il est connu : le regroupement ne rend pas plus de groupes.
    pub max_groups: Option<usize>,
    /// La dernière passe.
    pub last: Pass,
}

impl Tracker {
    pub fn add(&mut self, locals: impl IntoIterator<Item = Local>) {
        self.locals.extend(locals);
    }

    pub fn locals_mut(&mut self) -> &mut [Local] {
        &mut self.locals
    }

    /// Remplace toutes les fenêtres-locuteurs (passage du son mélangé aux deux pistes) : les numéros suivis restent, la
    /// passe suivante regroupe tout à neuf.
    pub fn replace(&mut self, locals: Vec<Local>) {
        self.locals = locals;
        self.labels.clear();
    }

    /// La source de chaque locuteur suivi ; l’indice est son numéro.
    pub fn kinds(&self) -> &[Source] {
        &self.kinds
    }

    /// Toutes les fenêtres-locuteurs vues depuis le début : la séparation finale les regroupe à neuf.
    pub fn into_locals(self) -> Vec<Local> {
        self.locals
    }

    /// Les tours de parole et les empreintes, numéros stables, pour un son de `duration` secondes.
    pub fn diarize(&mut self, duration: f64) -> Diarization {
        let with: Vec<usize> = (0..self.locals.len()).filter(|&i| self.locals[i].embedding.is_some()).collect();
        self.last = Pass { embeddings: with.len(), tracked: self.centroids.len(), ..Pass::default() };
        if with.is_empty() {
            return Diarization { turns: Vec::new(), embeddings: self.centroids.clone(), sources: self.kinds.clone() };
        }
        let embeddings: Vec<Vec<f32>> = with.iter().map(|&i| self.locals[i].embedding.clone().unwrap_or_default()).collect();
        let real = real_speech(&self.locals);
        let speech: Vec<f32> = with.iter().map(|&i| real[i]).collect();
        let sources: Vec<Source> = with.iter().map(|&i| self.locals[i].source).collect();
        let (groups, before) = if embeddings.len() <= MAX_RECLUSTER || self.centroids.is_empty() {
            regroup(&embeddings, &speech, &sources, self.max_groups)
        } else {
            let groups = self.extend_groups(&embeddings, &speech);
            let count = groups.iter().copied().max().map_or(0, |m| m + 1);
            (groups, count)
        };
        let count = groups.iter().copied().max().map_or(0, |m| m + 1);
        let group_centroids = centroids(&groups, &embeddings, count);
        let group_kinds = group_sources(&groups, &sources, count);
        let known = self.centroids.len();
        let matches = self.match_groups(&group_centroids, &group_kinds);
        let stable: Vec<usize> = matches.iter().map(|m| m.speaker).collect();
        self.labels = groups.iter().map(|g| stable[*g]).collect();
        // Empreinte moyenne de chaque locuteur suivi, sur toutes ses empreintes de cette passe (plusieurs groupes peuvent
        // rejoindre le même) ; un locuteur sans empreinte cette passe garde la sienne.
        let updated = centroids(&self.labels, &embeddings, self.centroids.len());
        let mut present = vec![false; self.centroids.len()];
        self.labels.iter().for_each(|&s| present[s] = true);
        for (s, centroid) in updated.into_iter().enumerate() {
            if present[s] {
                self.centroids[s] = centroid;
            }
        }
        for (g, &s) in stable.iter().enumerate() {
            self.kinds[s] = self.kinds[s].join(group_kinds[g]);
        }
        self.last = Pass { embeddings: with.len(), groups_before: before, groups_after: count, tracked: self.centroids.len(), created: self.centroids.len() - known, matches };
        let mut labelled: Vec<(Local, Option<usize>)> = self.locals.iter().cloned().map(|local| (local, None)).collect();
        for (&i, &label) in with.iter().zip(&self.labels) {
            labelled[i].1 = Some(label);
        }
        Diarization { turns: turns(&labelled, self.centroids.len(), duration), embeddings: self.centroids.clone(), sources: self.kinds.clone() }
    }

    /// Le numéro stable de chaque groupe, un pour un : les paires groupe / locuteur suivi les plus proches d’abord,
    /// au-dessus de [`SAME_SPEAKER`]. Un groupe dont le locuteur le plus proche est déjà pris ne le rejoint qu’à partir
    /// de [`SAME_SPEAKER_AGAIN`] (une voix scindée en deux groupes par une passe) ; sinon il devient un nouveau
    /// locuteur. Les groupes fantômes ne gênent pas : un locuteur sans parole n’a pas de ligne. Jamais le micro avec le
    /// son du système.
    fn match_groups(&mut self, groups: &[Vec<f32>], kinds: &[Source]) -> Vec<Match> {
        let known = self.centroids.len();
        let similarity: Vec<Vec<Option<f32>>> = groups
            .iter()
            .enumerate()
            .map(|(g, group)| (0..known).map(|s| (!kinds[g].conflicts(self.kinds[s])).then(|| cosine(group, &self.centroids[s]))).collect())
            .collect();
        let nearest: Vec<Option<(usize, f32)>> =
            similarity.iter().map(|row| row.iter().enumerate().filter_map(|(s, v)| v.map(|v| (s, v))).max_by(|a, b| a.1.total_cmp(&b.1))).collect();
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (g, row) in similarity.iter().enumerate() {
            for (s, value) in row.iter().enumerate() {
                if let Some(value) = value.filter(|v| *v >= SAME_SPEAKER) {
                    pairs.push((value, g, s));
                }
            }
        }
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<Option<Match>> = vec![None; groups.len()];
        let mut taken = vec![false; known];
        for (_, g, s) in pairs {
            if out[g].is_none() && !taken[s] {
                taken[s] = true;
                out[g] = Some(Match { speaker: s, nearest: nearest[g], how: "repris" });
            }
        }
        for (g, slot) in out.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            *slot = Some(match nearest[g] {
                Some((s, value)) if value >= SAME_SPEAKER_AGAIN => Match { speaker: s, nearest: nearest[g], how: "même voix scindée" },
                _ => {
                    self.centroids.push(groups[g].clone());
                    self.kinds.push(kinds[g]);
                    Match { speaker: self.centroids.len() - 1, nearest: nearest[g], how: "nouveau" }
                }
            });
        }
        out.into_iter().map(|m| m.expect("chaque groupe a son numéro")).collect()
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
            let sub = agglomerate(&new, &[], DISTANCE_THRESHOLD, None);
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

    /// Une réunion oubliée toute une journée : les voix sont trouvées sans comparer toutes les empreintes entre elles.
    #[test]
    fn a_very_long_meeting_is_grouped_within_the_limit() {
        let voices = [[1.0, 0.2, 0.0, 0.0, 0.1, 0.0], [0.0, 0.0, 1.0, 0.3, 0.0, 0.2], [0.0, 1.0, 0.0, 0.0, 0.9, 0.0]];
        let sources: Vec<Source> = (0..1_000).map(|i| if i % 3 == 0 { Source::Mic } else { Source::System }).collect();
        let embeddings: Vec<Vec<f32>> = (0..1_000).map(|i| around(&voices[i % 3], 0.1, i as u32)).collect();
        let labels = agglomerate_within(&embeddings, &sources, 90);
        assert_eq!(labels.iter().collect::<std::collections::HashSet<_>>().len(), 3);
        assert!((0..1_000).all(|i| labels[i] == labels[i % 3]), "chaque empreinte reste avec sa voix");
        assert_eq!(agglomerate_within(&embeddings, &sources, 1_000), agglomerate(&embeddings, &sources, DISTANCE_THRESHOLD, None));
    }

    fn around(base: &[f32], noise: f32, seed: u32) -> Vec<f32> {
        base.iter().enumerate().map(|(i, v)| v + noise * (((i as u32).wrapping_mul(2_654_435_761u32) ^ seed) % 1000) as f32 / 1000.0).collect()
    }

    #[test]
    fn an_echo_of_the_system_sound_is_dropped_but_a_person_in_the_room_stays() {
        let frames = 589;
        let active = |from: usize, to: usize| -> Vec<bool> { (0..frames).map(|i| i >= from && i < to).collect() };
        let local = |start: f64, from: usize, to: usize, embedding: Vec<f32>, source: Source| Local { window_start: start, active: active(from, to), exclusive: 4.0, embedding: Some(embedding), source };
        let distant = [1.0, 0.3, 0.0, 0.0, 0.2, 0.0];
        let room = [0.0, 0.0, 1.0, 0.4, 0.0, 0.3];
        let system = vec![local(0.0, 100, 400, distant.to_vec(), Source::System)];
        let mut mic = vec![
            // L’écho : la voix distante, un peu en retard et colorée.
            local(0.0, 106, 410, around(&distant, 0.3, 1), Source::Mic),
            // Une personne de la salle qui parle en même temps que la visio.
            local(0.0, 120, 380, room.to_vec(), Source::Mic),
            // Une voix proche de la voix distante, mais quand la visio se tait.
            local(0.0, 450, 580, around(&distant, 0.3, 2), Source::Mic),
            // L’écho vu par la fenêtre suivante (2 s plus tard) : comparé aux voix des fenêtres voisines.
            local(2.0, 0, 285, around(&distant, 0.3, 3), Source::Mic),
        ];
        assert_eq!(drop_echoes(&mut mic, &system), 2);
        assert_eq!(mic.iter().map(|l| l.embedding.is_some()).collect::<Vec<_>>(), vec![false, true, true, false]);
        // Sans son du système, rien n’est retiré.
        let mut alone = vec![local(0.0, 100, 400, distant.to_vec(), Source::Mic)];
        assert_eq!(drop_echoes(&mut alone, &[]), 0);
        assert!(alone[0].embedding.is_some());
    }

    #[test]
    fn similar_voices_are_grouped_and_distinct_ones_kept_apart() {
        let a = vec![1.0, 0.2, 0.0, 0.0, 0.0, 0.0];
        let b = vec![0.0, 0.0, 1.0, 0.3, 0.0, 0.0];
        let c = vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.4];
        let embeddings = vec![around(&a, 0.3, 1), around(&b, 0.3, 2), around(&a, 0.3, 3), around(&c, 0.3, 4), around(&b, 0.3, 5), around(&a, 0.3, 6)];
        let labels = agglomerate(&embeddings, &[], DISTANCE_THRESHOLD, None);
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
        absorb_small(&mut labels, &embeddings, &[5.0, 5.0, 6.0, 1.0], &[], MIN_SPEECH);
        assert_eq!(labels, vec![0, 0, 1, 0]);
    }

    /// Une voix fantôme de 1 s, vue par cinq fenêtres, ne compte plus pour 5 s ; une personne qui dit 3 s reste, même au
    /// tout début du son, que peu de fenêtres couvrent.
    #[test]
    fn overlapping_windows_do_not_multiply_the_speech_of_a_voice() {
        let frames = (10.0 / FRAME_STEP) as usize;
        let mut locals = Vec::new();
        let mut say = |from: f64, to: f64, embedding: [f32; 3]| {
            for start in (0..=10).map(|i| f64::from(i) * 2.0) {
                let active: Vec<bool> = (0..frames).map(|i| (from..to).contains(&(start + i as f64 * FRAME_STEP))).collect();
                let exclusive = active.iter().filter(|a| **a).count() as f32 * FRAME_STEP as f32;
                if exclusive >= 0.9 {
                    locals.push(Local { window_start: start, active, exclusive, embedding: Some(embedding.to_vec()), source: Source::Unknown });
                }
            }
        };
        say(0.0, 3.0, [0.0, 1.0, 0.0]);
        say(4.0, 14.0, [1.0, 0.0, 0.0]);
        say(14.5, 15.5, [0.3, 0.0, 1.0]);
        say(16.0, 30.0, [1.0, 0.0, 0.0]);
        let total = |voice: usize| -> f32 {
            real_speech(&locals).iter().zip(&locals).filter(|(_, l)| l.embedding.as_ref().unwrap()[voice] == 1.0).map(|(s, _)| s).sum()
        };
        assert!((total(1) - 3.0).abs() < 0.6, "{}", total(1));
        assert!((total(2) - 1.0).abs() < 0.3, "{}", total(2));
        let embeddings: Vec<Vec<f32>> = locals.iter().map(|l| l.embedding.clone().unwrap()).collect();
        let raw: Vec<f32> = locals.iter().map(|l| l.exclusive).collect();
        let voices = |speech: &[f32]| regroup(&embeddings, speech, &[], None).0.into_iter().max().unwrap() + 1;
        assert_eq!(voices(&raw), 3, "comptée plusieurs fois, la voix fantôme restait");
        assert_eq!(voices(&real_speech(&locals)), 2);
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
            source: Source::Unknown,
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
        let local = |start: f64| Local { window_start: start, active: vec![true; frames], exclusive: 9.0, embedding: None, source: Source::Unknown };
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
        Local { window_start: start, active: vec![true; frames], exclusive: 9.0, embedding: Some(around(voice, 0.2, seed)), source: Source::Unknown }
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

    #[test]
    fn a_voice_split_in_two_groups_keeps_its_tracked_number() {
        let mut tracker = Tracker { centroids: vec![vec![1.0, 0.0, 0.0, 0.0], vec![0.0, 1.0, 0.0, 0.0]], kinds: vec![Source::Unknown; 2], ..Tracker::default() };
        // Une passe scinde la voix 0 en deux groupes, à 0,72 l’un de l’autre mais tous deux à 0,9 d’elle ; une
        // troisième voix arrive.
        let a1 = vec![0.9, 0.0, 0.436, 0.0];
        let a2 = vec![0.9, 0.0, -0.218, 0.378];
        assert!(cosine(&a1, &a2) < MERGE_SIMILAR);
        assert!(cosine(&a2, &[1.0, 0.0, 0.0, 0.0]) >= SAME_SPEAKER_AGAIN);
        let stable = speakers(tracker.match_groups(&[a1, a2, vec![0.0, 0.0, 0.0, 1.0]], &[Source::Unknown; 3]));
        assert_eq!(stable, vec![0, 0, 2]);
        assert_eq!(tracker.centroids.len(), 3, "un seul nouveau numéro, pour la voix nouvelle");
    }

    #[test]
    fn a_tracked_voice_is_never_taken_across_microphone_and_system() {
        let mut tracker = Tracker { centroids: vec![vec![1.0, 0.0]], kinds: vec![Source::Mic], ..Tracker::default() };
        assert_eq!(speakers(tracker.match_groups(&[vec![1.0, 0.05]], &[Source::Unknown])), vec![0]);
        assert_eq!(speakers(tracker.match_groups(&[vec![1.0, 0.05]], &[Source::System])), vec![1]);
    }

    fn speakers(matches: Vec<Match>) -> Vec<usize> {
        matches.into_iter().map(|m| m.speaker).collect()
    }

    /// Deux voix au même micro : la première a parlé seule, puis l’autre arrive. Le locuteur suivi (moyenne des
    /// premières passes, qui mêlait un peu les deux voix) est à plus de 0,6 des deux groupes : il ne va qu’au plus
    /// proche, l’autre voix reçoit un nouveau numéro, quel que soit l’ordre des groupes.
    #[test]
    fn a_close_second_voice_on_the_same_microphone_gets_its_own_number() {
        let tracked = || Tracker { centroids: vec![vec![0.9, 0.436, 0.0]], kinds: vec![Source::Unknown], ..Tracker::default() };
        let me = vec![1.0, 0.0, 0.0];
        let other = vec![0.3, 0.954, 0.0];
        let similarity = cosine(&other, &tracked().centroids[0]);
        assert!((SAME_SPEAKER..SAME_SPEAKER_AGAIN).contains(&similarity), "{similarity}");
        let mut tracker = tracked();
        let matches = tracker.match_groups(&[me.clone(), other.clone()], &[Source::Unknown; 2]);
        assert_eq!(matches[1].how, "nouveau");
        assert_eq!(speakers(matches), vec![0, 1]);
        assert_eq!(speakers(tracked().match_groups(&[other, me], &[Source::Unknown; 2])), vec![1, 0]);
    }

    #[test]
    fn the_number_of_participants_caps_the_groups() {
        let voices: Vec<Vec<f32>> = (0..4).map(|k| (0..4).map(|i| if i == k { 1.0 } else { 0.05 }).collect()).collect();
        let embeddings: Vec<Vec<f32>> = voices.iter().flat_map(|v| [v.clone(), v.clone()]).collect();
        let count = |labels: &[usize]| labels.iter().copied().max().map_or(0, |m| m + 1);
        assert_eq!(count(&agglomerate(&embeddings, &[], DISTANCE_THRESHOLD, None)), 4);
        assert_eq!(count(&agglomerate(&embeddings, &[], DISTANCE_THRESHOLD, Some(2))), 2);
        assert_eq!(count(&agglomerate(&embeddings, &[], DISTANCE_THRESHOLD, Some(1))), 1);
        // Plus de participants que de voix : le seuil décide seul.
        assert_eq!(count(&agglomerate(&embeddings, &[], DISTANCE_THRESHOLD, Some(6))), 4);
        // Le regroupement complet aussi.
        let speech = vec![9.0; embeddings.len()];
        assert_eq!(count(&regroup(&embeddings, &speech, &[], Some(2)).0), 2);
        assert_eq!(count(&regroup(&embeddings, &speech, &[], None).0), 4);
        // Les mêmes empreintes vont toujours ensemble.
        let labels = agglomerate(&embeddings, &[], DISTANCE_THRESHOLD, Some(2));
        assert!((0..4).all(|k| labels[2 * k] == labels[2 * k + 1]));
    }

    #[test]
    fn microphone_and_system_voices_never_group_and_unknown_ones_stay_free() {
        let voice = vec![1.0, 0.1, 0.0];
        let embeddings = vec![voice.clone(), voice.clone(), voice.clone()];
        let sources = [Source::Mic, Source::System, Source::Unknown];
        let labels = agglomerate(&embeddings, &sources, DISTANCE_THRESHOLD, None);
        assert_ne!(labels[0], labels[1]);
        assert!(labels[2] == labels[0] || labels[2] == labels[1]);
        // Même pour tenir un seul participant.
        let labels = agglomerate(&embeddings, &sources, DISTANCE_THRESHOLD, Some(1));
        assert_ne!(labels[0], labels[1]);
        // Sans pistes, rien ne change.
        assert_eq!(agglomerate(&embeddings, &[], DISTANCE_THRESHOLD, None), vec![0, 0, 0]);
        // Ni la fusion des groupes proches, ni le rattachement des petits groupes ne les réunissent.
        let mut labels = vec![0, 1];
        merge_close(&mut labels, &embeddings[..2], &sources[..2]);
        assert_eq!(labels, vec![0, 1]);
        let mut labels = vec![0, 1];
        absorb_small(&mut labels, &embeddings[..2], &[9.0, 1.0], &sources[..2], MIN_SPEECH);
        assert_eq!(labels, vec![0, 1]);
    }

    /// Deux participants donnés, deux vraies voix et une empreinte isolée : elle rejoint sa voisine, et les deux
    /// participants restent deux locuteurs (avant, le nombre de participants s’appliquait aux groupes de la liaison
    /// moyenne : il réunissait les deux voix pour garder le groupe isolé, rattaché ensuite).
    #[test]
    fn stray_windows_do_not_count_as_participants() {
        let a = [1.0, 0.0, 0.0, 0.0];
        let b = [0.0, 1.0, 0.0, 0.0];
        let mut embeddings: Vec<Vec<f32>> = (0..4).map(|i| around(&a, 0.05, i)).collect();
        embeddings.extend((4..8).map(|i| around(&b, 0.05, i)));
        embeddings.push(vec![0.0, 0.0, 0.0, 1.0]);
        let mut speech = vec![9.0; 8];
        speech.push(1.0);
        let (labels, _) = regroup(&embeddings, &speech, &[], Some(2));
        assert_eq!(labels.iter().copied().max(), Some(1), "{labels:?}");
        assert!(labels[..4].iter().all(|l| *l == labels[0]) && labels[4..8].iter().all(|l| *l == labels[4]));
        assert_ne!(labels[0], labels[4]);
    }

    #[test]
    fn groups_whose_mean_voices_are_close_merge() {
        let embeddings = vec![vec![1.0, 0.0, 0.0], vec![0.9, 0.436, 0.0], vec![0.0, 0.0, 1.0]];
        // 0 et 1 : 0,9 de similarité ; 2 : une autre voix.
        let mut labels = vec![0, 1, 2];
        merge_close(&mut labels, &embeddings, &[]);
        assert_eq!(labels, vec![0, 0, 1]);
        let mut apart = vec![0, 1];
        merge_close(&mut apart, &[vec![1.0, 0.0], vec![0.5, 0.86]], &[]);
        assert_eq!(apart, vec![0, 1]);
        // Deux voix proches au même micro (0,7) ne fusionnent plus.
        let mut close = vec![0, 1];
        merge_close(&mut close, &[vec![1.0, 0.0], vec![0.7, 0.714]], &[]);
        assert_eq!(close, vec![0, 1]);
    }
}
