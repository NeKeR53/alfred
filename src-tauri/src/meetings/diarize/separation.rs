//! Des fenêtres aux locuteurs : sources, pistes, regroupement, et le journal qui dit ce qui a été fait.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::cluster::{self, Local as LocalSpeaker};
use super::diarization::Diarization;
use super::frames::{FRAME_SAMPLES, SPAN};
use super::replies::locals_of;
use super::source::{Source, MIC, SYSTEM};
use crate::kernel::error::AppResult;
use crate::meetings::adapters::files;

/// Une voix vient du micro quand son énergie y est au moins `SOURCE_RATIO` fois celle du son du système sur les images
/// où elle parle (et l’inverse pour le son du système) ; entre les deux, sa source reste inconnue.
pub const SOURCE_RATIO: f32 = 4.0;
/// Le marquage micro / son du système est désactivé : il compare
/// des niveaux sans tenir compte du bruit de fond de chaque piste, que le son du système a presque toujours sous
/// Windows. Désactivé, toutes les sources restent inconnues et le regroupement ne sépare rien d’office. À reprendre
/// avec le plancher de bruit de chaque piste ([`track_levels`] le mesure dans le journal).
pub const SOURCES: bool = false;

/// Énergie (moyenne des carrés) sous laquelle le son du système est muet : sans lui, toutes les sources restent
/// inconnues et le regroupement ne change pas.
pub(super) const SILENT_SYSTEM: f32 = 1e-8;

/// La source de chaque fenêtre-locuteur, d’après l’énergie des deux pistes (`audio_file::read_energies`, images de
/// 270 échantillons depuis le début du son). Marquage désactivé ([`SOURCES`]), sans pistes ou sans son du système :
/// rien ne change (source inconnue).
pub fn assign_sources(locals: &mut [LocalSpeaker], energies: &[(f32, f32)]) {
    if SOURCES {
        classify_sources(locals, energies);
    } else {
        locals.iter_mut().for_each(|local| local.source = Source::Unknown);
    }
}

/// Le niveau des deux pistes, pour le journal : RMS médian et plancher de bruit (10e centile) du micro et du son du
/// système, sur les images de 270 échantillons de `tracks.wav`. Sans pistes : « pistes absentes ».
pub fn track_levels(energies: &[(f32, f32)]) -> String {
    if energies.is_empty() {
        return "pistes absentes".to_string();
    }
    let levels = |pick: fn(&(f32, f32)) -> f32| {
        let mut rms: Vec<f32> = energies.iter().map(|e| pick(e).max(0.0).sqrt()).collect();
        rms.sort_by(f32::total_cmp);
        let at = |q: f32| rms[((rms.len() - 1) as f32 * q) as usize];
        format!("RMS médian {:.4}, plancher (10e centile) {:.4}", at(0.5), at(0.1))
    };
    format!("micro : {} ; son du système : {}", levels(|e| e.0), levels(|e| e.1))
}

/// Le marquage lui-même, d’après le rapport des énergies ([`SOURCE_RATIO`]).
pub(super) fn classify_sources(locals: &mut [LocalSpeaker], energies: &[(f32, f32)]) {
    if !energies.iter().any(|(_, system)| *system > SILENT_SYSTEM) {
        locals.iter_mut().for_each(|local| local.source = Source::Unknown);
        return;
    }
    for local in locals {
        let first = (local.window_start * 16_000.0).round() as usize;
        let (mut mic, mut system) = (0f32, 0f32);
        for (i, active) in local.active.iter().enumerate() {
            if *active {
                // Même décalage que pour l’empreinte : le milieu du champ réceptif de l’image.
                if let Some((m, s)) = energies.get((first + i * FRAME_SAMPLES + 360) / FRAME_SAMPLES) {
                    mic += m;
                    system += s;
                }
            }
        }
        local.source = if mic > 0.0 && mic > SOURCE_RATIO * system {
            Source::Mic
        } else if system > 0.0 && system > SOURCE_RATIO * mic {
            Source::System
        } else {
            Source::Unknown
        };
    }
}

/// Les pistes micro / son du système d’une réunion, à côté de son son.
pub(super) fn tracks_of(wav: &Path) -> PathBuf {
    wav.with_file_name("tracks.wav")
}


/// Les fenêtres qui commencent entre `from` et `upper` (secondes), par tranches de [`SPAN`] : `channel` absent, celles
/// du son mono `wav` ; sinon celles d’une piste des pistes `wav`. `ask` calcule une tranche (le processus de
/// diarisation, ou les modèles d’un test) ; `each` reçoit la fin de chaque tranche. Rend les fenêtres-locuteurs (source
/// inconnue) et le nombre de fenêtres.
pub(super) fn windows_between(
    ask: &mut dyn FnMut(&Value) -> AppResult<Value>,
    wav: &Path,
    channel: Option<usize>,
    from: f64,
    upper: f64,
    each: &mut dyn FnMut(f64),
) -> AppResult<(Vec<LocalSpeaker>, usize)> {
    let (mut out, mut windows, mut from) = (Vec::new(), 0, from);
    while from < upper {
        let to = (from + SPAN).min(upper);
        let mut args = json!({ "wav": wav, "from": from, "to": to });
        if let Some(channel) = channel {
            args["channel"] = json!(channel);
        }
        let reply = ask(&args)?;
        windows += reply["windows"].as_array().map_or(0, Vec::len);
        out.extend(locals_of(&reply));
        each(to);
        from = to;
    }
    Ok((out, windows))
}

