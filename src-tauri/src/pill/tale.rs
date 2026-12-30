//! Alfred raconte ce qu’il montre (AP-129) : la grande vue avance seule, ses mots se lisent sous l’image et se disent.
//!
//! L’agent donne les mots avec le contenu (`show.say`) ; Alfred ne les invente pas. L’état ([`Tale`]) est pur : où il en
//! est, en pause ou non. Avant chaque affichage, [`Pill::follow_tale`] le met d’accord avec l’écran (une flèche, « la 4 »,
//! une dictée qui commence) ; après, [`follow`] fait suivre la voix. Un seul chemin : personne d’autre ne la pilote.
//!
//! Voix coupée (silence, appel, réunion, voix éteinte) : les mots continuent, à la vitesse de lecture.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::exchange::Exchange;
use super::gestures::{self, Act, Heard, Screen};
use super::questions::{self, Answer, Browse, Question, SpokenPreview};
use super::viewer::Kind;
use super::{Effect, Phase, Pill};
use crate::meetings::api::AlfredInMeeting;
use crate::kernel::state::AppState;
use crate::voice::api::{Speaker, Told};

/// Débit de la voix tant qu’aucune étape n’a été dite, en caractères par seconde, et ses bornes.
const RATE: f32 = 14.5;
const RATES: (f32, f32) = (8.0, 24.0);
/// Des mots lus en silence restent au moins ce temps ; une page sans mots, celui d’un coup d’œil.
const SHORTEST: f32 = 2.5;
const GLANCE: f32 = 4.0;
/// Une touche tenue passe dix pages : la voix n’en commence qu’une.
const SETTLE: Duration = Duration::from_millis(300);
/// Entre deux étapes.
const BREATH: Duration = Duration::from_millis(450);
const TICK: Duration = Duration::from_millis(100);
/// Un document qui ne s’ouvre pas n’arrête pas le récit.
const OPENS_WITHIN: Duration = Duration::from_secs(15);

/// Pourquoi le récit attend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// L’utilisateur parle ou écrit : il repart de lui-même s’il n’en sort rien.
    Hears,
    /// « Pause », une question, « Arrêter la voix » : il attend « reprends » ou « suivant ».
    Asked,
    /// Quelqu’un a parlé par-dessus (AP-171) : sans rien à en tirer, il repart.
    Barged,
}

/// Une étape : un contenu ou une page, et ses mots.
#[derive(Debug, Clone, PartialEq)]
struct Step {
    item: String,
    /// La page d’un document montré seul.
    page: Option<usize>,
    say: String,
    /// Un son ou une vidéo (AP-179) : après ses mots, l’étape la lit et attend sa fin.
    film: bool,
    /// La voix demandée pour ces mots (AP-169) : la pause, la reprise et la réécoute la gardent.
    voice: Option<questions::TaleVoice>,
}

/// Le récit en cours.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tale {
    /// La question qui porte les contenus.
    of: String,
    steps: Vec<Step>,
    at: usize,
    /// Octets de l’étape déjà dits : le début d’une phrase.
    said: usize,
    /// Ce lancement : il change à chaque étape et à chaque reprise.
    run: u64,
    /// Quand ses mots ont commencé, et le temps prévu pour ce qui reste.
    begun: Option<Instant>,
    lasts: f32,
    /// Temps passé avant la pause.
    spent: Option<Duration>,
    hold: Option<Hold>,
    muted: bool,
    done: bool,
    rate: f32,
    /// En conversation continue (AP-171) : une phrase à la fois, pour que le micro rende ce qui se dit entre deux.
    gaps: bool,
    /// « Raconte-la à voix haute » : elle se dit même pendant une réunion.
    aloud: bool,
    /// Les mots de cette étape sont passés : sa vidéo se regarde (AP-179).
    watching: bool,
}

/// Le récit, pour la grande vue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Telling {
    pub text: String,
    /// Longueur déjà dite, comme JavaScript la compte.
    pub said: usize,
    pub lasts: f32,
    pub state: &'static str,
    pub muted: bool,
    /// Le nom de sa voix, quand ce n’est pas la voix principale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Cette voix n’a pas pu servir : une autre parle.
    #[serde(rename = "voiceFailed", skip_serializing_if = "std::ops::Not::not")]
    pub voice_failed: bool,
}

fn new_run() -> u64 {
    static RUN: AtomicU64 = AtomicU64::new(1);
    RUN.fetch_add(1, Ordering::Relaxed)
}

fn steps_of(question: &Question) -> Vec<Step> {
    let shown: Vec<_> = question.items.iter().filter_map(|item| Some((item, item.show.as_ref()?))).collect();
    let film = |show: &questions::Show| show.file.as_ref().is_some_and(|file| matches!(file.kind, Some(Kind::Video | Kind::Audio)));
    // Un extrait demandé (`start`, `end`) se joue comme un récit, même sans mots.
    if shown.iter().all(|(_, show)| show.say.iter().all(String::is_empty) && (show.start.is_none() && show.end.is_none() || shown.len() == 1)) {
        return Vec::new();
    }
    match shown.as_slice() {
        // Un document seul : des mots par page.
        [(item, show)] if show.say.len() > 1 => {
            show.say.iter().enumerate().map(|(index, say)| Step { item: item.id.clone(), page: Some(index + 1), say: say.clone(), film: false, voice: show.voice.clone() }).collect()
        }
        _ => shown.iter().map(|(item, show)| Step { item: item.id.clone(), page: None, say: show.say.join(" ").trim().to_string(), film: film(show), voice: show.voice.clone() }).collect(),
    }
}

/// La longueur de la première phrase, l’espace qui suit compris, en octets.
fn first_sentence(text: &str) -> usize {
    let mut ended = false;
    let mut spaced = false;
    for (at, c) in text.char_indices() {
        match c {
            '.' | '!' | '?' | '…' => ended = true,
            c if c.is_whitespace() => spaced = ended,
            '»' | '"' | ')' => {}
            _ if spaced => return at,
            _ => ended = false,
        }
    }
    text.len()
}

/// Le début du mot où tombe le caractère `reached`, en octets.
fn word_at(text: &str, reached: usize) -> usize {
    let mut start = 0;
    let mut spaced = true;
    for (count, (at, c)) in text.char_indices().enumerate() {
        if count > reached {
            break;
        }
        if spaced && !c.is_whitespace() {
            start = at;
        }
        spaced = c.is_whitespace();
    }
    start
}

/// Le début de la phrase où tombe le caractère `reached`, en octets.
fn sentence_at(text: &str, reached: usize) -> usize {
    let (mut start, mut ended) = (0, false);
    for (count, (at, c)) in text.char_indices().enumerate() {
        if count > reached {
            break;
        }
        match c {
            '.' | '!' | '?' | '…' => ended = true,
            c if c.is_whitespace() || matches!(c, '»' | '"' | ')') => {}
            _ if ended && text[..at].ends_with(char::is_whitespace) => (start, ended) = (at, false),
            _ => ended = false,
        }
    }
    start
}

impl Tale {
    fn of(question: &Question, rate: f32) -> Option<Self> {
        let steps = steps_of(question);
        let tale = Self { of: question.id.clone(), steps, at: 0, said: 0, run: new_run(), begun: None, lasts: 0.0, spent: None, hold: None, muted: false, done: false, rate, gaps: false, aloud: false, watching: false };
        (!tale.steps.is_empty()).then_some(tale)
    }

    fn step(&self) -> &Step {
        &self.steps[self.at]
    }

    fn rest(&self) -> &str {
        &self.step().say[self.said..]
    }

    /// Ce que la voix dit d’un trait.
    fn part(&self) -> &str {
        let rest = self.rest();
        if self.gaps { &rest[..first_sentence(rest)] } else { rest }
    }

