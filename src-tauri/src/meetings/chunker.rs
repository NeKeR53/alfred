//! Découpe du son d’une réunion en morceaux à transcrire, sur les silences (détection de voix par l’énergie).
//!
//! Le découpeur ne garde pas le son : il reçoit le niveau de chaque trame de 30 ms et rend des bornes en échantillons.
//! Le son reste dans le fichier WAV, relu au moment de la transcription : la mémoire reste bornée, même pour une
//! réunion de plusieurs heures.

use std::collections::VecDeque;

/// Trame d’analyse : 30 ms à 16 kHz.
pub const FRAME: usize = 480;
/// Un morceau dure au moins 4 s : en deçà, Whisper manque de contexte.
const MIN_CHUNK_FRAMES: usize = 4_000 / 30;
/// Un silence de 400 ms coupe un morceau assez long.
const SILENCE_CUT_FRAMES: usize = 400 / 30;
/// Au-delà de 25 s, le morceau est coupé à son point le plus calme parmi les 10 dernières secondes.
const MAX_CHUNK_FRAMES: usize = 25_000 / 30;
const QUIET_SEARCH_FRAMES: usize = 10_000 / 30;
/// Niveau sous lequel une trame est toujours du silence (bruit de fond d’un micro coupé).
const ABSOLUTE_FLOOR: f32 = 0.004;
/// Une trame est de la voix quand son niveau dépasse trois fois le bruit de fond.
const SPEECH_RATIO: f32 = 3.0;
/// Un morceau qui n’a pas 300 ms de voix n’est pas transcrit : Whisper y invente des phrases.
const MIN_VOICED_FRAMES: usize = 300 / 30;

// La fin d’une phrase dans un bruit qui varie (AP-186), pour la conversation : café ou télévision dépassent sans cesse
// trois fois leur minimum, donc le silence de `SPEECH_RATIO` seul n’arrive pas et les phrases se collent. Réglé sur
// des voix de synthèse.
/// Bruit de fond récent : le niveau dépassé par 9 trames sur 10 des 15 dernières secondes.
const BACKGROUND_FRAMES: usize = 15_000 / 30;
const BACKGROUND_SHARE: f32 = 0.1;
/// La limite reste sous la moitié de la voix récente : sans bruit, une parole continue n’est pas prise pour du fond.
const VOICE_SHARE: f32 = 0.95;
const UNDER_VOICE: f32 = 0.5;
/// Niveau médian sur 150 ms : un claquement ne relance pas la phrase.
const SMOOTH_FRAMES: usize = 5;
/// Cette fin de phrase est moins sûre qu’un vrai silence : elle en demande 200 ms de plus.
const NOISY_EXTRA_FRAMES: usize = 200 / 30 + 1;

/// Quand un morceau se coupe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cutting {
    min_frames: usize,
    silence_frames: usize,
    /// Voix nécessaire pour couper sur ce silence.
    min_voiced: usize,
    /// Silence qui coupe quoi qu’il arrive.
    last_silence: Option<usize>,
    /// Silence gardé avant la première voix ; le reste s’oublie.
    lead: Option<usize>,
    /// Trames au niveau du bruit de fond qui finissent aussi une phrase. Cette règle ajoute des coupes et n’en retire
    /// aucune.
    noisy_silence: Option<usize>,
}

impl Cutting {
    /// Une réunion : des morceaux d’au moins 4 s, pour que Whisper ait son contexte.
    pub const MEETING: Cutting = Cutting { min_frames: MIN_CHUNK_FRAMES, silence_frames: SILENCE_CUT_FRAMES, min_voiced: 0, last_silence: None, lead: None, noisy_silence: None };

    /// La conversation continue (AP-146) : la phrase part dès son silence (`silence_ms`), si elle a 600 ms de voix.
    pub fn conversation(silence_ms: u32) -> Self {
        Self {
            min_frames: 0,
            silence_frames: (silence_ms as usize / 30).max(1),
            min_voiced: 600 / 30,
            // Un mot bref (« Oui ») part après 2 s de silence.
            last_silence: Some(2_000 / 30),
            lead: Some(300 / 30),
            noisy_silence: Some((silence_ms as usize / 30).max(1) + NOISY_EXTRA_FRAMES),
        }
    }

    /// Le découpage d’avant la règle du bruit, pour comparer au banc.
    #[cfg(test)]
    pub(crate) fn without_noise_rule(self) -> Self {
        Self { noisy_silence: None, ..self }
    }
}

