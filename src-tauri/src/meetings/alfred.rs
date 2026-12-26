//! Alfred répond en réunion (AP-13, `docs/agents-et-pastille.md`) : ce que l’enregistrement d’une réunion fait pour
//! lui.
//!
//! - **Coupe** ([`recent`]) : à l’appui du raccourci, l’enregistreur coupe le morceau en cours ; la transcription le
//!   traite, puis prévient (`Item::Mark`). Alfred lit alors les dernières secondes transcrites, la question comprise.
//! - **Masque** ([`mask_begin`], [`mask_voiced`], [`mask_end`]) : de « Dire » à [`TAIL_MS`] après la fin de la voix,
//!   l’enregistreur écrit du silence à la place du micro et du son du système. La voix d’Alfred revient par le casque
//!   (son du système) et, sans casque, par le micro : elle n’est ni transcrite ni séparée comme une voix inconnue.
//! - **Dictée à Alfred** ([`dictation`]) : ce que l’utilisateur dit à Alfred n’est pas de la réunion. Le micro seul est
//!   écrit en silence ; le son du système continue, avec ce que disent les autres.
//! - **Passage d’Alfred** : la réponse dite entre au compte rendu en texte, à l’instant où la voix a commencé, au nom
//!   d’Alfred : le locuteur réservé [`ALFRED_SPEAKER`], que la séparation des voix garde et ne renomme jamais.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::oneshot;

use super::chunker::Chunk;
use super::cutter::Cutter;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::voice::vad::{Endpointer, Endpointing, VadEvent};

/// Locuteur réservé d’Alfred dans le compte rendu.
pub const ALFRED_SPEAKER: i64 = -1;
/// Le nom d’Alfred dans le compte rendu.
pub const ALFRED_NAME: &str = "Alfred";
/// Le masque dure encore ce temps après la fin de la voix : sa fin peut encore sonner dans la pièce.
pub const TAIL_MS: u64 = 300;
const RATE: u64 = 16_000;

/// Ce que la transcription d’une réunion reçoit, dans l’ordre.
pub enum Item {
    /// Un morceau de son à transcrire.
    Audio(Chunk),
    /// Tout ce qui précède est traité : prévenir celui qui a demandé la coupe.
    Mark(oneshot::Sender<()>),
    /// L’écho a été reconnu après ce son : les passages du micro qui répètent la visio s’y retirent.
    Unsure { from_ms: u64, to_ms: u64 },
    /// La réponse dite par Alfred, à écrire en son nom.
    Said { start_ms: u64, end_ms: u64, text: String },
}