    /// Repart : à l’étape `at`, depuis `said`.
    fn start(&mut self, at: usize, said: usize) {
        (self.at, self.said, self.run) = (at, said, new_run());
        (self.begun, self.spent, self.done, self.watching) = (None, None, false, false);
        self.lasts = 0.0;
    }

    fn pause(&mut self, hold: Hold) {
        if self.hold.is_none() {
            self.spent = self.begun.map(|begun| begun.elapsed());
        }
        self.hold = Some(hold);
    }

    /// Reprend au début de la phrase coupée ; un récit fini redit sa page.
    fn resume(&mut self) {
        // « Continue », alors qu’il raconte : il continue.
        if self.hold.take().is_none() && !self.done {
            return;
        }
        if self.done {
            return self.start(self.at, 0);
        }
        let part = self.spent.map_or(0.0, |spent| spent.as_secs_f32() / self.lasts.max(0.1)).clamp(0.0, 1.0);
        let reached = (self.part().chars().count() as f32 * part) as usize;
        let said = self.said + sentence_at(self.rest(), reached);
        let watching = self.watching;
        self.start(self.at, said);
        // La vidéo reprend où elle en est : ses mots ne se redisent pas.
        self.watching = watching;
    }

    fn state(&self) -> &'static str {
        match (self.done, self.hold, self.begun) {
            (true, ..) => "done",
            (_, Some(_), _) => "paused",
            (_, _, None) => "waiting",
            _ => "speaking",
        }
    }

    /// Le temps de lecture de ce qui reste.
    fn reading(&self) -> f32 {
        let chars = self.part().chars().count();
        if chars == 0 { GLANCE } else { (chars as f32 / self.rate).max(SHORTEST) }
    }
}

impl Pill {
    /// Le récit de ce qui est montré.
    fn tale(&self) -> Option<&Tale> {
        self.tale.as_ref().filter(|tale| self.preview.as_ref().is_some_and(|(question, _)| *question == tale.of))
    }

    /// Met le récit d’accord avec l’écran.
    pub(super) fn follow_tale(&mut self) {
        // Le texte de la question seul (AP-162) n’a pas de récit.
        let Some((of, item)) = self.preview.clone().filter(|(_, item)| !item.is_empty()) else {
            self.tale = None;
            return;
        };
        if self.tale.as_ref().is_none_or(|tale| tale.of != of) {
            let rate = self.tale.take().map_or(RATE, |tale| tale.rate);
            self.tale = self.question(&of).ok().and_then(|question| Tale::of(question, rate));
        }
        let page = self.pages().map(|pages| pages.at);
        let talks = matches!(self.phase, Phase::Listening | Phase::Typing { .. });
        let sent = self.transcribing || self.phase == Phase::Thinking;
        let Some(tale) = &mut self.tale else { return };
        // Une flèche, un clic ou des mots ont changé ce qui est devant.
        let is_front = |step: &Step| step.item == item && (page.is_none() || step.page.is_none() || step.page == page);
        if !is_front(tale.step()) {
            match tale.steps.iter().position(is_front) {
                Some(at) => {
                    if matches!(tale.hold, Some(Hold::Asked | Hold::Barged)) {
                        tale.hold = None;
                    }
                    tale.start(at, 0);
                }
                // Une page dont l’agent n’a rien dit.
                None => tale.pause(Hold::Asked),
            }
        }
        match tale.hold {
            None if talks && !tale.done => tale.pause(Hold::Hears),
            Some(Hold::Hears) if !talks && !sent => tale.resume(),
            _ => {}
        }
    }

    pub(super) fn telling(&self) -> Option<Telling> {
        let page = self.pages().map(|pages| pages.at);
        let tale = self.tale().filter(|tale| page.is_none() || tale.step().page.is_none_or(|told| Some(told) == page))?;
        Some(Telling {
            text: tale.step().say.clone(),
            said: tale.step().say[..tale.said].encode_utf16().count(),
            lasts: tale.lasts,
            state: tale.state(),
            muted: tale.muted,
            voice: tale.step().voice.as_ref().and_then(|voice| voice.name.clone()),
            voice_failed: tale.step().voice.as_ref().is_some_and(|voice| super::ties::voice_failed(&voice.id)),
        })
    }

    /// La vidéo de cette étape se regarde : ses mots sont passés.
    pub(super) fn tale_watching(&self) -> bool {
        self.tale().is_some_and(|tale| tale.watching && !tale.done)
    }

    /// L’étape de devant est une vidéo ou un son.
    pub(super) fn tale_film(&self) -> bool {
        self.tale().is_some_and(|tale| !tale.done && tale.step().film)
    }

    /// Il l’a lancée lui-même pendant les mots : la voix se tait, l’étape attend sa fin.
    pub(super) fn tale_film_taken(&mut self) {
        if !self.tale_film() {
            return;
        }
        if let Some(tale) = self.tale_mut().filter(|tale| !tale.watching) {
            (tale.watching, tale.run, tale.hold, tale.said) = (true, new_run(), None, tale.step().say.len());
        }
    }

    /// Les mots d’une étape filmée sont passés : la vidéo part. `false` : ce n’en est plus une.
    fn tale_films(&mut self, run: u64) -> bool {
        let film = self.tale_of(run).is_some_and(|tale| tale.step().film);
        if !film || self.media_front().is_none() {
            return false;
        }
        let first = self.tale.as_mut().is_some_and(|tale| {
            tale.said = tale.step().say.len();
            !std::mem::replace(&mut tale.watching, true)
        });
        if first {
            self.media_play();
        }
        true
    }

    /// « Reprends la présentation » : la vidéo de l’étape est laissée, la suivante vient.
    pub(super) fn tale_leave_film(&mut self) {
        let Some(tale) = self.tale_mut() else { return };
        (tale.watching, tale.hold, tale.said) = (true, None, tale.step().say.len());
        tale.run = new_run();
        let run = tale.run;
        self.tale_next(run);
    }

    /// Une vidéo liée prend la place : le récit attend, à son mot. `true` : il parlait.
    pub(super) fn tale_put_aside(&mut self) -> (Option<Tale>, bool) {
        if self.tale().is_none() {
            return (None, false);
        }
        let Some(mut tale) = self.tale.take() else { return (None, false) };
        let talked = !tale.done && matches!(tale.hold, None | Some(Hold::Hears));
        if talked {
            let part = tale.begun.map_or(0.0, |begun| begun.elapsed().as_secs_f32() / tale.lasts.max(0.1)).clamp(0.0, 1.0);
            let reached = (tale.part().chars().count() as f32 * part) as usize;
            tale.said += word_at(tale.rest(), reached);
            (tale.spent, tale.begun, tale.hold) = (None, None, Some(Hold::Asked));
        }
        (Some(tale), talked)
    }

    /// Retour à la diapo : il reprend au mot où il était.
    pub(super) fn tale_take_back(&mut self, tale: Option<Tale>, resumes: bool) {
        self.tale = tale;
        if resumes {
            if let Some(tale) = &mut self.tale {
                tale.hold = None;
                tale.start(tale.at, tale.said);
            }
        }
    }

    /// Le lancement que la voix doit suivre.
    fn tale_cue(&self) -> Option<u64> {
        self.tale().filter(|tale| tale.hold.is_none() && !tale.done).map(|tale| tale.run)
    }

    /// `Some(true)` : le récit montré est fini.
    pub(super) fn tale_done(&self) -> Option<bool> {
        self.tale().map(|tale| tale.done)
    }

    /// Il raconte, en ce moment.
    #[cfg(test)]
    pub(super) fn tale_talks(&self) -> bool {
        self.tale_cue().is_some()
    }

    pub(super) fn tale_steps(&self) -> usize {
        self.tale().map_or(0, |tale| tale.steps.len())
    }

    pub(super) fn tale_pause(&mut self) {
        if let Some(tale) = self.tale_mut().filter(|tale| !tale.done) {
            tale.pause(Hold::Asked);
        }
    }