/// Un morceau à transcrire, en échantillons depuis le début de la réunion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk {
    pub start: u64,
    pub end: u64,
    /// Piste de l’enregistrement (`tracks.wav`) : 0 micro, 1 son du système. `None` : le son entier (import).
    pub track: Option<usize>,
}

pub struct Chunker {
    /// Début du morceau en cours, en trames.
    start: u64,
    /// Niveau de chaque trame du morceau en cours.
    levels: Vec<f32>,
    voiced: Vec<bool>,
    /// Trames de silence à la suite, à la fin du morceau en cours.
    silence_run: usize,
    /// Trames à la suite au niveau du bruit de fond récent ([`Cutting::noisy_silence`]).
    background_run: usize,
    /// Pour chaque trame du morceau : de la voix, nettement au-dessus de ce fond.
    clear: Vec<bool>,
    /// Niveaux des dernières secondes, d’un morceau à l’autre.
    recent: VecDeque<f32>,
    /// Bruit de fond estimé : suit les minima, remonte lentement.
    noise: f32,
    /// Trame partielle en attente.
    pending: Vec<f32>,
    /// Échantillons reçus en tout.
    total: u64,
    cutting: Cutting,
}

impl Default for Chunker {
    fn default() -> Self {
        Self::new()
    }
}

impl Chunker {
    pub fn new() -> Self {
        Self::cutting(Cutting::MEETING)
    }

    pub fn cutting(cutting: Cutting) -> Self {
        Self { start: 0, levels: Vec::new(), voiced: Vec::new(), silence_run: 0, background_run: 0, clear: Vec::new(), recent: VecDeque::new(), noise: ABSOLUTE_FLOOR / SPEECH_RATIO, pending: Vec::with_capacity(FRAME), total: 0, cutting }
    }

    /// Ajoute des échantillons (16 kHz mono) ; rend les morceaux terminés.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Chunk> {
        let mut out = Vec::new();
        self.total += samples.len() as u64;
        let mut rest = samples;
        while !rest.is_empty() {
            let take = (FRAME - self.pending.len()).min(rest.len());
            self.pending.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.pending.len() == FRAME {
                let level = (self.pending.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
                self.pending.clear();
                if let Some(chunk) = self.frame(level) {
                    out.push(chunk);
                }
            }
        }
        out
    }

    fn frame(&mut self, level: f32) -> Option<Chunk> {
        // Bruit de fond : descend aussitôt vers un niveau plus bas, remonte de 0,2 % par trame (un
        // bruit de fond qui s’installe est appris en une quinzaine de secondes).
        self.noise = if level < self.noise { level.max(1e-5) } else { (self.noise * 1.002).min(level) };
        let voiced = level > ABSOLUTE_FLOOR && level > self.noise * SPEECH_RATIO;
        self.levels.push(level);
        self.voiced.push(voiced);
        self.silence_run = if voiced { 0 } else { self.silence_run + 1 };
        let background = self.cutting.noisy_silence.is_some() && self.at_background_level(level);
        self.clear.push(voiced && !background);
        self.background_run = if !voiced || background { self.background_run + 1 } else { 0 };
        if let Some(lead) = self.cutting.lead {
            if self.levels.len() > lead && !self.voiced.iter().any(|voiced| *voiced) {
                self.levels.remove(0);
                self.voiced.remove(0);
                self.clear.remove(0);
                self.start += 1;
                self.silence_run = self.levels.len();
                self.background_run = self.levels.len();
                return None;
            }
        }
        let len = self.levels.len();
        let Cutting { min_frames, silence_frames, min_voiced, last_silence, noisy_silence, .. } = self.cutting;
        let silent = self.silence_run >= silence_frames && self.voiced.iter().filter(|voiced| **voiced).count() >= min_voiced;
        if len >= min_frames && (silent || last_silence.is_some_and(|last| self.silence_run >= last)) {
            // Coupe au milieu du silence.
            return self.cut(len - self.silence_run / 2);
        }
        if let Some(noisy_silence) = noisy_silence {
            let clear = self.clear.iter().filter(|clear| **clear).count();
            let ended = self.background_run >= noisy_silence && clear >= min_voiced;
            // Un mot bref dans le bruit part comme au calme, après `last_silence`.
            let brief = last_silence.is_some_and(|last| self.background_run >= last) && clear >= MIN_VOICED_FRAMES;
            if ended || brief {
                return self.cut(len - self.background_run / 2);
            }
        }
        if len >= MAX_CHUNK_FRAMES {
            let from = len - QUIET_SEARCH_FRAMES;
            let quiet = (from..len).min_by(|&a, &b| self.levels[a].total_cmp(&self.levels[b])).unwrap_or(len - 1);
            return self.cut(quiet + 1);
        }
        None
    }

