//! La bibliothèque de voix (AP-169) : des voix enregistrées ou importées, qu’Alfred imite avec Qwen3-TTS.
//!
//! Chaque voix est un fichier `voices/<id>.wav` (mono, 24 kHz, 16 bits) et son texte exact : le clonage en a besoin.
//! L’identifiant est fait par Alfred, jamais un chemin reçu. Un enregistrement ou un import va d’abord dans un
//! brouillon `voices/draft-<id>.wav`, retiré à l’abandon et au démarrage. Tout reste sur cet ordinateur.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};

use super::resample::read_wav;
use super::tts::{VoiceRef, Voicing};
use super::{config, LibraryVoice, VoiceConfig};
use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::state::AppState;

/// Les voix qui ne sont pas dans la bibliothèque.
pub const ALFRED: &str = "alfred";
pub const COMPUTER: &str = "computer";
pub const KOKORO: &str = "kokoro";
/// La voix du démarrage, jamais une voix de la bibliothèque : « Répondre en réunion ».
pub const USUAL: &str = "usual";

/// Échantillons par seconde d’une voix.
pub(super) const RATE: u32 = 24_000;
/// Sous cette durée utile, la voix est refusée ; sous la seconde, elle est un peu courte.
const TOO_SHORT: f32 = 5.0;
const SHORT: f32 = 10.0;
/// Un import garde au plus ce passage.
const LONGEST: f32 = 20.0;
/// Un enregistrement s’arrête seul.
const RECORD_AT_MOST: u64 = 30;
/// Un fichier importé se lit au plus jusque-là.
const IMPORT_AT_MOST: usize = 10 * 60 * RATE as usize;
/// Une image d’analyse : 20 ms.
const FRAME: usize = RATE as usize / 50;
/// Gardé avant et après la parole : 200 ms.
const MARGIN: usize = RATE as usize / 5;
const MAX_NAME: usize = 40;
const DRAFT: &str = "draft-";
/// Propriétaire du micro pendant un enregistrement.
pub(super) const OWNER: &str = "voice-library";

fn dir(state: &AppState) -> PathBuf {
    super::voice_dir(state).join("voices")
}

fn file_of(state: &AppState, id: &str) -> PathBuf {
    dir(state).join(format!("{id}.wav"))
}

// --- Le son ----------------------------------------------------------------------------------------------------------

/// Ce que vaut un enregistrement : sa durée utile, son verdict et ce qui le gêne. L’interface écrit les phrases.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub seconds: f32,
    /// `tooShort` (refusé), `short` ou `good`.
    pub quality: &'static str,
    /// `low`, `clipped`, `noisy` : des avis, l’ajout reste possible.
    pub warnings: Vec<&'static str>,
}

struct Frames {
    levels: Vec<f32>,
    /// Bruit de fond : le niveau des images les plus calmes.
    noise: f32,
    /// Niveau de la parole : celui des images fortes.
    loud: f32,
    threshold: f32,
}

impl Frames {
    fn of(samples: &[f32]) -> Self {
        let levels: Vec<f32> = samples.chunks(FRAME).map(rms).collect();
        let mut sorted = levels.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |part: usize| sorted.get(sorted.len().saturating_sub(1) * part / 100).copied().unwrap_or(0.0);
        let (noise, loud) = (at(5), at(95));
        // Entre le bruit et la parole, sans dépasser la moitié de la parole : un son continu reste de la parole.
        let threshold = (noise * 3.0).min(loud * 0.5).max(loud * 0.1).max(0.002);
        Self { levels, noise, loud, threshold }
    }

    fn speaks(&self, frame: usize) -> bool {
        self.levels[frame] > self.threshold
    }

    /// De la première à la dernière image de parole, en échantillons.
    fn speech(&self, length: usize) -> Option<(usize, usize)> {
        let first = (0..self.levels.len()).find(|frame| self.speaks(*frame))?;
        let last = (0..self.levels.len()).rev().find(|frame| self.speaks(*frame))?;
        Some((first * FRAME, ((last + 1) * FRAME).min(length)))
    }