    pub(super) fn tale_resume(&mut self) {
        if let Some(tale) = self.tale_mut() {
            tale.resume();
        }
    }

    /// Le récit reprend à sa première étape. `false` : pas de récit.
    pub(super) fn tale_restart(&mut self) -> bool {
        self.tale_jump(0)
    }

    /// L’étape de devant se redit depuis son premier mot.
    pub(super) fn tale_replay(&mut self) -> bool {
        self.tale().map(|tale| tale.at).is_some_and(|at| self.tale_jump(at))
    }

    /// Le récit passe à cette étape et la dit depuis son premier mot. `false` : pas de récit, ou pas cette étape.
    pub(super) fn tale_jump(&mut self, at: usize) -> bool {
        let Some(tale) = self.tale_mut().filter(|tale| at < tale.steps.len()) else { return false };
        tale.hold = None;
        tale.start(at, 0);
        let (of, step) = (tale.of.clone(), tale.steps[at].clone());
        match step.page {
            Some(page) => {
                self.turn(&Browse::Page(page));
            }
            None => self.preview = Some((of, step.item)),
        }
        true
    }

    /// Le récit sera relu de son contenu : sa voix a changé.
    pub(super) fn forget_tale(&mut self) {
        self.tale = None;
    }

    fn tale_mut(&mut self) -> Option<&mut Tale> {
        self.tale()?;
        self.tale.as_mut()
    }

    /// Un document qui défile n’a pas de pages à tourner : ses mots, si. `false` : ce n’est pas ce cas.
    pub(super) fn tale_turn(&mut self, to: &Browse) -> bool {
        let count = self.tale().map_or(0, |tale| tale.steps.iter().filter(|step| step.page.is_some()).count());
        if count < 2 || self.pages().is_some() {
            return false;
        }
        let Some(tale) = self.tale_mut() else { return false };
        let at = match to {
            Browse::Next => tale.at + 1,
            Browse::Previous => tale.at.saturating_sub(1),
            Browse::First => 0,
            Browse::Last => count - 1,
            Browse::Page(page) => page.saturating_sub(1),
            Browse::Item(_) => tale.at,
        };
        tale.hold = None;
        tale.start(at.min(count - 1), 0);
        true
    }

    fn tale_of(&mut self, run: u64) -> Option<&mut Tale> {
        self.tale_cue().filter(|cue| *cue == run)?;
        self.tale.as_mut()
    }

    /// Le document de devant est ouvert : ses pages se tournent.
    fn tale_opened(&self) -> bool {
        self.pages.is_some() || self.tale().is_none_or(|tale| tale.step().page.is_none())
    }

    /// Les mots commencent, dits ou lus en silence.
    fn tale_begins(&mut self, run: u64, muted: bool) -> Option<Duration> {
        let question = self.tale_of(run)?.of.clone();
        // La suite des mots de l’utilisateur va à celui qui raconte (AP-127).
        self.exchange = self.question(&question).ok().and_then(Exchange::of_question);
        let tale = self.tale_of(run)?;
        tale.muted = muted;
        // La voix vient d’être coupée en route : les mots continuent d’où ils en sont.
        if tale.begun.is_none() {
            tale.begun = Some(Instant::now());
            tale.lasts = tale.reading();
        }
        Some(Duration::from_secs_f32(tale.lasts).saturating_sub(tale.begun?.elapsed()))
    }

    /// La voix a tout dit : son vrai débit règle la suite.
    fn tale_measured(&mut self, run: u64) {
        let Some(tale) = self.tale_of(run) else { return };
        let (chars, took) = (tale.part().chars().count() as f32, tale.begun.map_or(0.0, |begun| begun.elapsed().as_secs_f32()));
        if chars > 40.0 && took > 1.0 {
            tale.rate = ((tale.rate + chars / took) / 2.0).clamp(RATES.0, RATES.1);
        }
    }

    /// L’étape est finie : la suivante passe devant. À la fin, rien ne se ferme.
    fn tale_next(&mut self, run: u64) -> bool {
        let count = self.pages().map(|pages| pages.count);
        let Some(tale) = self.tale_of(run) else { return false };
        let reached = tale.said + tale.part().len();
        if reached < tale.step().say.len() {
            tale.start(tale.at, reached);
            return true;
        }
        let next = tale.at + 1;
        let there = tale.steps.get(next).filter(|step| step.page.is_none() || count.is_none_or(|count| next < count)).cloned();
        let Some(step) = there else {
            tale.done = true;
            return true;
        };
        tale.start(next, 0);
        let of = tale.of.clone();
        match step.page {
            Some(page) => {
                self.turn(&Browse::Page(page));
            }
            None => self.preview = Some((of, step.item)),
        }
        true
    }

    /// Des mots dits ou tapés pendant un récit (AP-129) : « pause », « reprends », ou une question au milieu. `None` : ils
    /// se lisent comme devant tout contenu (« suivant », « la 4 », « ferme », « envoie »).
    pub(super) fn heard_in_tale(&mut self, text: &str, heard: Option<&Heard>) -> Option<Effect> {
        let screen = self.screen()?;
        let (done, asked) = self.tale().map(|tale| (tale.done, tale.hold == Some(Hold::Asked)))?;
        let aloud = is_said(text, ALOUD);
        if aloud || is_said(text, REPLAY) {
            let tale = self.tale.as_mut()?;
            tale.aloud |= aloud;
            tale.hold = None;
            tale.start(tale.at, 0);
            return Some(self.back_to_tale());
        }
        let resumes = is_said(text, RESUME);
        if resumes || is_said(text, PAUSE) {
            let tale = self.tale.as_mut()?;
            if resumes {
                tale.resume();
            } else {
                tale.pause(Hold::Asked);
            }
            return Some(self.back_to_tale());
        }
        // Un document qui défile n’a pas de pages à tourner : ses mots, si.
        let alone = self.pages().is_none().then(|| self.tale().map_or(1, |tale| tale.steps.iter().filter(|step| step.page.is_some()).count())).filter(|count| *count > 1);
        if let Some(count) = alone {
            if let Some(SpokenPreview::Browse(to)) = questions::interpret_browse(text, &screen.question, count) {
                self.tale_turn(&to);
                return Some(self.back_to_tale());
            }
        }
        let act = match (gestures::ruled(text, &screen), heard.filter(|heard| heard.holds_for(&screen))) {
            // « Vas-y », « enchaîne » : lu par Laya, il reprend un récit arrêté là où il en est.
            (Act::Words, Some(Heard { act: Act::Browse(Browse::Next), .. })) if asked => {
                self.tale.as_mut()?.resume();
                return Some(self.back_to_tale());
            }
            (Act::Words, Some(heard)) => heard.act.clone(),
            (ruled, _) => ruled,
        };
        // Le récit fini, une réponse attendue répond.
        if !matches!(act, Act::Words | Act::Named { .. }) || (done && screen.question.awaits()) {
            return None;
        }
        Some(self.asked_in_tale(&screen, text))
    }

    /// Un récit devant lui : `true` s’il parle, ou vient d’être interrompu.
    pub(super) fn tale_in_front(&self) -> Option<bool> {
        self.tale().map(|tale| !tale.done && matches!(tale.hold, None | Some(Hold::Barged)))
    }

    /// La phrase entière est-elle un ordre du récit ? Elle passe alors sans « Alfred » (AP-171).
    pub(super) fn tale_order(&self, text: &str) -> bool {
        let Some(screen) = self.screen().filter(|_| self.tale().is_some()) else { return false };
        // « Ok » ou « merci » seuls ne sont pas des ordres.
        if questions::words(text).iter().all(|word| POLITE.contains(&word.as_str())) {
            return false;
        }
        [PAUSE, RESUME, REPLAY, ALOUD].iter().any(|known| is_said(text, known)) || matches!(gestures::ruled(text, &screen), Act::Browse(_) | Act::Close)
    }