    /// Les 150 dernières millisecondes sont-elles au niveau du bruit de fond des dernières secondes ?
    fn at_background_level(&mut self, level: f32) -> bool {
        self.recent.push_back(level);
        if self.recent.len() > BACKGROUND_FRAMES {
            self.recent.pop_front();
        }
        let mut sorted: Vec<f32> = self.recent.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let at = |share: f32| sorted[(share * (sorted.len() - 1) as f32) as usize];
        let limit = (at(BACKGROUND_SHARE) * SPEECH_RATIO).min(at(VOICE_SHARE) * UNDER_VOICE);
        let mut last: Vec<f32> = self.recent.iter().rev().take(SMOOTH_FRAMES).copied().collect();
        last.sort_by(f32::total_cmp);
        last[last.len() / 2] < limit
    }

    /// Début du morceau en cours, en échantillons : aucun morceau à venir ne commence avant.
    pub fn open_since(&self) -> u64 {
        self.start * FRAME as u64
    }

    /// Termine le morceau aux `at` premières trames ; le reste ouvre le suivant. Rend le morceau s’il a de la voix.
    fn cut(&mut self, at: usize) -> Option<Chunk> {
        let voiced = self.voiced[..at].iter().filter(|v| **v).count();
        let chunk = Chunk { start: self.start * FRAME as u64, end: (self.start + at as u64) * FRAME as u64, track: None };
        self.start += at as u64;
        self.levels.drain(..at);
        self.voiced.drain(..at);
        self.clear.drain(..at.min(self.clear.len()));
        self.silence_run = self.silence_run.min(self.levels.len());
        self.background_run = self.background_run.min(self.levels.len());
        (voiced >= MIN_VOICED_FRAMES).then_some(chunk)
    }

    /// Coupe le morceau en cours ici, sans finir le son (AP-13 : la question vient d’être dite) ; rend le morceau
    /// s’il a de la voix. La trame partielle reste pour le suivant.
    pub fn flush(&mut self) -> Option<Chunk> {
        let len = self.levels.len();
        if len == 0 {
            return None;
        }
        self.cut(len)
    }