    /// Niveau efficace des seules images de parole.
    fn spoken_level(&self) -> f32 {
        let spoken: Vec<f32> = (0..self.levels.len()).filter(|frame| self.speaks(*frame)).map(|frame| self.levels[frame]).collect();
        rms(&spoken)
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Contrôle un son mono à 24 kHz, tel qu’il vient du micro ou du fichier.
pub fn check(samples: &[f32]) -> Check {
    let frames = Frames::of(samples);
    let seconds = frames.speech(samples.len()).map_or(0.0, |(from, to)| (to - from) as f32 / RATE as f32);
    let quality = match seconds {
        seconds if seconds < TOO_SHORT => "tooShort",
        seconds if seconds < SHORT => "short",
        _ => "good",
    };
    let mut warnings = Vec::new();
    // −40 dBFS.
    if seconds > 0.0 && frames.spoken_level() < 0.01 {
        warnings.push("low");
    }
    if samples.iter().filter(|sample| sample.abs() >= 0.99).count() * 1000 > samples.len() {
        warnings.push("clipped");
    }
    // Moins de 16 dB entre la parole et le silence.
    if seconds > 0.0 && frames.noise > 0.0 && frames.loud / frames.noise < 6.0 {
        warnings.push("noisy");
    }
    Check { seconds, quality, warnings }
}

/// Silences retirés au début et à la fin (200 ms gardées), niveau ramené vers −20 dBFS sans saturer.
pub fn process(samples: &[f32]) -> Vec<f32> {
    let frames = Frames::of(samples);
    let Some((from, to)) = frames.speech(samples.len()) else { return Vec::new() };
    let kept = &samples[from.saturating_sub(MARGIN)..(to + MARGIN).min(samples.len())];
    let peak = kept.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let gain = (0.1 / frames.spoken_level().max(1e-6)).min(0.98 / peak.max(1e-6)).min(30.0);
    kept.iter().map(|sample| sample * gain).collect()
}

/// Le meilleur passage continu de 20 s au plus : coupé au milieu d’un silence, jamais au milieu d’un mot.
pub fn best_passage(samples: &[f32]) -> std::ops::Range<usize> {
    let longest = (LONGEST * RATE as f32) as usize;
    let frames = Frames::of(samples);
    let Some((from, to)) = frames.speech(samples.len()) else { return 0..samples.len().min(longest) };
    if to - from <= longest - 2 * MARGIN {
        return from.saturating_sub(MARGIN)..(to + MARGIN).min(samples.len());
    }
    // Les milieux des silences d’au moins 160 ms, et les deux bords.
    let mut cuts = vec![0];
    let mut quiet = 0;
    for frame in 0..frames.levels.len() {
        if frames.speaks(frame) {
            if quiet >= 8 {
                cuts.push((frame - quiet / 2) * FRAME);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    cuts.push(samples.len());
    let mut spoken = vec![0usize];
    for frame in 0..frames.levels.len() {
        spoken.push(spoken[frame] + usize::from(frames.speaks(frame)));
    }
    let count = |at: usize| spoken[(at / FRAME).min(frames.levels.len())];
    let mut best = (0, 0..0);
    for (index, start) in cuts.iter().enumerate() {
        for end in cuts[index + 1..].iter().take_while(|end| **end - *start <= longest) {
            let said = count(*end) - count(*start);
            if said > best.0 {
                best = (said, *start..*end);
            }
        }
    }
    // Aucun silence utile (5 s de parole au moins) : l’image la plus calme des dernières secondes du passage.
    if best.0 * FRAME < (TOO_SHORT * RATE as f32) as usize {
        let start = from.saturating_sub(MARGIN);
        let (low, high) = ((start + longest * 3 / 4) / FRAME, (start + longest) / FRAME);
        let quietest = (low..high.min(frames.levels.len())).min_by(|a, b| frames.levels[*a].total_cmp(&frames.levels[*b]));
        return start..quietest.map_or((start + longest).min(samples.len()), |frame| frame * FRAME);
    }
    best.1
}

fn write_wav(path: &Path, samples: &[f32]) -> AppResult<()> {
    let failed = |error: hound::Error| AppError::new(format!("La voix n’a pas été écrite : {error}."));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let spec = hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::create(path, spec).map_err(failed)?;
    for sample in samples {
        writer.write_sample(crate::meetings::audio_file::to_i16(*sample)).map_err(failed)?;
    }
    writer.finalize().map_err(failed)
}

// --- Le texte et le nom ----------------------------------------------------------------------------------------------

/// Les mots, sans casse, accents ni ponctuation.
fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'á' | 'ä' | 'ã' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' | 'ì' => 'i',
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect();
    folded.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// Part des mots communs, dans l’ordre, entre deux textes.
fn likeness(expected: &str, heard: &str) -> f32 {
    let (expected, heard) = (words(expected), words(heard));
    let mut row = vec![0usize; heard.len() + 1];
    for word in &expected {
        let mut before = 0;
        for (index, other) in heard.iter().enumerate() {
            let above = row[index + 1];
            row[index + 1] = if word == other { before + 1 } else { above.max(row[index]) };
            before = above;
        }
    }
    row[heard.len()] as f32 / expected.len().max(heard.len()).max(1) as f32
}

/// Le texte gardé d’un brouillon, et `true` si des mots du texte à lire manquent. `expected` : le texte à lire d’un
/// enregistrement guidé ; `heard` : la transcription, absente sans modèle.
pub fn settled_text(expected: Option<&str>, heard: Option<&str>) -> (String, bool) {
    let heard = heard.map(str::trim).filter(|heard| !heard.is_empty());
    match (expected, heard) {
        (Some(expected), Some(heard)) if likeness(expected, heard) < 0.85 => (heard.to_string(), true),
        (Some(expected), _) => (expected.to_string(), false),
        (None, heard) => (heard.unwrap_or_default().to_string(), false),
    }
}

/// Les façons de dire « ma voix » dans les cinq langues.
const MINE: [&str; 5] = ["ma voix", "my voice", "meine stimme", "mi voz", "la mia voce"];
/// Ce qui précède un nom sans en faire partie.
const BEFORE: [&str; 11] = ["avec", "with", "mit", "con", "in", "la voix de", "the voice of", "la voz de", "la voce di", "voix de", "voix"];

/// La voix que `said` désigne (casse, accents, « avec … » ignorés) : un identifiant de la bibliothèque, ou `alfred`.
pub fn named(voices: &[LibraryVoice], said: &str) -> Option<String> {
    let mut said = words(said).join(" ");
    loop {
        if let Some(voice) = voices.iter().find(|voice| words(&voice.name).join(" ") == said) {
            return Some(voice.id.clone());
        }
        match BEFORE.iter().find_map(|before| said.strip_prefix(before)?.strip_prefix(' ')) {
            Some(rest) => said = rest.to_string(),
            None => break,
        }
    }
    if said == ALFRED {
        return Some(ALFRED.into());
    }
    let mine = || voices.iter().find(|voice| MINE.contains(&words(&voice.name).join(" ").as_str()));
    MINE.contains(&said.as_str()).then(mine).flatten().map(|voice| voice.id.clone())
}

/// La voix demandée par un agent : son identifiant et son nom, et ce qu’il faut lui dire (jamais une erreur).
#[derive(Debug, Default, PartialEq)]
pub struct Wanted {
    pub id: Option<String>,
    /// Son nom, s’il diffère de la voix principale : la grande vue le montre.
    pub name: Option<String>,
    pub hint: Option<String>,
}

pub fn wanted(state: &AppState, said: &str) -> Wanted {
    let said = said.trim();
    if said.is_empty() {
        return Wanted::default();
    }
    let Ok(config) = super::load_config(state) else { return Wanted::default() };
    let Some(id) = named(&config.voices, said) else {
        let names = names_line(&config.voices);
        let hint = if names.is_empty() {
            format!("Aucune voix « {said} » : la bibliothèque est vide (Réglages › Voix › Alfred parle). Alfred parle avec sa voix.")
        } else {
            format!("Aucune voix « {said} » : Alfred parle avec sa voix. Voix disponibles : {names}.")
        };
        return Wanted { id: None, name: None, hint: Some(hint) };
    };
    let backend = super::backend_in_use(state, &config);
    let main = config.main_voice.clone().filter(|_| backend == config::TTS_QWEN).unwrap_or_else(|| ALFRED.into());
    let found = config.voices.iter().find(|voice| voice.id == id);
    let name = (id != main).then(|| found.map_or_else(|| "Alfred".to_string(), |voice| voice.name.clone()));
    // Ce qui l’empêche de se dire : l’agent l’apprend tout de suite, une autre voix ne la remplace pas en silence.
    let hint = found.and_then(|voice| {
        let name = &voice.name;
        if !config.enabled || !config.read_replies {
            Some(format!("La voix d’Alfred est coupée (Réglages › Voix) : le récit avec « {name} » se lira sans être dit."))
        } else if super::speech_model::paths().is_none() || !qwentts_sys::available() {
            Some(format!("La voix « {name} » ne peut pas servir : le modèle de la voix d’Alfred n’est pas téléchargé (Réglages › Voix › Alfred parle). La voix habituelle parlera. Dis-le à l’utilisateur."))
        } else if hound::WavReader::open(file_of(state, &voice.id)).is_err() {
            Some(format!("La voix « {name} » ne peut pas servir : son enregistrement est absent ou illisible. Une autre voix parlera. Dis-le à l’utilisateur : il peut la refaire dans Réglages › Voix › Alfred parle."))
        } else if failed(&voice.id) {
            Some(format!("La voix « {name} » n’a pas pu servir la dernière fois : une autre voix a parlé. Dis-le à l’utilisateur : il peut la refaire dans Réglages › Voix › Alfred parle."))
        } else {
            None
        }
    });
    Wanted { id: Some(id), name, hint }
}

/// Les voix demandées qui n’ont pas pu servir à leur dernière phrase.
static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn failed(id: &str) -> bool {
    FAILED.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|known| known == id)
}

/// Une phrase demandée avec la voix `id` vient d’être dite : `served`, avec elle.
pub fn told_with(id: &str, served: bool) {
    let mut failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
    failed.retain(|known| known != id);
    if !served {
        failed.push(id.to_string());
    }
}

fn names_line(voices: &[LibraryVoice]) -> String {
    voices.iter().map(|voice| format!("« {} »", voice.name)).collect::<Vec<_>>().join(", ")
}

/// La ligne des consignes d’un agent : les voix qu’il peut prendre. Rien si la bibliothèque est vide.
pub fn session_line(state: &AppState) -> Option<String> {
    let config = super::load_config(state).ok()?;
    (!config.voices.is_empty()).then(|| {
        format!(
            "Voix : {}. « raconte avec ma voix » : `voice` avec ce nom, pour ce récit seulement.",
            names_line(&config.voices)
        )
    })
}

/// Comment dire une phrase : `wanted`, la voix demandée ; sinon la voix principale.
pub fn voicing(state: &AppState, wanted: Option<&str>) -> Voicing {
    let Ok(config) = super::load_config(state) else { return Voicing::Usual };
    let cloned = |id: &str| {
        let voice = config.voices.iter().find(|voice| voice.id == id)?;
        let reference = file_of(state, &voice.id);
        reference.is_file().then(|| Voicing::Clone(VoiceRef { reference, text: voice.text.clone(), made: voice.created_at }))
    };
    let main = || {
        let qwen = config.main_voice.is_some() && super::backend_in_use(state, &config) == config::TTS_QWEN;
        config.main_voice.as_deref().filter(|_| qwen).and_then(&cloned).unwrap_or_default()
    };
    match wanted {
        Some(USUAL) => Voicing::Usual,
        Some(ALFRED) => Voicing::Alfred,
        Some(COMPUTER) => Voicing::Computer,
        Some(KOKORO) => Voicing::Kokoro,
        Some(id) => cloned(id).unwrap_or_else(|| {
            log::warn!("Voix demandée absente de la bibliothèque : la principale parle.");
            told_with(id, false);
            main()
        }),
        None => main(),
    }
}

/// Les phrases dites avec une voix demandée : la réécoute la garde. (conversation, phrase, voix).
static SPOKEN: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());

pub fn remember(conversation: &str, phrase: &str, voice: &str) {
    let mut spoken = SPOKEN.lock().unwrap_or_else(PoisonError::into_inner);
    spoken.retain(|(known, said, _)| !(known == conversation && said == phrase));
    spoken.push((conversation.into(), phrase.into(), voice.into()));
    if spoken.len() > 200 {
        spoken.remove(0);
    }
}

/// La voix de la phrase `text` de cette conversation (« Mails : … » la porte aussi).
pub fn remembered(conversation: &str, text: &str) -> Option<String> {
    let spoken = SPOKEN.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |said: &str| !said.is_empty() && text.strip_suffix(said).is_some_and(|before| before.is_empty() || before.ends_with(": "));
    spoken.iter().rev().find(|(known, said, _)| known == conversation && same(said)).map(|(.., voice)| voice.clone())
}

// --- La configuration ------------------------------------------------------------------------------------------------

/// Une écriture des réglages de la voix à la fois.
static EDIT: Mutex<()> = Mutex::new(());

fn locked() -> std::sync::MutexGuard<'static, ()> {
    EDIT.lock().unwrap_or_else(PoisonError::into_inner)
}

fn edit<T>(state: &AppState, change: impl FnOnce(&mut VoiceConfig) -> AppResult<T>) -> AppResult<T> {
    let _guard = locked();
    let mut config = super::stored_config(state)?;
    let done = change(&mut config)?;
    super::save_config(state, &config)?;
    Ok(done)
}

/// Des réglages reçus de l’interface : la bibliothèque n’a que ses propres commandes.
pub(super) fn keeping_library(state: &AppState, mut config: VoiceConfig) -> AppResult<()> {
    let _guard = locked();
    let stored = super::stored_config(state)?;
    (config.voices, config.main_voice, config.library_migrated) = (stored.voices, stored.main_voice, stored.library_migrated);
    super::save_config(state, &config)
}

/// Reprend l’enregistrement d’avant la bibliothèque, une fois : il devient « Ma voix », principale s’il servait. Son
/// fichier reste où il est ; absent ou illisible, rien ne change et rien n’est bloqué.
pub(super) fn migrate(state: &AppState, config: VoiceConfig) -> VoiceConfig {
    static UNREADABLE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
    let due = |config: &VoiceConfig| !config.library_migrated && (config.qwen_reference.is_some() || config.qwen_own_reference.is_some());
    if !due(&config) {
        return config;
    }
    let _guard = locked();
    // Un autre appel a pu le faire pendant l’attente.
    let Ok(mut config) = super::stored_config(state) else { return config };
    let Some(source) = config.qwen_reference.clone().or_else(|| config.qwen_own_reference.clone()).filter(|_| due(&config)) else {
        return config;
    };
    let source = config::expand_home(&source);
    let text = config.qwen_reference_text.trim().to_string();
    let mut unreadable = UNREADABLE.lock().unwrap_or_else(PoisonError::into_inner);
    let unreadable = unreadable.get_or_insert_default();
    if text.is_empty() || unreadable.contains(&source) {
        return config;
    }
    let id = new_id();
    let copied = read_wav(&source, RATE).map_err(AppError::new).and_then(|samples| {
        let kept = process(&samples);
        write_wav(&file_of(state, &id), &kept)?;
        Ok(kept.len() as f32 / RATE as f32)
    });
    let seconds = match copied {
        Ok(seconds) if seconds > 0.0 => seconds,
        other => {
            if let Err(error) = other {
                log::warn!("Voix d’avant non reprise : {}", error.message);
            }
            if source.is_file() {
                unreadable.insert(source);
            }
            return config;
        }
    };
    let name = free_name(&config.voices, &crate::i18n::tr(crate::i18n::fr("Ma voix")), None);
    config.voices.push(LibraryVoice { id: id.clone(), name, text, seconds, created_at: now_ms() });
    if config.qwen_reference.is_some() {
        config.main_voice = Some(id);
    }
    config.library_migrated = true;
    if let Err(error) = super::save_config(state, &config) {
        log::warn!("Voix d’avant non enregistrée : {}", error.message);
    }
    config
}

fn new_id() -> String {
    format!("v{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Un nom libre : « Ma voix », « Ma voix 2 »…
fn free_name(voices: &[LibraryVoice], wanted: &str, of: Option<&str>) -> String {
    let wanted: String = wanted.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect();
    let taken = |name: &str| {
        let name = words(name);
        name == [ALFRED] || voices.iter().any(|voice| Some(voice.id.as_str()) != of && words(&voice.name) == name)
    };
    if !taken(&wanted) {
        return wanted;
    }
    (2..).map(|rank| format!("{wanted} {rank}")).find(|name| !taken(name)).unwrap_or(wanted)
}

// --- Les brouillons --------------------------------------------------------------------------------------------------

/// Le fichier d’un brouillon : son identifiant est fait par Alfred, des chiffres hexadécimaux seuls.
fn draft_file(state: &AppState, draft: &str) -> AppResult<PathBuf> {
    let known = draft.len() == 32 && draft.bytes().all(|byte| byte.is_ascii_hexdigit());
    let path = dir(state).join(format!("{DRAFT}{draft}.wav"));
    if !known || !path.is_file() {
        return Err(AppError::new("Cet enregistrement n’existe plus : recommencez."));
    }
    Ok(path)
}

/// Retire tous les brouillons.
fn sweep(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(DRAFT) {
            crate::best_effort::remove_file(&entry.path());
        }
    }
}

/// Au démarrage, une fois : les brouillons d’avant sont retirés.
pub(super) fn startup(state: &AppState) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| sweep(&dir(state)));
}

/// Contrôle puis range le son `raw` (mono 24 kHz) dans le brouillon, seul de son espèce.
fn keep_draft(dir: &Path, raw: &[f32]) -> AppResult<Value> {
    let checked = check(raw);
    sweep(dir);
    let id = uuid::Uuid::new_v4().simple().to_string();
    write_wav(&dir.join(format!("{DRAFT}{id}.wav")), &process(raw))?;
    Ok(json!({ "draft": id, "seconds": checked.seconds, "quality": checked.quality, "warnings": checked.warnings }))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(work).await.map_err(|error| AppError::new(error.to_string()))?
}

/// Un fichier audio de l’ordinateur, mono à 24 kHz.
fn decoded(input: &Path, scratch_dir: &Path) -> AppResult<Vec<f32>> {
    let unreadable = |error: String| AppError::new(format!("Fichier audio illisible : {error}."));
    if !input.is_file() {
        return Err(AppError::new(format!("Fichier introuvable : {}.", input.display())));
    }
    // Un WAV garde son taux d’origine ; les autres formats passent par le décodeur des réunions.
    let small_wav = input.extension().is_some_and(|end| end.eq_ignore_ascii_case("wav"))
        && std::fs::metadata(input).is_ok_and(|meta| meta.len() < 60_000_000);
    if small_wav {
        if let Ok(samples) = read_wav(input, RATE) {
            return Ok(samples);
        }
    }
    std::fs::create_dir_all(scratch_dir)?;
    let scratch = scratch_dir.join(format!("{DRAFT}decode-{}.wav", uuid::Uuid::new_v4().simple()));
    let mut heard = Vec::new();
    let mut full = false;
    let done = crate::meetings::audio_file::import_at(input, &scratch, RATE, |samples| {
        heard.extend_from_slice(samples);
        full = heard.len() >= IMPORT_AT_MOST;
        !full
    });
    crate::best_effort::remove_file(&scratch);
    if let Err(error) = done {
        if !full {
            return Err(unreadable(error));
        }
    }
    Ok(heard)
}

fn import(state_dir: &Path, input: &Path) -> AppResult<Value> {
    let samples = decoded(input, state_dir)?;
    keep_draft(state_dir, &samples[best_passage(&samples)])
}

// --- L’enregistrement ------------------------------------------------------------------------------------------------

/// Numéro de l’enregistrement en cours : sa veille ne touche pas au suivant.
static TAKE: AtomicU64 = AtomicU64::new(0);
/// Le brouillon d’un enregistrement arrêté de lui-même, en attente de « stop ».
static FINISHED: Mutex<Option<Value>> = Mutex::new(None);

fn finished() -> std::sync::MutexGuard<'static, Option<Value>> {
    FINISHED.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn record_start(state: &Arc<AppState>) -> AppResult<Value> {
    if crate::pill::meeting::active() || crate::pill::live::active() || crate::meetings::alfred::recording() {
        return Err(AppError::new("Une réunion ou une conversation écoute déjà : enregistrez votre voix après."));
    }
    finished().take();
    super::open_microphone(state, OWNER, false).await?;
    let take = TAKE.fetch_add(1, Ordering::SeqCst) + 1;
    crate::blocking::spawn(watch_take(state.clone(), take));
    Ok(Value::Null)
}

/// Pousse le temps de l’enregistrement, et l’arrête à 30 s.
async fn watch_take(state: Arc<AppState>, take: u64) {
    let started = tokio::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if TAKE.load(Ordering::SeqCst) != take || super::owner().as_deref() != Some(OWNER) {
            return;
        }
        let seconds = started.elapsed().as_secs_f32();
        let done = seconds >= RECORD_AT_MOST as f32;
        if done {
            match record_end(&state).await {
                Ok(draft) => *finished() = Some(draft),
                Err(error) => log::warn!("Enregistrement de la voix : {}", error.message),
            }
        }
        state.emit(super::EVENT, json!({ "type": "recording", "seconds": seconds.min(RECORD_AT_MOST as f32), "done": done }));
        if done {
            return;
        }
    }
}