/// Toutes les fenêtres d’un son, jusqu’à `upper` (secondes) : avec des pistes (`stereo`), celles du son du système
/// d’abord, puis celles du micro s’il y a des voix dans la visio ; sinon celles du son mélangé `wav`. `progress` reçoit
/// la part faite, de 0 à 1, sur un son de `duration` secondes.
pub(super) fn all_windows(
    ask: &mut dyn FnMut(&Value) -> AppResult<Value>,
    wav: &Path,
    stereo: bool,
    upper: f64,
    duration: f64,
    progress: &(dyn Fn(f32) + Send + Sync),
) -> AppResult<(Vec<LocalSpeaker>, Tracks)> {
    let share = |from: f32, part: f32| move |to: f64| progress(from + part * (to / duration.max(1e-9)).min(1.0) as f32);
    if stereo {
        let tracks = tracks_of(wav);
        let (system, _) = windows_between(ask, &tracks, Some(SYSTEM), 0.0, upper, &mut share(0.0, 0.4))?;
        if system_speaks(&system) {
            let (mic, _) = windows_between(ask, &tracks, Some(MIC), 0.0, upper, &mut share(0.4, 0.6))?;
            return Ok(join_tracks(mic, system));
        }
    }
    let start = if stereo { 0.4 } else { 0.0 };
    let (mono, _) = windows_between(ask, wav, None, 0.0, upper, &mut share(start, 1.0 - start))?;
    Ok((mono, Tracks { stereo, ..Tracks::default() }))
}

/// Le son du système a des voix : au moins une de ses fenêtres-locuteurs a une empreinte. Sinon (réunion sans visio,
/// son du système muet ou refusé), les voix se séparent sur le son mélangé, comme avant les pistes.
pub fn system_speaks(system: &[LocalSpeaker]) -> bool {
    system.iter().any(|local| local.embedding.is_some())
}

/// Ce que la séparation a vu des pistes, pour le journal.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tracks {
    /// Les pistes existent (enregistrement, pas import).
    pub stereo: bool,
    /// Les voix se séparent piste par piste : le son du système a des voix.
    pub per_track: bool,
    /// Fenêtres-locuteurs du micro, dont l’écho retiré, et du son du système.
    pub mic: usize,
    pub echoes: usize,
    pub system: usize,
}

impl Tracks {
    pub fn describe(&self) -> String {
        if self.per_track {
            format!(
                "séparation par piste : micro {} fenêtres-locuteurs ({} écho retirées), son du système {}",
                self.mic, self.echoes, self.system
            )
        } else if self.stereo {
            "son mélangé (aucune voix dans le son du système)".to_string()
        } else {
            "son mélangé (pas de pistes)".to_string()
        }
    }
}

/// Les fenêtres des deux pistes réunies, sur le même axe du temps : chacune prend la source de sa piste (une voix du
/// micro et une du son du système ne se regroupent jamais), et l’écho de la visio dans le micro est retiré
/// ([`cluster::drop_echoes`]). Le micro se regroupe ensuite en autant de voix qu’il en entend : plusieurs personnes
/// peuvent parler dans la salle.
pub fn join_tracks(mut mic: Vec<LocalSpeaker>, mut system: Vec<LocalSpeaker>) -> (Vec<LocalSpeaker>, Tracks) {
    mic.iter_mut().for_each(|local| local.source = Source::Mic);
    system.iter_mut().for_each(|local| local.source = Source::System);
    let echoes = cluster::drop_echoes(&mut mic, &system);
    let tracks = Tracks { stereo: true, per_track: true, mic: mic.len(), echoes, system: system.len() };
    mic.extend(system);
    (mic, tracks)
}

/// Le nombre de locuteurs de chaque source, pour le journal : « micro 1, son du système 2 ».
pub(super) fn by_source(sources: &[Source]) -> String {
    let count = |kind: Source| sources.iter().filter(|s| **s == kind).count();
    let mut parts = vec![format!("micro {}", count(Source::Mic)), format!("son du système {}", count(Source::System))];
    if count(Source::Unknown) > 0 {
        parts.push(format!("inconnue {}", count(Source::Unknown)));
    }
    parts.join(", ")
}

/// Une séparation complète, avec ce qu’il faut pour le journal de la réunion.
pub struct Separation {
    pub diarization: Diarization,
    pub locals: usize,
    pub embeddings: usize,
    /// Groupes avant la fusion des groupes proches.
    pub groups_before: usize,
}