    /// Des mots par-dessus la voix : elle s’arrête.
    pub(super) fn tale_barged(&mut self) {
        if let Some(tale) = self.tale.as_mut().filter(|tale| !tale.done && tale.hold.is_none()) {
            tale.pause(Hold::Barged);
        }
    }

    /// Ces mots n’étaient pas pour le récit : il repart.
    pub(super) fn tale_goes_on(&mut self) {
        if let Some(tale) = self.tale.as_mut().filter(|tale| tale.hold == Some(Hold::Barged)) {
            tale.resume();
        }
    }

    fn back_to_tale(&mut self) -> Effect {
        self.phase = Phase::Closed;
        Effect::None
    }

    /// Une question au milieu, ou devant un contenu qui n’attend rien : elle part à celui qui le montre, la vue reste
    /// ouverte et le récit attend.
    pub(super) fn asked_in_tale(&mut self, screen: &Screen, text: &str) -> Effect {
        let place = self.tale.as_mut().map(|tale| {
            if !tale.done {
                tale.pause(Hold::Asked);
            }
            tale_context(&screen.question, tale)
        });
        let unclear = !screen.question.is_announced() && screen.question.automation.is_none() && gestures::is_short(text);
        let asks = unclear.then(|| self.unclear(screen, text));
        self.generation += 1;
        self.dismissed = None;
        self.asked = Some(text.to_string()).filter(|text| text.chars().count() <= questions::MAX_QUESTION && !text.contains('\n'));
        self.phase = Phase::Thinking;
        let answer = Answer::Words(text.to_string());
        let mut contexts = questions::shown_context(&screen.question, &answer);
        contexts.extend(place.into_iter().chain(asks));
        Effect::Send {
            conversation: Some(screen.question.conversation.clone()),
            text: format!("Devant ce que tu montres (« {} »), l’utilisateur dit : « {text} ».", screen.question.question),
            // Elle ne répond pas à la question : la vue garde ses contenus.
            question: None,
            contexts,
            said: questions::said(&screen.question, &answer),
        }
    }
}

/// Ce que l’agent apprend du récit que ces mots coupent.
fn tale_context(question: &Question, tale: &Tale) -> Value {
    let step = tale.step();
    let title = question.item(&step.item).map(|(_, item)| item.title.clone()).unwrap_or_default();
    let what = if step.page.is_some() { "page" } else { "contenu" };
    let place = format!("{what} {} sur {}", tale.at + 1, tale.steps.len());
    let state = if tale.done { format!("fini ; à l’écran : {place}") } else { format!("en pause : {place}") };
    json!({
        "title": "Récit en grand",
        "text": format!(
            "L’utilisateur regarde « {title} » en grand. Ton récit (`show.say`) est {state}. Tes mots à cet endroit : « {} » Réponds en une ou deux phrases courtes : ta réponse s’affiche et se dit, la vue reste ouverte. Ne remontre pas ces contenus et ne relance rien : l’utilisateur dit « reprends » ou « suivant ».",
            step.say
        ),
    })
}

/// Phrases exactes, dans les cinq langues. « Vas-y » seul n’y est pas : c’est un accord (`consent.rs`).
const PAUSE: &[&str] = &[
    "pause", "mets en pause", "mets sur pause", "mets pause", "fais une pause", "fais pause", "attends", "attendez", "attends un peu", "attends une seconde",
    "attends un instant", "une seconde", "un instant", "une minute", "stop", "arrête", "arrete", "arrête toi", "arrete toi",
    "wait", "wait a second", "hold on", "hang on", "one second", "one moment", "just a moment",
    "warte", "warte mal", "moment", "einen moment", "moment mal", "stopp", "halt", "pausiere",
    "pausa", "espera", "espera un momento", "un momento", "para",
    "aspetta", "aspetta un momento", "metti in pausa", "fermati", "fermo",
];
const RESUME: &[&str] = &[
    "reprends", "reprenez", "reprend", "on reprend", "tu peux reprendre", "reprends la présentation", "reprends le récit", "reprends où tu en étais",
    "continue", "continuez", "on continue", "tu peux continuer", "continue la présentation", "poursuis", "enchaîne", "la suite",
    "resume", "go on", "keep going", "carry on", "continue please",
    "weiter", "mach weiter", "weitermachen", "fortsetzen", "fahr fort", "du kannst weitermachen",
    "continúa", "continua", "sigue", "reanuda", "puedes seguir", "sigue adelante",
    "riprendi", "prosegui", "vai avanti", "puoi continuare",
];
/// L’étape depuis son premier mot.
const REPLAY: &[&str] = &["depuis le début", "reprends depuis le début", "reprends du début", "recommence", "from the beginning", "start again", "von vorne", "nochmal von vorne", "desde el principio", "dall inizio", "da capo"];
/// Il demande à l’entendre : la voix parle même pendant une réunion.
pub(super) const ALOUD: &[&str] = &[
    "raconte la à voix haute", "raconte à voix haute", "raconte la", "raconte le", "présente la", "présente le", "présente la à voix haute", "dis le à voix haute",
    "read it aloud", "read it out loud", "tell it aloud", "present it", "lies es laut vor", "erzähl es laut", "cuéntalo en voz alta", "preséntala", "raccontala ad alta voce", "presentala",
];
/// Autour d’elles, ces mots ne changent rien.
const POLITE: &[&str] = &["alfred", "ok", "okay", "stp", "svp", "please", "bitte", "por", "favor", "per", "favore", "merci"];

fn is_said(text: &str, phrases: &[&str]) -> bool {
    let said = questions::words(text);
    let bare: Vec<&str> = said.iter().map(String::as_str).filter(|word| !POLITE.contains(word)).collect();
    let phrase = bare.join(" ");
    phrases.contains(&phrase.as_str())
}

/// La voix dit un récit en ce moment.
static VOICED: AtomicBool = AtomicBool::new(false);

/// Après chaque affichage : la voix suit le récit, ou se tait avec lui.
pub(super) fn follow(state: &Arc<AppState>) {
    static PLAYED: Mutex<Option<u64>> = Mutex::new(None);
    let live = super::live::active();
    let cue = {
        let mut pill = super::pill();
        if let Some(tale) = &mut pill.tale {
            tale.gaps = live;
        }
        pill.tale_cue()
    };
    if std::mem::replace(&mut *PLAYED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), cue) == cue {
        return;
    }
    let state = state.clone();
    super::background(async move {
        if VOICED.load(Ordering::SeqCst) {
            super::ties::stop_voice().await;
        }
        let Some(run) = cue else { return };
        play(
            run,
            super::pill,
            || super::publish(&state, false),
            |phrase, title, conversation, voice, started| {
                let state = state.clone();
                async move {
                    let source = crate::kernel::i18n::tr(&crate::kernel::i18n::fr(format!("Récit : {title}")));
                    // Les mots d’un récit se lisent à l’écran : aucune trace par étape.
                    let aloud = super::pill().tale.as_ref().is_some_and(|tale| tale.aloud) || super::request::asked_aloud(&conversation);
                    let speaker = Speaker { source: Some(source), written: true, voice, aloud, ..Speaker::of_reply(&state, &conversation) };
                    VOICED.store(true, Ordering::SeqCst);
                    super::heard_over::saying(&phrase);
                    let told = say_step(&state, &phrase, &speaker, started).await;
                    super::heard_over::said();
                    VOICED.store(false, Ordering::SeqCst);
                    told
                }
            },
        )
        .await;
    });
}

/// Après une voix coupée par un bruit, sans phrase : le récit repart.
const NOTHING_SAID: Duration = Duration::from_secs(6);