/// Ferme le micro et range le son dans un brouillon.
async fn record_end(state: &Arc<AppState>) -> AppResult<Value> {
    let heard = super::listen_end(state, OWNER).await?;
    let dir = dir(state);
    blocking(move || keep_draft(&dir, heard.samples())).await
}

async fn record_stop(state: &Arc<AppState>) -> AppResult<Value> {
    TAKE.fetch_add(1, Ordering::SeqCst);
    if let Some(draft) = finished().take() {
        return Ok(draft);
    }
    record_end(state).await
}

async fn record_cancel(state: &Arc<AppState>) -> AppResult<Value> {
    TAKE.fetch_add(1, Ordering::SeqCst);
    finished().take();
    super::listen_cancel(state, OWNER).await
}

// --- Les commandes ---------------------------------------------------------------------------------------------------

/// La liste des Réglages : les voix, et la principale.
fn list(state: &AppState) -> AppResult<Value> {
    let config = super::load_config(state)?;
    let main = match super::backend_in_use(state, &config).as_str() {
        config::TTS_SYSTEM => COMPUTER.to_string(),
        config::TTS_KOKORO => KOKORO.to_string(),
        _ => config.main_voice.clone().unwrap_or_else(|| ALFRED.into()),
    };
    let voices: Vec<Value> = config
        .voices
        .iter()
        .map(|voice| json!({ "id": voice.id, "name": voice.name, "seconds": voice.seconds, "createdAt": voice.created_at }))
        .collect();
    Ok(json!({ "voices": voices, "main": main, "kokoro": config.kokoro_model.is_some() }))
}

