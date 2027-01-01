//! La séparation des voix pendant l’enregistrement, puis sa passe finale.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::cluster::{self, Local as LocalSpeaker};
use super::diarization::Diarization;
use super::process::{call, engine_of, listen_with};
use super::frames::{FRAME_SAMPLES, STEP, WINDOW};
use super::listen::{self, journal_voices, whole, Ask};
use super::models::Engine;
use super::separation::{assign_sources, by_source, join_tracks, journal, journal_separation, separate, similarities, system_speaks, track_levels, tracks_of, windows_between, Tracks};
use super::source::{Source, MIC, SYSTEM};
use crate::kernel::error::AppResult;
use crate::kernel::state::AppState;
use crate::meetings::adapters::audio_file;

/// La séparation des voix pendant l’enregistrement, avec le moteur choisi au début de la réunion.
pub enum Live {
    Voices(Box<listen::Voices>),
    Windows(Box<LiveWindows>),
}

impl Live {
    pub fn new(state: Arc<AppState>, wav: PathBuf) -> Self {
        if engine_of(&state) == Some(Engine::Voices) {
            Live::Voices(Box::new(listen_with(state, wav)))
        } else {
            Live::Windows(Box::new(LiveWindows::with(Box::new(move |args: &Value| call(&state, Engine::Windows, args)), wav)))
        }
    }

    /// Le nombre de participants, s’il est connu : la séparation ne rend pas plus de locuteurs.
    pub fn set_participants(&mut self, participants: Option<usize>) {
        match self {
            Live::Voices(voices) => voices.max_voices = participants,
            Live::Windows(windows) => windows.tracker.max_groups = participants,
        }
    }

    /// Une passe, sur ce fil (bloquant). Rend `None` quand il n’y a rien de neuf.
    pub fn advance(&mut self) -> AppResult<Option<Diarization>> {
        match self {
            Live::Voices(voices) => {
                let started = std::time::Instant::now();
                if !voices.advance(false, &|_| {})? {
                    return Ok(None);
                }
                let diarization = voices.diarization()?;
                journal_voices(voices, "Passe en direct", started);
                Ok(Some(diarization))
            }
            Live::Windows(windows) => windows.advance(false),
        }
    }

    /// La séparation finale. Seul le son pas encore entendu se calcule.
    pub fn finish(self) -> AppResult<Diarization> {
        match self {
            Live::Voices(mut voices) => whole(&mut voices, "Séparation finale", &|_| {}),
            Live::Windows(windows) => windows.finish(),
        }
    }
}

/// La séparation d’avant pendant l’enregistrement : chaque passe calcule les fenêtres complètes du son écrit
/// depuis la précédente, puis regroupe tout ce qui a été vu ([`cluster::Tracker`], numéros stables). À l’arrêt,
/// [`LiveWindows::finish`] calcule les dernières fenêtres puis regroupe toutes les fenêtres à neuf : la séparation finale ne
/// recalcule aucune empreinte, mais ne garde rien des erreurs des passes en direct.
pub struct LiveWindows {
    /// Calcule une tranche de fenêtres : le processus de diarisation (ou les modèles d’un essai).
    pub(super) ask: Ask,
    pub(super) wav: PathBuf,
    /// Début de la prochaine fenêtre à calculer, en secondes.
    pub(super) next: f64,
    pub(super) tracker: cluster::Tracker,
    /// Énergie du micro et du son du système, image par image, lue au fil de l’eau dans `tracks.wav`.
    pub(super) energies: Vec<(f32, f32)>,
    /// Toutes les fenêtres-locuteurs du son du système : l’écho du micro se reconnaît contre elles.
    pub(super) system: Vec<LocalSpeaker>,
    /// Ce que la séparation a vu des pistes. Tant que le son du système n’a pas de voix, les voix se séparent sur le
    /// son mélangé ; dès qu’il en a, le micro est calculé depuis le début et les voix se séparent par piste.
    pub(super) tracks: Tracks,
}

impl LiveWindows {
    pub(super) fn with(ask: Ask, wav: PathBuf) -> Self {
        Self { ask, wav, next: 0.0, tracker: cluster::Tracker::default(), energies: Vec::new(), system: Vec::new(), tracks: Tracks::default() }
    }