impl From<Chunk> for Item {
    fn from(chunk: Chunk) -> Self {
        Item::Audio(chunk)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mask {
    Off,
    /// « Dire » : le masque s’ouvre à la prochaine ronde de l’enregistreur.
    Wanted { text: String },
    /// Silence écrit ; `voice_at` : où la voix a commencé (échantillons depuis le début).
    On { text: String, voice_at: Option<u64> },
    /// La voix a fini ; le silence court jusqu’à `until`, puis le passage d’Alfred part.
    Ending { text: String, voice_at: Option<u64>, end: u64, until: u64 },
}

/// Le lien entre la pastille et l’enregistreur de la réunion en cours.
pub struct Control {
    flush: Mutex<Option<oneshot::Sender<()>>>,
    mask: Mutex<Mask>,
    /// Échantillons enregistrés.
    elapsed: std::sync::atomic::AtomicU64,
    /// Au casque, pendant la conversation continue : le micro reste entendu, et parler coupe la voix d’Alfred.
    hears_user: std::sync::atomic::AtomicBool,
    barge: Mutex<Option<(Endpointer, oneshot::Sender<()>)>>,
    /// L’utilisateur parle à Alfred.
    dictation: Mutex<Dictation>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Dictation {
    on: bool,
    /// Le silence du micro court jusque-là (échantillons).
    until: u64,
    /// Où la dernière dictée a commencé.
    began: Option<u64>,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            flush: Mutex::new(None),
            mask: Mutex::new(Mask::Off),
            elapsed: std::sync::atomic::AtomicU64::new(0),
            hears_user: std::sync::atomic::AtomicBool::new(false),
            barge: Mutex::new(None),
            dictation: Mutex::default(),
        }
    }
}

impl Control {
    fn mask(&self) -> std::sync::MutexGuard<'_, Mask> {
        self.mask.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn elapsed(&self) -> u64 {
        self.elapsed.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Une ronde de l’enregistreur, avant le mélange : coupe demandée, masque (le son devient silence). `total` :
    /// échantillons déjà reçus avant cette ronde. Une coupe tombe là : le découpeur, en retard sur le micro, la fait
    /// quand il y arrive.
    pub fn tick(&self, cutter: &mut Cutter, total: u64, mic: &mut [f32], system: &mut [f32], send: &mut dyn FnMut(Item)) {
        self.elapsed.store(total, std::sync::atomic::Ordering::SeqCst);
        let flush = self.flush.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(done) = flush {
            cutter.cut_at(total, Some(done));
        }
        let mut mask = self.mask();
        let masked = match &*mask {
            Mask::Off => false,
            Mask::Wanted { text } => {
                // Le morceau en cours part avant le masque : rien d’antérieur ne viendra après le passage d’Alfred.
                cutter.cut_at(total, None);
                *mask = Mask::On { text: text.clone(), voice_at: None };
                true
            }
            Mask::On { .. } => true,
            Mask::Ending { text, voice_at, end, until } => {
                if total >= *until {
                    if let Some(at) = voice_at {
                        send(Item::Said { start_ms: at * 1_000 / RATE, end_ms: (*end).max(*at) * 1_000 / RATE, text: text.clone() });
                    }
                    *mask = Mask::Off;
                }
                true
            }
        };
        if masked {
            if self.hears_user.load(std::sync::atomic::Ordering::SeqCst) {
                self.watch_barge(mic);
            } else {
                mic.fill(0.0);
            }
            system.fill(0.0);
        }
        let dictation = *self.dictation();
        if dictation.on || total < dictation.until {
            mic.fill(0.0);
        }
    }

    fn watch_barge(&self, mic: &[f32]) {
        let mut barge = self.barge.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if barge.as_mut().is_some_and(|(vad, _)| vad.push(mic).contains(&VadEvent::Started)) {
            if let Some((_, told)) = barge.take() {
                let _ = told.send(());
            }
        }
    }

    fn dictation(&self) -> std::sync::MutexGuard<'_, Dictation> {
        self.dictation.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn dictate(&self, on: bool) {
        let at = self.elapsed();
        let mut dictation = self.dictation();
        if dictation.on == on {
            return;
        }
        *dictation = match on {
            true => Dictation { on, until: 0, began: Some(at) },
            false => Dictation { on, until: at + TAIL_MS * RATE / 1_000, began: dictation.began },
        };
    }

    /// Fin de l’enregistrement : un passage d’Alfred commencé part quand même.
    pub fn finish(&self, total: u64, send: &mut dyn FnMut(Item)) {
        let mut mask = self.mask();
        if let Mask::On { text, voice_at: Some(at) } | Mask::Ending { text, voice_at: Some(at), .. } = &*mask {
            send(Item::Said { start_ms: at * 1_000 / RATE, end_ms: total.max(*at) * 1_000 / RATE, text: text.clone() });
        }
        *mask = Mask::Off;
        if let Some(done) = self.flush.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            send(Item::Mark(done));
        }
    }
}

static CURRENT: Mutex<Option<(String, String, Arc<Control>)>> = Mutex::new(None);

fn current() -> Option<(String, String, Arc<Control>)> {
    CURRENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// L’enregistrement commence : son lien avec la pastille.
pub fn started(id: &str, title: &str) -> Arc<Control> {
    let control = Arc::new(Control::default());
    *CURRENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((id.to_string(), title.to_string(), control.clone()));
    control
}

/// L’enregistrement est fini.
pub fn ended(id: &str) {
    let mut slot = CURRENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.as_ref().is_some_and(|(current, _, _)| current == id) {
        *slot = None;
    }
}

/// L’utilisateur commence ou finit de parler à Alfred : son micro est écrit en silence pendant ce temps. Sans réunion, rien.
pub fn dictation(on: bool) {
    if let Some((_, _, control)) = current() {
        control.dictate(on);
    }
}

/// La réunion qui s’enregistre, et où elle en est (ms).
pub fn now() -> Option<(String, u64)> {
    current().map(|(id, _, control)| (id, control.elapsed() * 1_000 / RATE))
}

/// Où en est l’écoute de cette réunion, et quand l’utilisateur a parlé à Alfred pour la dernière fois (ms). `None` : elle ne
/// s’enregistre pas.
pub fn heard_until(meeting: &str) -> Option<(u64, Option<u64>)> {
    let (_, _, control) = current().filter(|(id, _, _)| id == meeting)?;
    let ms = |samples: u64| samples * 1_000 / RATE;
    let began = control.dictation().began;
    Some((ms(control.elapsed()), began.map(ms)))
}

/// Une réunion s’enregistre-t-elle ?
pub fn recording() -> bool {
    current().is_some()
}

fn no_meeting() -> AppError {
    AppError::new("Aucune réunion n’est enregistrée dans Alfred : lancez l’enregistrement de la réunion, puis réessayez.")
}

/// Les dernières secondes d’une réunion, pour l’agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub meeting: String,
    pub title: String,
    /// Une ligne par passage : `[mm:ss] Nom : texte` (`?` sans nom).
    pub transcript: String,
    pub passages: usize,
    /// La transcription a rattrapé la coupe (sinon, la question n’est peut-être pas encore transcrite).
    pub complete: bool,
}

fn clock(ms: u64) -> String {
    format!("{:02}:{:02}", ms / 60_000, ms / 1_000 % 60)
}

/// Les passages de la réunion qui finissent après `since_ms`.
pub fn read_recent(db: &rusqlite::Connection, meeting: &str, since_ms: u64) -> AppResult<(String, usize)> {
    let names: std::collections::HashMap<i64, String> = super::store::speakers(db, meeting)?
        .into_iter()
        .filter(|speaker| speaker["named"].as_bool() == Some(true))
        .filter_map(|speaker| Some((speaker["speaker"].as_i64()?, speaker["name"].as_str()?.to_string())))
        .collect();
    let lines: Vec<String> = super::store::segments(db, meeting)?
        .iter()
        .filter(|segment| segment["endMs"].as_u64().unwrap_or(0) >= since_ms)
        .map(|segment| {
            let who = segment["speaker"].as_i64().and_then(|speaker| names.get(&speaker)).map_or("?", String::as_str);
            format!("[{}] {who} : {}", clock(segment["startMs"].as_u64().unwrap_or(0)), segment["text"].as_str().unwrap_or_default())
        })
        .collect();
    Ok((lines.join("\n"), lines.len()))
}

/// Coupe le morceau en cours, attend sa transcription (`wait` au plus), puis lit les `window` dernières secondes.
pub async fn recent(state: &Arc<AppState>, window: Duration, wait: Duration) -> AppResult<Recent> {
    let (meeting, title, control) = current().ok_or_else(no_meeting)?;
    let (done, transcribed) = oneshot::channel();
    *control.flush.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(done);
    let complete = matches!(tokio::time::timeout(wait, transcribed).await, Ok(Ok(())));
    let since_ms = (control.elapsed() * 1_000 / RATE).saturating_sub(window.as_millis() as u64);
    let (transcript, passages) = {
        let state = state.clone();
        let meeting = meeting.clone();
        tokio::task::spawn_blocking(move || -> AppResult<(String, usize)> {
            let db = state.app_db.lock().map_err(|_| AppError::new("La base d’Alfred est indisponible."))?;
            read_recent(&db, &meeting, since_ms)
        })
        .await
        .map_err(|_| AppError::new("Réunions indisponibles."))??
    };
    Ok(Recent { meeting, title, transcript, passages, complete })
}

/// « Dire » : le masque s’ouvre, avec le texte qui sera écrit au nom d’Alfred.
pub fn mask_begin(text: &str) -> AppResult<()> {
    mask(text, false)
}

/// La conversation continue au casque : la voix d’Alfred ne vient que par le son du système, le micro reste entendu.
/// Rend de quoi apprendre que l’utilisateur parle par-dessus.
pub fn mask_headset(text: &str) -> AppResult<oneshot::Receiver<()>> {
    let (_, _, control) = current().ok_or_else(no_meeting)?;
    let (told, spoke) = oneshot::channel();
    let endpointing = Endpointing { end_silence_ms: 900, idle_ms: u32::MAX };
    *control.barge.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((Endpointer::new(endpointing), told));
    mask(text, true)?;
    Ok(spoke)
}

fn mask(text: &str, hears_user: bool) -> AppResult<()> {
    let (_, _, control) = current().ok_or_else(no_meeting)?;
    control.hears_user.store(hears_user, std::sync::atomic::Ordering::SeqCst);
    *control.mask() = Mask::Wanted { text: text.to_string() };
    Ok(())
}

/// La voix d’Alfred se fait entendre : le passage commence ici.
pub fn mask_voiced() {
    let Some((_, _, control)) = current() else { return };
    let at = control.elapsed();
    let mut mask = control.mask();
    match &mut *mask {
        Mask::On { voice_at, .. } if voice_at.is_none() => *voice_at = Some(at),
        // La voix part avant la première ronde du masque : il s’ouvre ici.
        Mask::Wanted { text } => *mask = Mask::On { text: text.clone(), voice_at: Some(at) },
        _ => {}
    }
}

/// La voix est finie (ou coupée, ou jamais partie) : le silence court encore [`TAIL_MS`], puis l’enregistreur reprend.
pub fn mask_end() {
    let Some((_, _, control)) = current() else { return };
    control.barge.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    let end = control.elapsed();
    let mut mask = control.mask();
    *mask = match &*mask {
        Mask::On { text, voice_at } => Mask::Ending { text: text.clone(), voice_at: *voice_at, end, until: end + TAIL_MS * RATE / 1_000 },
        // Annulé avant la première ronde : rien n’a été masqué.
        Mask::Wanted { .. } | Mask::Off => Mask::Off,
        ending @ Mask::Ending { .. } => ending.clone(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(samples: usize) -> Vec<f32> {
        (0..samples).map(|i| 0.2 * (i as f32 * 0.07).sin()).collect()
    }

    /// Fait tourner l’enregistreur par rondes de 100 ms : rend les éléments envoyés et le son écrit.
    struct Recorder {
        control: Control,
        cutter: Cutter,
        total: u64,
        sent: Vec<String>,
        said: Vec<(u64, u64, String)>,
        written: Vec<f32>,
    }

    impl Recorder {
        fn new() -> Self {
            Self { control: Control::default(), cutter: Cutter::default(), total: 0, sent: Vec::new(), said: Vec::new(), written: Vec::new() }
        }

        fn round(&mut self, loud: bool) {
            let mut mic = if loud { tone(1_600) } else { vec![0.0005; 1_600] };
            let mut system = tone(1_600);
            let Self { control, cutter, sent, said, .. } = self;
            let mut receive = |item| match item {
                Item::Audio(chunk) => sent.push(format!("piste {} {}-{}", chunk.track.unwrap(), chunk.start, chunk.end)),
                Item::Mark(done) => {
                    let _ = done.send(());
                    sent.push("mark".into());
                }
                Item::Said { start_ms, end_ms, text } => said.push((start_ms, end_ms, text)),
                Item::Unsure { .. } => {}
            };
            control.tick(cutter, self.total, &mut mic, &mut system, &mut receive);
            cutter.push(&mic, &system).into_iter().for_each(&mut receive);
            let mixed: Vec<f32> = mic.iter().zip(&system).map(|(a, b)| a + b).collect();
            self.written.extend(mixed);
            self.total += 1_600;
        }
    }

    #[test]
    fn a_flush_cuts_the_running_chunk_then_marks_it() {
        let mut recorder = Recorder::new();
        for _ in 0..20 {
            recorder.round(true);
        }
        assert!(recorder.sent.is_empty(), "2 s de parole sans silence : rien n’est encore coupé");
        let (done, mut transcribed) = oneshot::channel();
        *recorder.control.flush.lock().unwrap() = Some(done);
        recorder.round(true);
        assert_eq!(recorder.sent, ["piste 0 0-33600", "piste 1 0-33600", "mark"], "le morceau en cours part, puis la marque");
        assert!(transcribed.try_recv().is_ok());
    }

    #[test]
    fn alfreds_voice_is_written_as_silence_and_his_reply_as_text() {
        let mut recorder = Recorder::new();
        for _ in 0..10 {
            recorder.round(true);
        }
        *recorder.control.mask() = Mask::Wanted { text: "Ici Alfred. La livraison est le 15 janvier.".into() };
        recorder.round(true);
        assert_eq!(recorder.sent, ["piste 0 0-17280", "piste 1 0-17280"], "le morceau en cours part avant le masque");
        // La voix commence une ronde plus tard et dure 1 s.
        let voice_at = recorder.total;
        *recorder.control.mask() = Mask::On { text: "Ici Alfred. La livraison est le 15 janvier.".into(), voice_at: Some(voice_at) };
        for _ in 0..10 {
            recorder.round(true);
        }
        let end = recorder.total;
        *recorder.control.mask() = Mask::Ending {
            text: "Ici Alfred. La livraison est le 15 janvier.".into(),
            voice_at: Some(voice_at),
            end,
            until: end + TAIL_MS * RATE / 1_000,
        };
        for _ in 0..5 {
            recorder.round(true);
        }
        // Du masque à la fin de la traîne, rien que du silence : ni micro ni son du système.
        let masked = &recorder.written[16_000..(end as usize + 3 * 1_600)];
        assert!(masked.iter().all(|sample| *sample == 0.0), "la voix d’Alfred n’est pas enregistrée");
        assert_eq!(recorder.said, [(1_100, 2_100, "Ici Alfred. La livraison est le 15 janvier.".to_string())]);
        // Après la traîne, le son revient.
        assert!(recorder.written[recorder.written.len() - 100..].iter().any(|sample| *sample != 0.0));
        assert_eq!(*recorder.control.mask(), Mask::Off);
    }

    /// Ce que l’utilisateur dit à Alfred n’entre pas dans la réunion ; les autres participants, oui.
    #[test]
    fn a_dictation_silences_the_microphone_only() {
        let mut recorder = Recorder::new();
        recorder.round(true);
        recorder.control.dictate(true);
        let (mut mic, mut system) = (tone(1_600), tone(1_600));
        recorder.control.tick(&mut recorder.cutter, recorder.total, &mut mic, &mut system, &mut |_| {});
        assert!(mic.iter().all(|sample| *sample == 0.0) && system.iter().any(|sample| *sample != 0.0));
        // La fin du mot sonne encore : la traîne se tait aussi, puis le micro revient.
        recorder.control.dictate(false);
        for (after, silent) in [(1_600, true), (TAIL_MS * RATE / 1_000 + 1_600, false)] {
            let (mut mic, mut system) = (tone(1_600), tone(1_600));
            recorder.control.tick(&mut recorder.cutter, recorder.total + after, &mut mic, &mut system, &mut |_| {});
            assert_eq!(mic.iter().all(|sample| *sample == 0.0), silent, "{after}");
        }
        assert_eq!(recorder.control.dictation().began, Some(0));
    }

    #[test]
    fn a_cancelled_answer_writes_nothing_in_alfreds_name() {
        let mut recorder = Recorder::new();
        recorder.round(true);
        *recorder.control.mask() = Mask::Wanted { text: "Ici Alfred.".into() };
        recorder.round(true);
        // Annulé avant la voix : la traîne passe, aucun passage d’Alfred.
        let end = recorder.total;
        *recorder.control.mask() = Mask::Ending { text: "Ici Alfred.".into(), voice_at: None, end, until: end };
        recorder.round(true);
        assert!(recorder.said.is_empty());
        assert_eq!(*recorder.control.mask(), Mask::Off);
        // Une voix commencée quand l’enregistrement s’arrête est écrite quand même.
        *recorder.control.mask() = Mask::On { text: "Ici Alfred.".into(), voice_at: Some(16_000) };
        let mut said = Vec::new();
        recorder.control.finish(32_000, &mut |item| {
            if let Item::Said { start_ms, end_ms, .. } = item {
                said.push((start_ms, end_ms));
            }
        });
        assert_eq!(said, [(1_000, 2_000)]);
    }

    #[test]
    fn the_api_follows_the_recording() {
        // Sans réunion, le masque et la lecture sont refusés.
        assert!(mask_begin("Ici Alfred.").is_err());
        let control = started("r-alfred", "Point d’équipe");
        assert!(recording());
        control.elapsed.store(16_000, std::sync::atomic::Ordering::SeqCst);
        mask_begin("Ici Alfred.").unwrap();
        mask_voiced();
        assert_eq!(*control.mask(), Mask::On { text: "Ici Alfred.".into(), voice_at: Some(16_000) });
        control.elapsed.store(32_000, std::sync::atomic::Ordering::SeqCst);
        mask_end();
        assert_eq!(*control.mask(), Mask::Ending { text: "Ici Alfred.".into(), voice_at: Some(16_000), end: 32_000, until: 32_000 + 4_800 });
        ended("r-alfred");
        assert!(!recording());
    }
}