fn known(config: &VoiceConfig, id: &str) -> AppResult<usize> {
    config.voices.iter().position(|voice| voice.id == id).ok_or_else(|| AppError::new("Cette voix n’est plus dans la bibliothèque."))
}

fn rename(state: &AppState, id: &str, name: &str) -> AppResult<Value> {
    if name.trim().is_empty() {
        return Err(AppError::new("Donnez un nom à cette voix."));
    }
    edit(state, |config| {
        let at = known(config, id)?;
        config.voices[at].name = free_name(&config.voices, name, Some(id));
        Ok(())
    })?;
    list(state)
}

fn remove(state: &AppState, id: &str) -> AppResult<Value> {
    edit(state, |config| {
        let at = known(config, id)?;
        let voice = config.voices.remove(at);
        if config.main_voice.as_deref() == Some(voice.id.as_str()) {
            config.main_voice = None;
        }
        crate::best_effort::remove_file(&file_of(state, &voice.id));
        Ok(())
    })?;
    list(state)
}

/// Garde le brouillon : une voix de plus, ou `id` refaite.
fn add(state: &AppState, draft: &str, name: &str, text: &str, id: Option<&str>) -> AppResult<Value> {
    let source = draft_file(state, draft)?;
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err(AppError::new("Écrivez ce que dit l’enregistrement, mot pour mot."));
    }
    let samples = read_wav(&source, RATE).map_err(AppError::new)?;
    let checked = check(&samples);
    if checked.quality == "tooShort" {
        return Err(AppError::new("Cet enregistrement est trop court : parlez au moins 5 secondes."));
    }
    let seconds = samples.len() as f32 / RATE as f32;
    edit(state, |config| {
        let at = id.map(|id| known(config, id)).transpose()?;
        let id = id.map_or_else(new_id, str::to_string);
        if name.trim().is_empty() {
            return Err(AppError::new("Donnez un nom à cette voix."));
        }
        let name = free_name(&config.voices, name, Some(&id));
        std::fs::rename(&source, file_of(state, &id))?;
        // Refaite : son dernier échec ne compte plus.
        told_with(&id, true);
        let voice = LibraryVoice { id, name, text, seconds, created_at: now_ms() };
        match at {
            Some(at) => config.voices[at] = voice,
            None => config.voices.push(voice),
        }
        Ok(())
    })?;
    list(state)
}

