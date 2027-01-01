//! La boucle d’enregistrement : le son mélangé et les deux pistes s’écrivent au fil de l’eau et se découpent.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use serde_json::json;
use tokio::sync::mpsc;
use crate::kernel::contracts::user::{Activity as Signs, MeetingSign};
use crate::kernel::state::AppState;

use super::adapters::store;
use super::folder::{dir, audio_path, SAMPLE_RATE};
use super::items::Item;
use super::live::LEVEL;
use super::status::add_notice;
use super::stored::db;
use super::adapters::audio_file;
use super::{alfred, capture, cutter, diarize, echo, live};

/// Sans aucun échantillon du micro depuis ce délai, il est perdu (casque débranché, micro par défaut changé).
pub(super) const MIC_LOST: Duration = Duration::from_secs(3);

/// Un silence parfait aussi long vient d’un micro coupé ou refusé par le système, pas d’une pièce calme.
pub(super) const MIC_SILENT: u64 = SAMPLE_RATE * 10;

/// Les deux pistes, entrelacées : micro à gauche, son du système à droite.
pub(super) fn write_tracks(tracks: &mut audio_file::Writer, mic: &[f32], system: &[f32]) -> Result<(), hound::Error> {
    mic.iter().zip(system).try_for_each(|(mic, system)| tracks.write_sample(audio_file::to_i16(*mic)).and_then(|()| tracks.write_sample(audio_file::to_i16(*system))))
}