/// La voix d’une étape, avec ce que l’enregistrement en cours demande. Au casque, en conversation continue, le micro
/// reste entendu et un début de parole coupe la voix. Sur des haut-parleurs, rien n’est masqué (`heard_over`). Dans
/// une réunion où il demande le récit, l’enregistrement écrit du silence, comme pour « Dire ».
async fn say_step(state: &Arc<AppState>, phrase: &str, speaker: &Speaker, started: oneshot::Sender<()>) -> Told {
    let live = super::live::active();
    let headset = live && super::live::load(state).barge_in && crate::kernel::blocking::run(|| state.port::<dyn crate::voice::api::Microphone>().headset());
    let meeting = state.port::<dyn AlfredInMeeting>();
    let started_mask = (headset || speaker.aloud && !live).then(|| meeting.speech_starts(phrase, headset).ok()).flatten();
    let masked = started_mask.is_some();
    let barge = started_mask.flatten();
    let (voiced, mut heard) = oneshot::channel();
    let voice = state.port::<dyn crate::voice::api::Speech>();
    let saying = voice.tell(state, phrase, speaker, voiced);
    tokio::pin!(saying);
    let interrupted = async {
        if let Some(barge) = barge {
            if barge.await.is_ok() {
                return;
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::pin!(interrupted);
    let mut started = Some(started);
    let told = loop {
        tokio::select! {
            told = &mut saying => break told,
            Ok(()) = &mut heard, if started.is_some() => {
                if masked {
                    meeting.speech_heard();
                }
                if let Some(started) = started.take() {
                    let _ = started.send(());
                }
            }
            _ = &mut interrupted => {
                super::pill().tale_barged();
                super::publish(state, false);
                let state = state.clone();
                super::background(async move {
                    tokio::time::sleep(NOTHING_SAID).await;
                    super::pill().tale_goes_on();
                    super::publish(&state, false);
                });
                break Told::Stopped;
            }
        }
    };
    if masked {
        meeting.speech_ends();
    }
    told
}

/// Entre deux phrases d’un récit écouté : assez pour que l’enregistreur coupe.
const HEARD_BREATH: Duration = Duration::from_millis(1_000);

/// Joue une étape, puis passe à la suivante. `say` : la voix ; elle prévient quand elle se fait entendre.
async fn play<P, V, F>(run: u64, pill: P, show: impl Fn(), say: V)
where
    P: Fn() -> crate::kernel::held::Guard<'static, Pill>,
    V: FnOnce(String, String, String, Option<String>, oneshot::Sender<()>) -> F,
    F: std::future::Future<Output = Told>,
{
    let current = || pill().tale_cue() == Some(run);
    let since = Instant::now();
    while since.elapsed() < SETTLE || (!pill().tale_opened() && since.elapsed() < OPENS_WITHIN) {
        tokio::time::sleep(TICK).await;
        if !current() {
            return;
        }
    }
    // La vidéo de l’étape se regarde déjà : ses mots sont passés.
    if pill().tale.as_ref().is_some_and(|tale| tale.run == run && tale.watching) {
        return watch(run, pill, show).await;
    }
    let Some((phrase, title, conversation, voice, film)) = ({
        let pill = pill();
        pill.tale().filter(|tale| tale.run == run).and_then(|tale| {
            let question = pill.question(&tale.of).ok()?;
            let voice = tale.step().voice.as_ref().map(|voice| voice.id.clone());
            Some((tale.part().to_string(), question.question.clone(), question.conversation.clone(), voice, tale.step().film))
        })
    }) else {
        return;
    };
    // Une vidéo sans mots part tout de suite.
    if film && phrase.is_empty() {
        return watch(run, pill, show).await;
    }
    let told = if phrase.is_empty() {
        Told::Silent
    } else {
        let (heard, starts) = oneshot::channel();
        let begins = async {
            if starts.await.is_ok() && pill().tale_begins(run, false).is_some() {
                show();
            }
        };
        tokio::join!(say(phrase, title, conversation, voice, heard), begins).0
    };
    match told {
        Told::Whole => pill().tale_measured(run),
        // Un appel, ou une voix éteinte : les mots continuent seuls.
        Told::Silent => {
            let muted = !pill().tale_of(run).is_some_and(|tale| tale.rest().is_empty());
            let Some(left) = pill().tale_begins(run, muted) else { return };
            show();
            let since = Instant::now();
            while since.elapsed() < left {
                tokio::time::sleep(TICK).await;
                if !current() {
                    return;
                }
            }
        }
        // Coupé par des mots entendus, le récit est déjà en attente : `tale_of` ne le rend plus.
        Told::Stopped => {
            if let Some(tale) = pill().tale_of(run) {
                tale.pause(Hold::Asked);
            }
            return show();
        }
    }
    let gaps = pill().tale.as_ref().is_some_and(|tale| tale.gaps);
    tokio::time::sleep(if gaps { HEARD_BREATH } else { BREATH }).await;
    let films = {
        let pill = pill();
        // Une phrase à la fois en conversation : la vidéo attend la dernière.
        pill.tale().is_some_and(|tale| tale.run == run && tale.step().film && tale.said + tale.part().len() >= tale.step().say.len())
    };
    if films {
        return watch(run, pill, show).await;
    }
    let moved = pill().tale_next(run);
    if moved {
        show();
    }
}

/// La vidéo d’une étape : le récit attend sa fin, puis passe à la suivante. Absente ou illisible, sa fiche reste le
/// temps d’un coup d’œil.
async fn watch<P>(run: u64, pill: P, show: impl Fn())
where
    P: Fn() -> crate::kernel::held::Guard<'static, Pill>,
{
    if pill().tale_films(run) {
        show();
        let since = Instant::now();
        loop {
            tokio::time::sleep(TICK).await;
            let waits = {
                let pill = pill();
                if pill.tale_cue() != Some(run) {
                    return;
                }
                !pill.media_over() && (pill.media_opened() || since.elapsed() < OPENS_WITHIN)
            };
            if !waits {
                break;
            }
        }
        if pill().media_failed() {
            tokio::time::sleep(Duration::from_secs_f32(GLANCE)).await;
        }
    }
    if pill().tale_next(run) {
        show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::held::{Guard, Mutex as Held};
    use serde_json::json;
    use std::cell::Cell;
    use std::sync::OnceLock;

    const THREE: [&str; 3] = ["Voici le chantier. Il avance bien.", "Côté coûts, la maçonnerie dépasse. Le reste tient.", "Des questions ?"];

    fn shown(args: Value) -> Pill {
        let mut pill = Pill::default();
        let question = questions::parse(&questions::spread(&args), "agent:documents", "Documents", 1).unwrap();
        pill.open_content(super::super::contents::of_question(question));
        pill.follow_tale();
        pill
    }

    fn deck() -> Pill {
        let mut pill = shown(json!({ "question": "Revue de chantier", "show": { "file": "/tmp/revue.pptx" }, "say": THREE }));
        pill.paged("1", 3);
        pill.follow_tale();
        pill
    }

    fn album() -> Pill {
        shown(json!({ "question": "Chantier", "show": [{ "image": "/a.png", "label": "Façade", "say": "La façade est finie." }, { "image": "/b.png", "label": "Toit" }] }))
    }

    /// Ce que ferait la voix : l’étape commence, puis finit.
    fn tell(pill: &mut Pill) {
        let run = pill.tale_cue().expect("rien à dire");
        pill.tale_begins(run, false).unwrap();
        assert!(pill.tale_next(run));
        pill.follow_tale();
    }

    fn at(pill: &Pill) -> (String, &'static str) {
        let told = pill.telling().unwrap();
        (told.text, told.state)
    }

    fn says(pill: &mut Pill, text: &str) -> Effect {
        pill.start_listening();
        pill.follow_tale();
        let effect = pill.route(text);
        pill.follow_tale();
        effect
    }

    /// Sa demande dite dans une conversation continue compte comme la sienne : la présentation s’ouvre et se raconte.
    #[tokio::test(flavor = "multi_thread")]
    async fn asked_in_a_conversation_it_opens_by_itself() {
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let mut pill = Pill::default();
        let (effect, _) = pill.route_said("Ok Alfred, lance la présentation", None, 0);
        let Effect::Send { said, .. } = effect else { panic!("la demande part") };
        assert_eq!(said.words.as_deref(), Some("Ok Alfred, lance la présentation"));
        super::super::request::spoke(&state, "c-recit", &said.words.unwrap());
        super::super::request::delivered(&state, "c-recit", Some("pill-1"));
        assert_eq!(super::super::request::take(&state, "c-recit", true, false), Some(super::super::request::Asked::Launch));
        assert!(!super::super::request::asked_aloud("c-recit"), "une réunion la garderait muette");
        super::super::request::spoke(&state, "c-recit", "Raconte-la à voix haute");
        assert!(super::super::request::asked_aloud("c-recit") && !super::super::request::asked_aloud("autre"));
    }

    #[test]
    fn in_a_conversation_it_tells_one_sentence_at_a_time() {
        let mut pill = deck();
        pill.tale.as_mut().unwrap().gaps = true;
        assert_eq!(pill.tale.as_ref().unwrap().part(), "Voici le chantier. ");
        tell(&mut pill);
        assert_eq!((pill.tale.as_ref().unwrap().part(), pill.pages().unwrap().at), ("Il avance bien.", 1));
        tell(&mut pill);
        assert_eq!(pill.pages().unwrap().at, 2);
    }

    /// Au milieu d’un récit écouté (AP-171) : les ordres s’appliquent, l’écho ne fait rien, un mot d’ailleurs le laisse
    /// repartir.
    #[test]
    fn over_a_tale_orders_pass_and_its_own_voice_does_not() {
        use super::super::heard_over::Over;
        use super::super::live::{over_of, Sentence};
        let mut pill = deck();
        tell(&mut pill);
        let run = pill.tale_cue().unwrap();
        pill.tale_begins(run, false).unwrap();
        let told = vec![THREE[0].to_string(), THREE[1].to_string()];
        let heard = |pill: &Pill, text: &str, track: usize| over_of(pill, &Sentence { start_ms: 0, end_ms: 500, track, text: text.into() }, &told);
        for echo in [THREE[1], THREE[0], "coté cout la maçonnerie dépasse le reste tient", "Ok Alfred, voici le chantier, il avance bien"] {
            assert_eq!(heard(&pill, echo, 0), Some(Over::Echo), "{echo}");
            assert_eq!(heard(&pill, echo, 1), Some(Over::Echo), "{echo}");
        }
        assert_eq!(heard(&pill, "côté coûts la maçonnerie dépasse le reste tient pause", 0), Some(Over::Order("pause".into())));
        for order in ["Pause", "Suivant", "La 3", "Depuis le début", "Ferme"] {
            assert_eq!(heard(&pill, order, 0), Some(Over::Order(order.into())), "{order}");
        }
        assert_eq!(heard(&pill, "Pause", 1), None, "la voix d’un autre, en visio");
        assert_eq!(heard(&pill, "Et ça coûte combien au total ?", 0), Some(Over::Speech));
        // Des mots par-dessus : la voix s’arrête ; à un autre, le récit repart où il en était.
        pill.tale_barged();
        assert_eq!((at(&pill).1, pill.tale_cue()), ("paused", None));
        pill.tale_goes_on();
        assert_eq!(at(&pill).1, "waiting");
        // En pause, « depuis le début » redit l’étape devant lui.
        pill.route("pause");
        pill.route("Depuis le début");
        assert_eq!((at(&pill).1, pill.tale.as_ref().unwrap().said), ("waiting", 0));
        pill.route("suivant");
        pill.follow_tale();
        assert_eq!(pill.pages().unwrap().at, 3);
        // Loin de tout récit et de toute voix, rien de tout cela.
        assert_eq!(over_of(&Pill::default(), &Sentence { start_ms: 0, end_ms: 500, track: 0, text: "pause".into() }, &[]), None);
    }

    /// « Montre mes notifications » parle de la pile (AP-130), pas du contenu raconté : aucun agent ne reçoit ces mots.
    #[test]
    fn notifications_are_shown_even_during_a_tale() {
        let mut pill = album();
        pill.keep(Phase::Report { report: super::super::Report { asks: true, ..super::super::Report::of("c1", "Je signe le contrat ?") } });
        assert!(matches!(says(&mut pill, "montre mes notifications"), Effect::None));
        assert!(pill.stack_view().is_some());
    }

    #[test]
    fn alfred_tells_page_after_page_and_nothing_closes_at_the_end() {
        let mut pill = deck();
        assert_eq!(at(&pill), (THREE[0].into(), "waiting"));
        tell(&mut pill);
        assert_eq!(pill.pages().unwrap().at, 2);
        assert_eq!(at(&pill), (THREE[1].into(), "waiting"));
        // La suite des mots de l’utilisateur est pour celui qui raconte (AP-127).
        assert!(pill.exchange.is_some());
        tell(&mut pill);
        tell(&mut pill);
        assert_eq!(at(&pill), (THREE[2].into(), "done"));
        assert!(pill.preview.is_some() && pill.tale_cue().is_none());
    }

    #[test]
    fn a_picture_without_words_is_shown_a_moment() {
        let mut pill = album();
        tell(&mut pill);
        assert_eq!(pill.preview.as_ref().unwrap().1, "2");
        assert_eq!(at(&pill), (String::new(), "waiting"));
        let run = pill.tale_cue().unwrap();
        assert!(pill.tale_begins(run, false).unwrap() > Duration::from_secs(3));
    }

    #[test]
    fn contents_without_words_are_not_told() {
        let pill = shown(json!({ "question": "Chantier", "show": ["/a.png", "/b.png"] }));
        assert!(pill.telling().is_none() && pill.tale_cue().is_none());
    }

    #[test]
    fn pause_waits_and_resume_starts_the_sentence_again() {
        for (pause, resume) in [("Pause", "Reprends"), ("Attends", "Alfred, continue"), ("Wait", "Go on"), ("Warte bitte", "Mach weiter"), ("Espera", "Sigue"), ("Aspetta", "Vai avanti")] {
            let mut pill = deck();
            tell(&mut pill);
            let run = pill.tale_cue().unwrap();
            pill.tale_begins(run, false).unwrap();
            // Presque tout est dit : la dernière phrase est coupée.
            let lasts = pill.tale.as_ref().unwrap().lasts;
            pill.tale.as_mut().unwrap().begun = Instant::now().checked_sub(Duration::from_secs_f32(lasts * 0.9));
            assert!(matches!(says(&mut pill, pause), Effect::None), "{pause}");
            assert_eq!(at(&pill).1, "paused", "{pause}");
            assert!(pill.tale_cue().is_none());
            assert!(matches!(says(&mut pill, resume), Effect::None), "{resume}");
            assert_eq!(at(&pill).1, "waiting", "{resume}");
            assert_eq!(pill.tale.as_ref().unwrap().rest(), "Le reste tient.", "{resume}");
            assert_eq!(pill.pages().unwrap().at, 2);
        }
    }

    #[test]
    fn speaking_pauses_and_saying_nothing_resumes() {
        let mut pill = deck();
        let run = pill.tale_cue().unwrap();
        pill.tale_begins(run, false).unwrap();
        pill.start_listening();
        pill.follow_tale();
        assert_eq!(at(&pill).1, "paused");
        pill.route("");
        pill.follow_tale();
        assert!(pill.tale_cue().is_some_and(|cue| cue != run));
        // Une saisie abandonnée aussi : Échap ferme d’abord la saisie, pas la vue.
        pill.start_typing();
        pill.follow_tale();
        assert!(pill.tale_cue().is_none());
        pill.step_back();
        pill.follow_tale();
        assert!(pill.tale_cue().is_some());
    }

    #[test]
    fn next_back_and_arrows_tell_the_new_page() {
        let mut pill = deck();
        says(&mut pill, "Suivant");
        assert_eq!(at(&pill), (THREE[1].into(), "waiting"));
        says(&mut pill, "La 3");
        assert_eq!(at(&pill).0, THREE[2]);
        says(&mut pill, "Reviens");
        assert_eq!(at(&pill).0, THREE[1]);
        // En pause, « suivant » avance et raconte.
        says(&mut pill, "Pause");
        says(&mut pill, "Suivant");
        assert_eq!(at(&pill), (THREE[2].into(), "waiting"));
        // Une flèche, pendant la pause aussi.
        says(&mut pill, "Pause");
        pill.browse(&Browse::Page(1));
        pill.follow_tale();
        assert_eq!(at(&pill), (THREE[0].into(), "waiting"));
        says(&mut pill, "Ferme");
        assert!(pill.preview.is_none() && pill.tale.is_none());
    }

    #[test]
    fn a_question_in_the_middle_keeps_the_view_and_waits() {
        let mut pill = deck();
        tell(&mut pill);
        let effect = says(&mut pill, "Pourquoi la maçonnerie dépasse ?");
        let Effect::Send { conversation, text, question, contexts, .. } = effect else { panic!("{effect:?}") };
        assert_eq!((conversation.as_deref(), question), (Some("agent:documents"), None));
        assert!(text.contains("Pourquoi la maçonnerie dépasse ?"));
        assert!(contexts.iter().any(|context| context["text"].as_str().unwrap().contains("en pause : page 2 sur 3")), "{contexts:?}");
        assert!(pill.preview.is_some());
        assert_eq!(at(&pill), (THREE[1].into(), "paused"));
        // Il répond, puis attend.
        pill.replied(pill.generation, "agent:documents", "Le terrain était plus dur.", 0, None);
        pill.follow_tale();
        assert_eq!(at(&pill).1, "paused");
        says(&mut pill, "Reprends");
        assert_eq!(at(&pill), (THREE[1].into(), "waiting"));
    }

    /// Laya lit « enchaîne donc » comme « suivant » : un récit arrêté reprend sur place, un récit en cours avance.
    #[test]
    fn a_next_read_by_laya_resumes_a_paused_tale() {
        use crate::ai::learned::gestes::Gesture;
        let heard = |pill: &Pill| Heard::read(&pill.screen().unwrap(), Gesture::Next, Act::Browse(Browse::Next));
        let mut pill = deck();
        says(&mut pill, "Pause");
        pill.start_listening();
        let next = heard(&pill);
        pill.route_heard("Bon, on y retourne", Some(&next));
        pill.follow_tale();
        assert_eq!(at(&pill), (THREE[0].into(), "waiting"));
        pill.start_listening();
        pill.follow_tale();
        let next = heard(&pill);
        pill.route_heard("Bon, on y retourne", Some(&next));
        pill.follow_tale();
        assert_eq!(at(&pill).0, THREE[1]);
    }

    /// « Lequel choisir ? » : pendant le récit une question se pose, après lui les mots répondent.
    #[test]
    fn an_awaited_answer_is_read_once_the_tale_is_done() {
        let args = json!({ "question": "Lequel choisir ?", "show": [{ "label": "Un", "body": "Devis A", "say": "Le moins cher." }, { "label": "Deux", "body": "Devis B", "say": "Le plus rapide." }] });
        let question = questions::parse(&questions::spread(&args), "c1", "Alfred", 1).unwrap();
        let mut pill = Pill::default();
        let id = question.id.clone();
        pill.enqueue(question).unwrap();
        pill.show(&id, "1").unwrap();
        pill.follow_tale();
        assert!(matches!(says(&mut pill, "Combien de jours en tout ?"), Effect::Send { question: None, .. }));
        pill.phase = Phase::Closed;
        says(&mut pill, "Reprends");
        tell(&mut pill);
        tell(&mut pill);
        assert_eq!(at(&pill).1, "done");
        assert!(matches!(says(&mut pill, "Prends le moins cher"), Effect::Send { question: Some(_), .. }));
    }

    #[test]
    fn a_letter_that_scrolls_is_told_part_after_part() {
        let mut pill = shown(json!({ "question": "Compte rendu", "show": { "file": "/tmp/cr.docx" }, "say": THREE }));
        assert!(!pill.tale_opened());
        pill.paged("1", 1);
        pill.follow_tale();
        assert!(pill.tale_opened());
        tell(&mut pill);
        assert_eq!(at(&pill).0, THREE[1]);
        says(&mut pill, "Suivant");
        assert_eq!(at(&pill).0, THREE[2]);
    }

    #[test]
    fn a_document_shorter_than_its_words_ends_on_its_last_page() {
        let mut pill = deck();
        pill.paged("1", 2);
        tell(&mut pill);
        tell(&mut pill);
        assert_eq!(at(&pill), (THREE[1].into(), "done"));
    }

    #[test]
    fn words_are_clean_and_found_at_every_level() {
        let said = |args: Value| {
            let question = questions::parse(&questions::spread(&args), "c", "Alfred", 1).unwrap();
            question.items.iter().map(|item| item.show.as_ref().unwrap().say.clone()).collect::<Vec<_>>()
        };
        assert_eq!(said(json!({ "question": "Q", "show": "/a.png", "say": "**Bonjour**\n à tous." })), [["Bonjour à tous."]]);
        assert_eq!(said(json!({ "question": "Q", "show": ["/a.png", "/b.png"], "say": ["Un.", "Deux."] })), [["Un."], ["Deux."]]);
        assert_eq!(said(json!({ "question": "Q", "show": { "file": "/a.pdf", "say": ["Un.", "", "Trois.", ""] } })), [["Un.", "", "Trois."]]);
        assert!(questions::unknown(&questions::spread(&json!({ "show": "/a.png", "say": "Un." }))).is_empty());
    }

    #[test]
    fn a_sentence_is_never_cut_in_two() {
        let text = "Un. Deux ! « Trois » est là. Voilà 3.5 jours.";
        assert_eq!(&text[sentence_at(text, 0)..], text);
        assert!(text[sentence_at(text, 6)..].starts_with("Deux"));
        assert!(text[sentence_at(text, 20)..].starts_with("« Trois") || text[sentence_at(text, 20)..].starts_with("Trois"));
        assert!(text[sentence_at(text, 999)..].starts_with("Voilà 3.5"));
    }

    type Stage = (Pill, fn() -> Guard<'static, Pill>);

    fn on_stage((pill, stage): Stage) -> fn() -> Guard<'static, Pill> {
        *stage() = pill;
        stage
    }

    macro_rules! stage {
        ($pill:expr) => {{
            fn stage() -> Guard<'static, Pill> {
                static PILL: OnceLock<Held<Pill>> = OnceLock::new();
                PILL.get_or_init(|| Held::new("essai du récit", Pill::default())).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
            }
            on_stage(($pill, stage))
        }};
    }

    /// Une voix simulée : elle prévient, parle, puis finit.
    async fn voice(told: Told, starts: bool, started: oneshot::Sender<()>) -> Told {
        if starts {
            let _ = started.send(());
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
        told
    }

    #[tokio::test]
    async fn the_voice_says_a_page_then_the_next_one_comes() {
        let pill = stage!(deck());
        let run = pill().tale_cue().unwrap();
        let heard = Mutex::new(None);
        play(run, pill, || pill().follow_tale(), |phrase, title, _, _, started| {
            *heard.lock().unwrap() = Some((phrase, title));
            voice(Told::Whole, true, started)
        })
        .await;
        assert_eq!(heard.into_inner().unwrap(), Some((THREE[0].to_string(), "Revue de chantier".to_string())));
        assert_eq!(at(&pill()), (THREE[1].into(), "waiting"));
        assert!(!pill().telling().unwrap().muted);
    }

    /// « Raconte avec ma voix », le chemin entier : l’outil de l’agent, l’annonce, la base, l’ouverture depuis la
    /// notification, chaque étape, puis la voix que reçoit le moteur. La voix se perdait à l’annonce.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_announced_tale_is_told_with_the_voice_it_was_asked_with() {
        let _one = crate::voice::elsewhere::tests::ONE.lock().await;
        crate::voice::elsewhere::tests::pretend(false, false);
        let (state, _dir) = crate::accounts::clients::testing::test_state();
        let mine = crate::voice::library::tests::add_voice(&state, "Ma voix");
        let args = json!({
            "question": "Présentation du chantier",
            "voice": "Ma voix",
            "items": [
                { "id": "a", "title": "Un", "show": { "label": "Un", "body": "Le plan.", "say": "Première diapositive avec sa voix." } },
                { "id": "b", "title": "Deux", "show": { "label": "Deux", "body": "Le budget.", "say": "Seconde diapositive avec sa voix." } },
            ],
        });
        let answer = crate::entry::agent_tools::run_tool(&state, "essai-ma-voix", "ask_user", &args).await.unwrap();
        assert_eq!((&answer["announced"], &answer["opened"]), (&json!(true), &json!(false)), "{answer}");
        let id = answer["asked"].as_str().unwrap();
        let known = super::super::pill().contents.iter().find(|known| known.question.id == id).unwrap().clone();
        // Ouvert plus tard : relu dans la base.
        let question = {
            let db = state.app_db.lock().unwrap();
            super::super::contents::write(&db, &known).unwrap();
            super::super::contents::stored_in(&db, id).unwrap().unwrap().0
        };
        assert_eq!(question, known.question);

        let mut opened = Pill::default();
        opened.open_content(question);
        opened.follow_tale();
        let pill = stage!(opened);
        let _heard = crate::voice::use_mute_voice().await;
        for said in ["Première diapositive avec sa voix.", "Seconde diapositive avec sa voix."] {
            assert_eq!(pill().telling().unwrap().voice.as_deref(), Some("Ma voix"));
            let run = pill().tale_cue().unwrap();
            play(run, pill, || pill().follow_tale(), |phrase, _, _, voice, started| {
                let state = state.clone();
                async move {
                    assert_eq!(phrase, said);
                    crate::voice::reply::tell(&state, &phrase, &Speaker { voice, written: true, ..Speaker::of_reply(&state, "essai-ma-voix") }, started).await
                }
            })
            .await;
            match crate::voice::tts::tests::voiced(said) {
                Some(crate::voice::tts::Voicing::Clone(voice)) => assert_eq!(voice.reference.file_stem().unwrap(), mine.as_str()),
                other => panic!("« {said} » dite avec {other:?}"),
            }
        }
        crate::voice::drop_voice().await;
        assert_eq!(pill().telling().unwrap().state, "done");
    }

    /// Des contenus réunis gardent chacun leur voix.
    #[test]
    fn contents_put_together_keep_their_own_voice() {
        let told = |voice: Option<&str>| {
            let args = json!({ "question": "Q", "show": { "label": "Un", "body": "Texte", "say": "Bonjour." } });
            let mut question = questions::parse(&questions::spread(&args), "c", "Alfred", 1).unwrap();
            question.told_by(&crate::voice::library::Wanted { id: voice.map(str::to_string), name: voice.map(str::to_string), hint: None });
            super::super::contents::of_question(question).items
        };
        let mut pill = Pill::default();
        pill.open_content(super::super::contents::of_items("c", "Alfred", "2 contenus", [told(Some("camille")), told(None)].concat()));
        pill.follow_tale();
        assert_eq!(pill.telling().unwrap().voice.as_deref(), Some("camille"));
        tell(&mut pill);
        assert_eq!(pill.telling().unwrap().voice, None);
    }

    /// Un appel, une réunion, le silence : la voix se tait, les mots avancent quand même.
    #[tokio::test]
    async fn without_a_voice_the_words_go_on() {
        let pill = stage!(album());
        pill().tale.as_mut().unwrap().rate = 1_000.0;
        let run = pill().tale_cue().unwrap();
        let shown = Mutex::new(Vec::new());
        let since = Instant::now();
        play(run, pill, || shown.lock().unwrap().push(pill().telling().unwrap()), |_, _, _, _, started| voice(Told::Silent, false, started)).await;
        assert!(since.elapsed().as_secs_f32() >= SHORTEST);
        let shown = shown.into_inner().unwrap();
        assert!(shown[0].muted && shown[0].state == "speaking" && shown[0].lasts >= SHORTEST, "{shown:?}");
        assert_eq!(pill().preview.as_ref().unwrap().1, "2");
    }

    #[tokio::test]
    async fn stopping_the_voice_pauses_and_another_page_ends_the_old_one() {
        let pill = stage!(deck());
        let run = pill().tale_cue().unwrap();
        play(run, pill, || pill().follow_tale(), |_, _, _, _, started| voice(Told::Stopped, true, started)).await;
        assert_eq!(at(&pill()), (THREE[0].into(), "paused"));

        let pill = stage!(deck());
        let run = pill().tale_cue().unwrap();
        pill().browse(&Browse::Page(3));
        pill().follow_tale();
        play(run, pill, || panic!("rien à montrer"), |_, _, _, _, started| voice(Told::Whole, true, started)).await;
        assert_eq!(at(&pill()).0, THREE[2]);
    }

    /// Une diapo, une vidéo avec ses mots, une vidéo sans mots, une dernière diapo (AP-179).
    fn film() -> Pill {
        let slide = |title: &str, say: &str| json!({ "label": title, "body": "Le point.", "say": say });
        shown(json!({ "question": "Revue", "show": [slide("Début", "Voici la démo."), { "label": "A", "file": "/tmp/a.mp4", "say": "Regardons." }, { "label": "B", "file": "/tmp/b.mp4", "start": 5 }, slide("Fin", "C’est tout.")] }))
    }

    /// Ce que la vue dit de la vidéo de devant.
    fn viewed(pill: &mut Pill, ended: bool, failed: bool) {
        pill.follow_media();
        let (question, item) = pill.preview.clone().unwrap();
        let serial = pill.media_view().unwrap().serial;
        pill.media_heard(&super::super::player::Heard { question, item, serial, duration: 60.0, ended, failed, ..Default::default() });
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_tale_says_its_words_then_waits_for_the_end_of_the_film() {
        for failed in [false, true] {
            let pill = stage!(film());
            tell(&mut pill());
            assert!(pill().tale_film() && !pill().tale_watching(), "les mots d’abord");
            let run = pill().tale_cue().unwrap();
            let finished = Cell::new(false);
            let played = async {
                play(run, pill, || pill().follow_media(), |_, _, _, _, started| voice(Told::Whole, true, started)).await;
                finished.set(true);
            };
            let watched = async {
                while !pill().tale_watching() || !pill().media_playing() {
                    tokio::time::sleep(TICK).await;
                }
                tokio::time::sleep(TICK * 4).await;
                assert!(pill().tale_watching() && !finished.get(), "le récit attend la fin");
                viewed(&mut pill(), !failed, failed);
            };
            tokio::join!(played, watched);
            pill().follow_tale();
            assert_eq!(pill().preview.as_ref().unwrap().1, "3", "illisible : {failed}");
        }
    }

    #[test]
    fn resume_the_show_leaves_the_film_and_a_film_without_words_starts_where_asked() {
        let mut pill = film();
        tell(&mut pill);
        pill.media_play();
        pill.follow_media();
        assert!(pill.tale_watching(), "lancée pendant les mots : la voix se tait");
        assert_eq!(pill.route("reprends la présentation"), Effect::None);
        pill.follow_tale();
        pill.follow_media();
        assert_eq!(pill.preview.as_ref().unwrap().1, "3");
        assert_eq!(pill.media_view().unwrap().seek.map(|seek| seek.at), Some(5.0));
    }
}