/// La voix principale. Rien n’est rechargé tant que le moteur reste le même : la voix part avec chaque phrase.
async fn set_main(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let before = super::backend_in_use(state, &super::load_config(state)?);
    let backend = match id {
        COMPUTER => config::TTS_SYSTEM,
        KOKORO => config::TTS_KOKORO,
        _ => config::TTS_QWEN,
    };
    edit(state, |config| {
        if backend == config::TTS_QWEN {
            config.main_voice = match id {
                ALFRED => None,
                id => Some(config.voices[known(config, id)?].id.clone()),
            };
            // La voix d’Alfred : l’échantillon d’avant la bibliothèque ne la remplace plus.
            config.qwen_reference = None;
        }
        config.tts_backend = backend.into();
        Ok(())
    })?;
    let wish = (backend == config::TTS_QWEN).then_some(config::TTS_QWEN);
    crate::ai_local::write_wanted(state, crate::ai_providers::Capability::Speech, wish)?;
    if super::backend_in_use(state, &super::load_config(state)?) != before {
        super::reload(state).await;
    }
    list(state)
}

/// Arrête l’écoute d’un brouillon.
static STOP_PLAY: AtomicBool = AtomicBool::new(false);

pub(super) fn stop_play() {
    STOP_PLAY.store(true, Ordering::SeqCst);
}