/// La boucle d’enregistrement : toutes les 100 ms, mélange, écrit et découpe. Rend à l’arrêt.
pub(super) fn record(
    state: &AppState,
    id: &str,
    mut opened: capture::Opened,
    mut cutter: cutter::Cutter,
    stop: &AtomicBool,
    chunks: &mpsc::UnboundedSender<Item>,
    control: &alfred::Control,
    settled: tokio::sync::oneshot::Sender<()>,
) -> Result<(), String> {
    let unwritable = |error: hound::Error| crate::kernel::i18n::fr(format!("écriture du son impossible : {error}"));
    let mut mix = audio_file::create(&audio_path(state, id), 1).map_err(unwritable)?;
    let mut tracks = audio_file::create(&dir(state, id).join("tracks.wav"), 2).map_err(unwritable)?;
    // Le micro sans l’écho des haut-parleurs, et le son du système au même instant, un peu en retard sur le mélange.
    let mut echo = echo::Echo::default();
    let (mut clean, mut far) = (Vec::new(), Vec::new());
    let mut total = 0u64;
    let mut last_flush = Instant::now();
    let mut last_reported_error = 0;
    // Le son du système rejoint l’enregistrement dès qu’il s’ouvre ; son absence se dit, le micro continue.
    let mut system: Option<capture::Queue> = None;
    let mut settled = Some(settled);
    let mut silent_system = 0u64;
    let (mut mic_at, mut mic_lost, mut mic_heard, mut silent_mic) = (Instant::now(), false, true, 0u64);
    let result = loop {
        std::thread::sleep(Duration::from_millis(100));
        let stopping = stop.load(Ordering::SeqCst);
        if let Some(answer) = opened.system_ready() {
            match answer {
                Ok(queue) => system = Some(queue),
                Err(reason) => add_notice(state, id, &crate::kernel::i18n::fr(format!("Son du système non enregistré ({reason}) : seul le micro l’est. {}", capture::system_help()))),
            }
            if let Some(settled) = settled.take() {
                let _ = settled.send(());
            }
        }
        let (mut mic, mut other) = capture::drain(&opened.mic, system.as_ref());
        if !mic.is_empty() || !other.is_empty() {
            // AP-185 : le gardien des verrous ne redémarre pas pendant un enregistrement qui avance.
            crate::kernel::liveness::recording_beat();
        }
        // Un micro perdu n’arrête pas la réunion : le reste s’enregistre, l’utilisateur le sait, et il se rouvre seul.
        if !mic.is_empty() {
            mic_at = Instant::now();
            if mic_lost {
                mic_lost = false;
                log::info!("Réunion {id} : le micro est revenu");
            }
        } else if mic_at.elapsed() >= MIC_LOST {
            if !mic_lost {
                mic_lost = true;
                log::warn!("Réunion {id} : le micro ne donne plus de son");
                add_notice(state, id, &crate::kernel::i18n::fr(format!("Le micro a cessé de donner du son pendant l’écoute : Alfred le rouvre dès qu’il répond. {}", capture::mic_help())));
            }
            opened.reopen_mic();
            (mic, other) = capture::drain_without_mic(system.as_ref());
        }
        silent_mic = if capture::rms(&mic) < 1e-6 { silent_mic + mic.len() as u64 } else { 0 };
        let heard = !mic_lost && silent_mic < MIC_SILENT;
        if heard != mic_heard {
            mic_heard = heard;
            state.port::<dyn Signs>().meeting(state, id, MeetingSign::Mic(heard));
        }
        // AP-13 : coupe demandée par la pastille, et silence à la place de la voix d’Alfred.
        control.tick(&mut cutter, total, &mut mic, &mut other, &mut |item| {
            let _ = chunks.send(item);
        });
        let mixed = capture::mix(&mic, &other);
        clean.clear();
        far.clear();
        echo.push(&mic, &other, &mut clean, &mut far);
        if cutter.waiting() {
            echo.hurry(&mut clean, &mut far);
        }
        let mut write = || -> Result<(), hound::Error> {
            for sample in &mixed {
                mix.write_sample(audio_file::to_i16(*sample))?;
            }
            write_tracks(&mut tracks, &clean, &far)
        };
        if let Err(error) = write() {
            break Err(format!("écriture du son impossible : {error}"));
        }
        total += mixed.len() as u64;
        if system.is_some() && capture::rms(&other) < 1e-6 {
            silent_system += mixed.len() as u64;
        }
        let done = cutter.push(&clean, &far);
        if !done.is_empty() || last_flush.elapsed() > Duration::from_secs(5) {
            // Le morceau doit être sur le disque avant que la transcription le relise.
            if let Err(error) = mix.flush().and_then(|()| tracks.flush()) {
                break Err(format!("écriture du son impossible : {error}"));
            }
            last_flush = Instant::now();
        }
        for item in done {
            let _ = chunks.send(item);
        }
        live::emit(state, LEVEL, json!({ "id": id, "mic": capture::rms(&mic), "system": capture::rms(&other), "heard": heard, "elapsedMs": total * 1000 / SAMPLE_RATE }));
        let errors = opened.errors.lock().map(|errors| errors.clone()).unwrap_or_default();
        if errors.len() > last_reported_error {
            last_reported_error = errors.len();
            log::warn!("Réunion {id} : {}", errors.join(" ; "));
        }
        if stopping {
            break Ok(());
        }
    };
    opened.stop();
    clean.clear();
    far.clear();
    echo.finish(&mut clean, &mut far);
    let written = write_tracks(&mut tracks, &clean, &far);
    let mut last = cutter.push(&clean, &far);
    last.extend(cutter.finish());
    let finalized = written.and_then(|()| mix.finalize()).and_then(|()| tracks.finalize()).map_err(|error| format!("écriture du son impossible : {error}"));
    for item in last {
        let _ = chunks.send(item);
    }
    for (from, to) in &echo.unsure {
        let _ = chunks.send(Item::Unsure { from_ms: from * 1000 / SAMPLE_RATE, to_ms: to * 1000 / SAMPLE_RATE });
    }
    control.finish(total, &mut |item| {
        let _ = chunks.send(item);
    });
    if let Ok(db) = db(state) {
        let _ = store::set_duration(&db, id, total * 1000 / SAMPLE_RATE);
    }
    diarize::journal(
        &dir(state, id),
        &format!(
            "Enregistrement : {:.0} s, son du système {}, {}. {}",
            total as f64 / SAMPLE_RATE as f64,
            if system.is_some() { "enregistré" } else { "absent" },
            format_args!(
                "écho des haut-parleurs reconnu pendant {:.1} % du temps, micro réduit à cet écho pendant {:.1} %",
                echo.on_speakers as f64 * 100.0 / echo.total.max(1) as f64,
                echo.muted as f64 * 100.0 / echo.total.max(1) as f64
            ),
            diarize::track_levels(&audio_file::read_energies(&dir(state, id).join("tracks.wav"), 0, diarize::FRAME_SAMPLES).unwrap_or_default())
        ),
    );
    // Un son du système toujours nul pendant plus d’une minute : la permission est sans doute refusée (macOS rend
    // alors du silence au lieu d’une erreur).
    if system.is_some() && total > SAMPLE_RATE * 60 && silent_system * 10 >= total * 9 {
        add_notice(state, id, crate::kernel::i18n::fr("Le son du système est resté muet : si des participants parlaient en visio, autorisez Alfred dans Réglages du système → Confidentialité et sécurité → Enregistrement de l’écran et de l’audio du système."));
    }
    result.and(finalized)
}