/// Des fenêtres aux locuteurs de la réunion : regroupement complet, au plus `max_groups` locuteurs s’il est connu.
pub fn separate(locals: Vec<LocalSpeaker>, duration: f64, max_groups: Option<usize>) -> Separation {
    let total = locals.len();
    let with: Vec<usize> = (0..locals.len()).filter(|&i| locals[i].embedding.is_some()).collect();
    if with.is_empty() {
        return Separation { diarization: Diarization::default(), locals: total, embeddings: 0, groups_before: 0 };
    }
    let embeddings: Vec<Vec<f32>> = with.iter().map(|&i| locals[i].embedding.clone().unwrap_or_default()).collect();
    let real = cluster::real_speech(&locals);
    let speech: Vec<f32> = with.iter().map(|&i| real[i]).collect();
    let sources: Vec<Source> = with.iter().map(|&i| locals[i].source).collect();
    let (labels, groups_before) = cluster::regroup(&embeddings, &speech, &sources, max_groups);
    let count = labels.iter().copied().max().map_or(0, |m| m + 1);
    let centroids = cluster::centroids(&labels, &embeddings, count);
    let kinds = cluster::group_sources(&labels, &sources, count);
    let mut labelled: Vec<(LocalSpeaker, Option<usize>)> = locals.into_iter().map(|local| (local, None)).collect();
    for (&i, &label) in with.iter().zip(&labels) {
        labelled[i].1 = Some(label);
    }
    let mut turns = cluster::turns(&labelled, count, duration);
    // Locuteurs numérotés dans l’ordre où ils prennent la parole ; ceux qui n’ont aucun tour disparaissent.
    let mut order: Vec<usize> = Vec::new();
    for turn in &turns {
        if !order.contains(&turn.speaker) {
            order.push(turn.speaker);
        }
    }
    for turn in &mut turns {
        turn.speaker = order.iter().position(|s| *s == turn.speaker).unwrap_or(0);
    }
    Separation {
        diarization: Diarization { turns, embeddings: order.iter().map(|&s| centroids[s].clone()).collect(), sources: order.iter().map(|&s| kinds[s]).collect() },
        locals: total,
        embeddings: with.len(),
        groups_before,
    }
}

/// Des fenêtres aux locuteurs de la réunion. Rend les tours et l’empreinte moyenne de chaque locuteur.
#[cfg(test)]
pub fn assemble(locals: Vec<LocalSpeaker>, duration: f64, max_groups: Option<usize>) -> Diarization {
    separate(locals, duration, max_groups).diarization
}

/// Ajoute une ligne horodatée au journal de la séparation des voix de la réunion (`separation.log`, dans son
/// dossier) : ce qu’on relit pour comprendre une séparation ratée, sur un autre poste. Une écriture qui échoue est
/// seulement signalée dans le journal d’Alfred.
pub fn journal(dir: &Path, line: &str) {
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    if let Err(error) = files::append_line(&dir.join("separation.log"), &format!("{stamp} {line}")) {
        log::warn!("Journal de la séparation des voix non écrit ({}) : {error}", dir.display());
    }
}

/// La ligne du journal d’une séparation complète : locuteurs, temps de parole et source de chacun.
pub(super) fn journal_separation(dir: &Path, what: &str, separation: &Separation, max_groups: Option<usize>, elapsed: std::time::Duration, levels: &str, tracks: &Tracks) {
    let count = separation.diarization.embeddings.len();
    let mut speech = vec![0f64; count];
    for turn in &separation.diarization.turns {
        if let Some(total) = speech.get_mut(turn.speaker) {
            *total += turn.end - turn.start;
        }
    }
    let speakers: Vec<String> = (0..count)
        .map(|s| format!("locuteur {} : {:.1} s, {}", s + 1, speech[s], separation.diarization.sources.get(s).copied().unwrap_or_default().label()))
        .collect();
    journal(
        dir,
        &format!(
            "{what} : {} fenêtres-locuteurs, {} empreintes, {} groupes avant fusion, {count} locuteurs (participants : {}), calcul {:.1} s. {}, locuteurs par source : {}. Pistes : {levels}. {}. Similarité des empreintes moyennes : {}",
            separation.locals,
            separation.embeddings,
            separation.groups_before,
            max_groups.map_or("inconnu".to_string(), |m| m.to_string()),
            elapsed.as_secs_f64(),
            tracks.describe(),
            by_source(&separation.diarization.sources),
            speakers.join(" ; "),
            similarities(&separation.diarization.embeddings)
        ),
    );
}

/// La similarité cosinus de chaque paire d’empreintes moyennes, pour le journal : « 1-2 0.31, 1-3 0.12, … ».
pub fn similarities(embeddings: &[Vec<f32>]) -> String {
    let mut pairs = Vec::new();
    for (i, a) in embeddings.iter().enumerate() {
        for (j, b) in embeddings.iter().enumerate().skip(i + 1) {
            pairs.push(format!("{}-{} {:.2}", i + 1, j + 1, cluster::cosine(a, b)));
        }
    }
    if pairs.is_empty() {
        "aucune paire".to_string()
    } else {
        pairs.join(", ")
    }
}