async fn draft_play(state: &AppState, draft: &str) -> AppResult<Value> {
    let path = draft_file(state, draft)?;
    STOP_PLAY.store(false, Ordering::SeqCst);
    blocking(move || {
        let samples = read_wav(&path, RATE).map_err(AppError::new)?;
        super::speech_worker::play_clip(&samples, RATE, &STOP_PLAY).map_err(AppError::new)
    })
    .await?;
    Ok(Value::Null)
}

/// Transcrit le brouillon sur cet ordinateur. Sans modèle, le texte à lire (ou un champ vide) reste.
async fn draft_text(state: &Arc<AppState>, draft: &str, expected: Option<String>) -> AppResult<Value> {
    let path = draft_file(state, draft)?;
    let heard = match super::files::transcribe(state, path, OWNER, draft).await {
        Ok(read) => read["text"].as_str().map(str::to_string),
        Err(error) => {
            log::info!("Brouillon de voix non transcrit : {}", error.message);
            None
        }
    };
    let (text, missing) = settled_text(expected.as_deref(), heard.as_deref());
    Ok(json!({ "text": text, "missing": missing }))
}

/// La phrase d’essai dite avec cette voix : ni trace ni journal.
async fn preview(state: &Arc<AppState>, id: &str, text: &str) -> AppResult<Value> {
    if !matches!(id, ALFRED | COMPUTER | KOKORO) {
        known(&super::load_config(state)?, id)?;
        if super::speech_model::paths().is_none() {
            return Err(AppError::new("la voix d'Alfred n'est pas installée (Réglages › Voix › Alfred parle)"));
        }
    }
    let speaker = super::reply::Speaker { voice: Some(id.to_string()), written: true, replay: true, ..Default::default() };
    super::speak(state, text, &speaker).await
}