    pub(super) fn dir(&self) -> PathBuf {
        self.wav.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// Calcule les fenêtres complètes encore à faire, puis la source de chacune. Rend le nombre de fenêtres calculées.
    pub(super) fn compute(&mut self, finished: bool) -> AppResult<usize> {
        let tracks = tracks_of(&self.wav);
        let stereo = audio_file::track_samples(&tracks) > 0;
        // Les pistes sont écrites en même temps que le son mélangé : on s’arrête au plus court des deux.
        let samples = audio_file::samples(&self.wav);
        let samples = if stereo { samples.min(audio_file::track_samples(&tracks)) } else { samples };
        let duration = samples as f64 / 16_000.0;
        // Une fenêtre ne se calcule qu’entière : elle commence au plus tard à `duration - WINDOW`.
        let upper = if finished { (duration - WINDOW).max(0.0) + STEP } else { duration - WINDOW + 1e-6 };
        if self.next >= upper {
            if finished {
                self.read_energies();
            }
            return Ok(0);
        }
        let (from, dir) = (self.next, self.dir());
        let ask = &mut *self.ask;
        self.tracks.stereo = stereo;
        let windows = if !stereo {
            let (mono, windows) = windows_between(&mut *ask, &self.wav, None, from, upper, &mut |_| {})?;
            self.tracker.add(mono);
            windows
        } else {
            let (mut system, windows) = windows_between(&mut *ask, &tracks, Some(SYSTEM), from, upper, &mut |_| {})?;
            system.iter_mut().for_each(|local| local.source = Source::System);
            self.system.extend(system.iter().cloned());
            if self.tracks.per_track {
                let (mut mic, _) = windows_between(&mut *ask, &tracks, Some(MIC), from, upper, &mut |_| {})?;
                mic.iter_mut().for_each(|local| local.source = Source::Mic);
                // L’écho se reconnaît contre le son du système de ce moment, fenêtres d’avant comprises.
                let near = self.system.partition_point(|local| local.window_start < from - 2.0 * WINDOW);
                self.tracks.echoes += cluster::drop_echoes(&mut mic, &self.system[near..]);
                self.tracks.mic += mic.len();
                self.tracks.system += system.len();
                self.tracker.add(mic);
                self.tracker.add(system);
            } else if system_speaks(&self.system) {
                // Les premières voix de la visio : le micro est calculé depuis le début, et toutes les fenêtres sont
                // remplacées par celles des deux pistes.
                let started = std::time::Instant::now();
                let (mic, mic_windows) = windows_between(&mut *ask, &tracks, Some(MIC), 0.0, upper, &mut |_| {})?;
                let (joined, counts) = join_tracks(mic, self.system.clone());
                self.tracks = counts;
                self.tracker.replace(joined);
                journal(
                    &dir,
                    &format!(
                        "Voix dans le son du système à {duration:.0} s : séparation par piste, micro calculé depuis le début ({mic_windows} fenêtres, {:.1} s)",
                        started.elapsed().as_secs_f64()
                    ),
                );
            } else {
                let (mono, _) = windows_between(&mut *ask, &self.wav, None, from, upper, &mut |_| {})?;
                self.tracker.add(mono);
            }
            windows
        };
        self.next = upper;
        self.read_energies();
        Ok(windows)
    }

    /// Lit la suite de l’énergie des pistes (journal) ; sur le son mélangé, la source de chaque fenêtre en dépend.
    pub(super) fn read_energies(&mut self) {
        let read = audio_file::read_energies(&tracks_of(&self.wav), self.energies.len() as u64, FRAME_SAMPLES).unwrap_or_default();
        self.energies.extend(read);
        if !self.tracks.per_track {
            // Toutes les fenêtres : le son du système a pu commencer après les premières.
            assign_sources(self.tracker.locals_mut(), &self.energies);
        }
    }

    /// Une passe, sur ce fil (bloquant). `finished` : le son est complet, les dernières fenêtres sont complétées de
    /// silence comme dans la séparation d’une réunion terminée. Rend `None` quand aucune fenêtre n’est neuve.
    pub fn advance(&mut self, finished: bool) -> AppResult<Option<Diarization>> {
        let started = std::time::Instant::now();
        let windows = self.compute(finished)?;
        if windows == 0 && !finished {
            return Ok(None);
        }
        let duration = audio_file::samples(&self.wav) as f64 / 16_000.0;
        let diarization = self.tracker.diarize(duration);
        let sources = self.tracker.locals_mut().iter().fold([0usize; 3], |mut count, local| {
            count[local.source as usize] += 1;
            count
        });
        let pass = &self.tracker.last;
        journal(
            &self.dir(),
            &format!(
                "Passe en direct à {duration:.0} s : {windows} fenêtres calculées, {} empreintes, {} groupes avant fusion, {} après, {} numéros suivis ({} nouveaux), participants : {}, sources (inconnue/micro/système) {}/{}/{}, calcul {:.1} s. {}, locuteurs suivis par source : {}. Pistes : {}. Groupes : {}. Similarité des locuteurs suivis : {}",
                pass.embeddings,
                pass.groups_before,
                pass.groups_after,
                pass.tracked,
                pass.created,
                self.tracker.max_groups.map_or("inconnu".to_string(), |m| m.to_string()),
                sources[0],
                sources[1],
                sources[2],
                started.elapsed().as_secs_f64(),
                self.tracks.describe(),
                by_source(self.tracker.kinds()),
                track_levels(&self.energies),
                pass.matches.iter().enumerate().map(|(g, m)| m.describe(g)).collect::<Vec<_>>().join(" ; "),
                similarities(&diarization.embeddings)
            ),
        );
        Ok(Some(diarization))
    }

    /// La séparation finale : les dernières fenêtres, puis un regroupement complet et neuf de toutes les fenêtres de
    /// la réunion (les numéros changent ; les noms donnés suivent leur voix, voir `apply_diarization`).
    pub fn finish(mut self) -> AppResult<Diarization> {
        let started = std::time::Instant::now();
        self.compute(true)?;
        let duration = audio_file::samples(&self.wav) as f64 / 16_000.0;
        let dir = self.dir();
        let participants = self.tracker.max_groups;
        let separation = separate(self.tracker.into_locals(), duration, participants);
        let levels = track_levels(&self.energies);
        journal_separation(&dir, "Séparation finale", &separation, participants, started.elapsed(), &levels, &self.tracks);
        Ok(separation.diarization)
    }
}