    /// Fin du son : le dernier morceau, s’il a de la voix.
    pub fn finish(&mut self) -> Option<Chunk> {
        let pending = std::mem::take(&mut self.pending);
        if !pending.is_empty() {
            let level = (pending.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            self.levels.push(level);
            self.voiced.push(level > ABSOLUTE_FLOOR && level > self.noise * SPEECH_RATIO);
        }
        if self.levels.is_empty() {
            return None;
        }
        let len = self.levels.len();
        let mut chunk = self.cut(len)?;
        chunk.end = self.total;
        Some(chunk)
    }
}

/// Phrases que Whisper invente sur du bruit ou de la musique (sous-titres de vidéos), à ne pas garder.
pub fn is_hallucination(text: &str) -> bool {
    let lower = text.to_lowercase();
    let trimmed = lower.trim().trim_matches(|c: char| !c.is_alphanumeric());
    const KNOWN: [&str; 8] = [
        "sous-titres réalisés par",
        "sous-titrage",
        "amara.org",
        "merci d'avoir regardé",
        "merci d’avoir regardé",
        "abonnez-vous",
        "thanks for watching",
        "subtitles by",
    ];
    trimmed.is_empty() || KNOWN.iter().any(|known| lower.contains(known))
}

/// Sous cette probabilité moyenne des mots, un passage d’un ou deux mots n’est pas de la parole. Mesuré avec Parakeet
/// sur les enregistrements d’AP-173 : les sons, les babillages et les mots inventés sont à 0,91 et moins ; aucune vraie phrase
/// d’un ou deux mots n’y est descendue.
const UNSURE: f32 = 0.92;
/// Une réponse ou un ordre court connu de la langue réglée (« oui », « stop », « suivant ») reste à partir d’ici : perdre
/// un « oui » coûte plus qu’un bruit gardé.
const UNSURE_KNOWN: f32 = 0.60;

/// Les réponses et les ordres d’un ou deux mots, par langue. « No » est une réponse en anglais, un bruit en français.
const SHORT_ANSWERS: [(&str, &[&str]); 5] = [
    ("fr", &["oui", "non", "ouais", "stop", "pause", "suivant", "suivante", "précédent", "précédente", "continue", "reprends", "attends", "annule", "ferme", "arrête", "merci", "vas-y", "vas y", "d'accord", "encore", "bien sûr", "la suite", "au début", "plus fort", "moins fort"]),
    ("en", &["yes", "no", "yeah", "yep", "nope", "stop", "pause", "next", "previous", "continue", "resume", "wait", "cancel", "close", "thanks", "go on", "go ahead", "again", "louder", "quieter"]),
    ("de", &["ja", "nein", "doch", "stopp", "stop", "pause", "weiter", "zurück", "warte", "abbrechen", "schließen", "danke", "nochmal", "lauter", "leiser"]),
    ("es", &["sí", "no", "para", "pausa", "siguiente", "anterior", "sigue", "continúa", "espera", "cancela", "cierra", "gracias", "vale", "otra vez", "más alto", "más bajo"]),
    ("it", &["sì", "no", "ferma", "stop", "pausa", "avanti", "successiva", "indietro", "continua", "aspetta", "annulla", "chiudi", "grazie", "va bene", "ancora", "più forte", "più piano"]),
];

fn is_short_answer(text: &str, language: &str) -> bool {
    let said = text.to_lowercase().replace('’', "'");
    let said = said.trim_matches(|c: char| !c.is_alphanumeric());
    SHORT_ANSWERS.iter().any(|(known, answers)| *known == language && answers.contains(&said))
}

/// Ce que le modèle a écrit sur un son qui n’est pas de la parole (AP-173) : un autre alphabet que la langue réglée, ou
/// un ou deux mots dont il n’est pas sûr. Un appel à Alfred reste toujours. `sure` : la probabilité moyenne des mots,
/// quand le modèle la donne.
pub fn is_noise(text: &str, language: &str, sure: Option<f32>) -> bool {
    if crate::learned::adresse::calls_alfred(text) != crate::learned::adresse::Call::No {
        return false;
    }
    let latin = ["fr", "en", "de", "es", "it", "pt", "nl"].contains(&language);
    let letters = || text.chars().filter(|c| c.is_alphabetic());
    let foreign = latin && letters().filter(|c| u32::from(*c) >= 0x370).count() * 2 > letters().count();
    let floor = if is_short_answer(text, language) { UNSURE_KNOWN } else { UNSURE };
    foreign || (text.split_whitespace().count() <= 2 && sure.is_some_and(|sure| sure < floor))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sounds_are_not_speech_but_short_real_answers_are() {
        use super::is_noise;
        for (text, sure) in [("Yep", 0.90), ("No", 0.84), ("Na, na.", 0.91), ("Ho", 0.78), ("Yeah", 0.90), ("Hey.", 0.88), ("Oui", 0.40)] {
            assert!(is_noise(text, "fr", Some(sure)), "{text}");
        }
        assert!(is_noise("Завтра будет дождь", "fr", None), "un autre alphabet");
        for (text, language, sure) in [
            ("Oui.", "fr", Some(0.98)),
            ("Oui.", "fr", Some(0.70)),
            ("Non !", "fr", Some(0.80)),
            ("D’accord.", "fr", Some(0.75)),
            ("Vas-y", "fr", Some(0.75)),
            ("Suivante.", "fr", Some(0.70)),
            ("No.", "en", Some(0.80)),
            ("Sí.", "es", Some(0.80)),
            ("Yep", "en", None),
            ("Bon, on y va.", "fr", Some(0.85)),
            ("Could argue that.", "fr", Some(0.94)),
            ("Alfred ?", "fr", Some(0.70)),
            ("Где ключи?", "ru", Some(0.95)),
            ("Где ключи?", "auto", Some(0.95)),
        ] {
            assert!(!is_noise(text, language, sure), "{text}");
        }
    }

    use super::*;

    fn tone(seconds: f32) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize).map(|i| 0.2 * (i as f32 * 0.07).sin()).collect()
    }

    fn silence(seconds: f32) -> Vec<f32> {
        vec![0.0005; (seconds * 16_000.0) as usize]
    }

    #[test]
    fn speech_is_cut_on_silences_and_silence_alone_is_dropped() {
        let mut chunker = Chunker::new();
        let mut chunks = Vec::new();
        chunks.extend(chunker.push(&silence(2.0)));
        chunks.extend(chunker.push(&tone(5.0)));
        chunks.extend(chunker.push(&silence(1.0)));
        chunks.extend(chunker.push(&tone(6.0)));
        chunks.extend(chunker.push(&silence(10.0)));
        chunks.extend(chunker.finish());
        assert_eq!(chunks.len(), 2, "{chunks:?}");
        // Le premier morceau finit dans le silence d’une seconde, après 7 s.
        let first_end = chunks[0].end as f32 / 16_000.0;
        assert!((7.0..8.0).contains(&first_end), "{first_end}");
        assert_eq!(chunks[1].start, chunks[0].end);
    }

    #[test]
    fn a_long_monologue_is_cut_before_thirty_seconds() {
        let mut chunker = Chunker::new();
        let mut chunks = Vec::new();
        // Une minute de parole, avec des respirations de 150 ms : trop courtes pour couper.
        for _ in 0..30 {
            chunks.extend(chunker.push(&tone(1.85)));
            chunks.extend(chunker.push(&silence(0.15)));
        }
        chunks.extend(chunker.finish());
        assert!(chunks.len() >= 3, "{chunks:?}");
        assert!(chunks.iter().all(|c| c.end - c.start <= 25 * 16_000), "{chunks:?}");
        assert_eq!(chunks.last().unwrap().end, 60 * 16_000);
        assert!(chunks.windows(2).all(|w| w[0].end == w[1].start));
    }

    #[test]
    fn a_conversation_sends_each_sentence_at_its_silence() {
        let mut chunker = Chunker::cutting(Cutting::conversation(700));
        let mut chunks = Vec::new();
        chunks.extend(chunker.push(&silence(10.0)));
        assert!(chunker.open_since() > 9 * 16_000, "le silence d’avant ne retient pas l’autre piste");
        chunks.extend(chunker.push(&tone(1.0)));
        assert!(chunks.is_empty());
        chunks.extend(chunker.push(&silence(0.75)));
        assert_eq!(chunks.len(), 1, "700 ms de silence : la phrase part");
        assert!(chunks[0].end - chunks[0].start < 2 * 16_000 + 8_000, "{chunks:?}");
        // Un mot bref attend 2 s ; un bruit sans voix n’est jamais transcrit.
        assert!(chunker.push(&tone(0.4)).is_empty() && chunker.push(&silence(1.0)).is_empty());
        assert_eq!(chunker.push(&silence(1.1)).len(), 1);
        assert!(chunker.push(&silence(30.0)).is_empty() && chunker.finish().is_none());
    }

    /// Un bruit qui varie (café, télévision) : de rares creux, et le reste bien au-dessus de trois fois ces creux.
    fn babble(seconds: f32) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize)
            .map(|i| {
                let block = i / (3 * FRAME);
                let level = if block % 16 == 0 { 0.006 } else if block % 2 == 0 { 0.022 } else { 0.028 };
                if i % 2 == 0 { level } else { -level }
            })
            .collect()
    }

    #[test]
    fn a_conversation_ends_a_sentence_in_a_changing_noise() {
        let mut chunker = Chunker::cutting(Cutting::conversation(700));
        let mut chunks = chunker.push(&babble(6.0));
        chunks.clear();
        // Une hésitation de 500 ms reste dans la phrase.
        chunks.extend(chunker.push(&tone(1.0)));
        chunks.extend(chunker.push(&babble(0.5)));
        chunks.extend(chunker.push(&tone(1.0)));
        assert!(chunks.is_empty(), "{chunks:?}");
        chunks.extend(chunker.push(&babble(1.5)));
        assert_eq!(chunks.len(), 1, "la phrase part dans le bruit : {chunks:?}");
        chunks.extend(chunker.push(&tone(2.0)));
        chunks.extend(chunker.push(&babble(1.5)));
        assert_eq!(chunks.len(), 2, "{chunks:?}");
    }

    #[test]
    fn invented_subtitles_are_recognized() {
        assert!(is_hallucination("Sous-titres réalisés par la communauté d'Amara.org"));
        assert!(is_hallucination(" ... "));
        assert!(!is_hallucination("On valide le budget jeudi."));
    }
}