pub(super) async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> AppResult<Value> {
    let id = || arg::<String>(args, "id");
    let draft = || arg::<String>(args, "draft");
    match command {
        "list" => list(state),
        "rename" => rename(state, &id()?, &arg::<String>(args, "name")?),
        "main" => set_main(state, &id()?).await,
        "remove" => remove(state, &id()?),
        "preview" => preview(state, &id()?, &arg::<String>(args, "text")?).await,
        "record.start" => record_start(state).await,
        "record.stop" => record_stop(state).await,
        "record.cancel" => record_cancel(state).await,
        "import" => {
            let (dir, path) = (dir(state), PathBuf::from(arg::<String>(args, "path")?));
            blocking(move || import(&dir, &path)).await
        }
        "add" => {
            let (state, draft, name, text) = (state.clone(), draft()?, arg::<String>(args, "name")?, arg::<String>(args, "text")?);
            let id = opt_arg::<String>(args, "id")?;
            blocking(move || add(&state, &draft, &name, &text, id.as_deref())).await
        }
        "draft.text" => draft_text(state, &draft()?, opt_arg(args, "expected")?).await,
        "draft.play" => draft_play(state, &draft()?).await,
        "draft.discard" => {
            stop_play();
            let dir = dir(state);
            blocking(move || {
                sweep(&dir);
                Ok(Value::Null)
            })
            .await
        }
        other => Err(AppError::new(format!("Commande de voix inconnue : {other}."))),
    }
}

#[cfg(test)]
#[path = "library_tests.rs"]
pub(crate) mod tests;
