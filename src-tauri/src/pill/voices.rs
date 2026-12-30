//! Les questions qu’Alfred pose lui-même sur les voix d’une réunion (AP-114) : « Qui est Locuteur 2 ? », pendant que la
//! réunion est montrée en grand, puis « Reconnaître Paul la prochaine fois ? » à chaque nouveau nom.
//!
//! Elles passent par le chemin des autres questions de la pastille : carte, boutons, phrases exactes ([`ruled`]), Laya
//! ([`read_by_laya`]), puis l’agent quand Laya n’est pas sûre ([`meant`]). La réponse agit tout de suite, sans tour d’agent.
//!
//! - **Un nom dit s’applique et s’annule** pendant quelques secondes. Il est d’abord rapproché des noms connus
//!   ([`Voices::matched`]) ; mal compris, il se montre avant d’être appliqué.
//! - **Garder une voix demande un oui clair** ([`clear`]), d’où que vienne la réponse. Un doute ne garde rien : la question
//!   reste.
//! - **Rien ne s’apprend** de ces réponses : le nom d’une personne n’est jamais un exemple (`lessons.rs`).
//! - Elles ne vivent que le temps de la réunion : ni base, ni menu des agents.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::consent::{self, plain, says};
use super::gestures::{self, Act};
use super::questions::{self, Action, Answer, Question};
use super::{Effect, Phase, Pill, Undo, UNDO_MS};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::i18n::tr;
use crate::ai::api::Gesture;
use crate::meetings::api::{is_name_word, Guess, Match, Moment, Unknown, Voices, Why};
use crate::kernel::state::AppState;

const YES: &str = "yes";
const PLAY: &str = "play";
const OTHER: &str = "other";
const KEEP: &str = "keep";
const NO: &str = "no";
/// L’« élément » d’une saisie qui attend un nom : la fenêtre le demande avec ses mots.
pub const TYPED: &str = "__name";
/// Un nom de personne, au plus.
const MAX_NAME: usize = 80;

/// Ce que demande Alfred.
#[derive(Debug, Clone, PartialEq)]
pub enum Own {
    /// De qui est la voix de ce moment ?
    Name { meeting: String, number: i64, at: Moment, guess: Option<Guess>, known: Vec<String> },
    /// Garder la voix de cette personne ?
    Keep { meeting: String, at: Moment, name: String },
}

impl Own {
    pub fn meeting(&self) -> &str {
        match self {
            Own::Name { meeting, .. } | Own::Keep { meeting, .. } => meeting,
        }
    }
}

/// Ce qu’il reste à faire hors du verrou de la pastille.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Le nom s’applique ; à la fin du délai d’« Annuler », Alfred demande s’il garde la voix.
    /// `replaces` : il corrige celui qui vient d’être donné.
    Name { question: String, meeting: String, at: Moment, name: String, replaces: bool },
    Undo { question: String, meeting: String },
    Refuse { meeting: String, at: Moment, voice: String },
    Play { meeting: String, at: Moment },
    Keep { meeting: String, at: Moment, name: String },
}

/// Un nom appliqué, tant qu’il s’annule.
#[derive(Debug, Clone)]
pub(super) struct Applied {
    question: Question,
    name: String,
}

// ---------------------------------------------------------------------------------------------------------------
// Les questions
// ---------------------------------------------------------------------------------------------------------------

/// Le premier de ces textes qui tient dans `max` caractères.
fn fitting(max: usize, texts: impl IntoIterator<Item = String>) -> Option<String> {
    texts.into_iter().find(|text| text.chars().count() <= max)
}

fn action(id: &str, label: String, primary: bool) -> Action {
    Action { id: id.into(), label, primary }
}

fn first_of(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

fn is_them(name: &str) -> String {
    tr(&format!("C’est {name}"))
}

/// Une question d’Alfred. Les mots qu’il ne comprend pas vont à `conversation`, la sienne.
fn question(id: Option<String>, own: Own, conversation: &str) -> Question {
    let (context, text, actions) = match &own {
        Own::Name { number, guess, known, .. } => {
            let text = tr(&format!("Qui est Locuteur {number} ?"));
            let play = action(PLAY, tr("Réécouter"), false);
            match guess {
                None => (None, text, vec![action(OTHER, tr("Dire son nom"), true), play]),
                Some(guess) => {
                    let (name, first) = (&guess.name, first_of(&guess.name));
                    // Le prénom suffit : les trois boutons tiennent sur une ligne. Deux Paul connus : le nom entier.
                    let shared = known.iter().any(|other| plain(other) != plain(name) && plain(first_of(other)) == plain(first));
                    let labels = if shared { [is_them(name), is_them(first)] } else { [is_them(first), is_them(name)] };
                    let yes = fitting(questions::MAX_LABEL, labels).unwrap_or_else(|| tr("Oui"));
                    let actions = vec![action(YES, yes, true), play, action(OTHER, tr("Autre nom"), false)];
                    (reason(guess), text, actions)
                }
            }
        }
        Own::Keep { name, .. } => {
            let asks = |name: &str| tr(&format!("Reconnaître {name} la prochaine fois ?"));
            let text = fitting(questions::MAX_QUESTION, [asks(name), asks(first_of(name))]).unwrap_or_else(|| tr("Garder sa voix ?"));
            (Some(tr("Sa voix reste sur ce poste")), text, vec![action(KEEP, tr("Garder"), true), action(NO, tr("Pas maintenant"), false)])
        }
    };
    Question {
        id: id.unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()),
        conversation: conversation.to_string(),
        agent: "Alfred".into(),
        context,
        question: text,
        items: Vec::new(),
        together: false,
        choices: Vec::new(),
        actions,
        sheet: None,
        done: None,
        approval: None,
        automation: None,
        passage: None,
        plan: None,
        own: Some(own),
        from_reply: false,
        full: None,
        asked_at: super::now_ms(),
        subject: None,
        request: None,
        room: None,
        note: None,
        problem: None,
        turn: None,
    }
}

/// Pourquoi ce nom, en quelques mots.
fn reason(guess: &Guess) -> Option<String> {
    let name = &guess.name;
    match &guess.why {
        Why::Sounds => fitting(questions::MAX_CONTEXT, [tr(&format!("Sa voix ressemble à celle de {name}")), tr("Une voix gardée lui ressemble")]),
        Why::Called { by, at } => {
            let (name, at) = (first_of(name), crate::meetings::api::clock(*at as i64));
            let by = by.as_ref().map(|by| tr(&format!("{} l’appelle {name} à {at}", first_of(by))));
            fitting(questions::MAX_CONTEXT, by.into_iter().chain([tr(&format!("On l’appelle {name} à {at}"))]))
        }
        Why::Said => fitting(questions::MAX_CONTEXT, [tr(&format!("J’ai compris « {name} »")), tr("Est-ce le bon nom ?")]),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Les mots
// ---------------------------------------------------------------------------------------------------------------

/// Des oui, sans « ok » : seul, il peut dire « j’ai lu ».
const AGREES: &[&str] = &[
    "oui", "ouais", "vas y", "allez y", "yes", "yeah", "yep", "go ahead", "ja", "jawohl", "si", "claro", "adelante", "vai", "certo",
];
const RIGHT: &[&str] = &[
    "c est ca", "c est bien ca", "c est lui", "c est elle", "c est bien lui", "c est bien elle", "exact", "exactement", "tout a fait", "that s him",
    "that s her", "that s right", "correct", "exactly", "right", "das stimmt", "genau", "richtig", "stimmt", "exacto", "eso es", "correcto", "es el",
    "es ella", "esatto", "e lui", "e lei", "giusto", "proprio lui", "proprio lei",
];
const KEEPS: &[&str] = &[
    "garde", "garde la", "gardez la", "garde sa voix", "garde la voix", "garder", "garder sa voix", "retiens la", "reconnais le", "reconnais la", "keep", "keep it",
    "keep the voice", "keep his voice", "keep her voice", "remember it", "behalten", "behalte sie", "behalte die stimme", "guardala", "guarda su voz", "conservala",
    "tienila", "tieni la voce", "conserva la voce",
];
/// Des oui moins courts, que Laya ou l’agent lit.
const WILLING: &[&str] = &[
    "bien sur", "bien entendu", "evidemment", "absolument", "volontiers", "avec plaisir", "je veux bien", "of course", "sure", "absolutely", "certainly", "gerne",
    "naturlich", "por supuesto", "desde luego", "con gusto", "certamente", "volentieri", "con piacere",
];
/// Mots de liaison d’un oui : « bah oui, alors garde-la ».
const EASY: &[&str] = &["alors", "bah", "ben", "donc", "super", "then", "also", "dann", "entonces", "allora"];
/// « Ne la garde pas » : la négation porte sur la voix.
const HOLDS_VOICE: &[&str] = &["garde", "gardes", "gardez", "garder", "keep", "behalte", "behalten", "guardes", "guarda", "guardala", "conserves", "tenere", "tenerla"];
const LATER: &[&str] = &[
    "plus tard", "pas maintenant", "je ne sais pas", "je sais pas", "aucune idee", "laisse", "laisse tomber", "ignore", "passe", "annule", "peu importe", "later",
    "not now", "i don t know", "no idea", "never mind", "skip", "cancel", "spater", "nicht jetzt", "ich weiss nicht", "ich weiß nicht", "egal", "abbrechen", "luego",
    "mas tarde", "ahora no", "no se", "no lo se", "dejalo", "cancela", "piu tardi", "dopo", "non ora", "non adesso", "non lo so", "non so", "lascia stare", "annulla",
];
const ANOTHER: &[&str] = &[
    "autre nom", "un autre nom", "un autre", "une autre", "autre", "quelqu un d autre", "c est quelqu un d autre", "change le nom", "corrige", "corrige le nom",
    "dire son nom", "another name", "other name", "someone else", "somebody else", "it s someone else", "ein anderer name", "anderer name", "jemand anders",
    "jemand anderes", "otro nombre", "otra persona", "es otra persona", "un altro nome", "altro nome", "qualcun altro", "un altra persona",
];
/// Un de ces mots, dans une phrase courte : il veut réécouter. Rien de grave si c’est faux.
const HEARS: &[&str] = &[
    "reecouter", "reecoute", "reecoutez", "ecouter", "entendre", "rejoue", "rejouer", "repasse", "replay", "play", "hear", "listen", "anhoren", "abspielen", "horen",
    "vorspielen", "escuchar", "escucharla", "escucharlo", "oir", "oirla", "oirlo", "reproduce", "ascoltare", "riascoltare", "risentire", "sentire", "riascolta",
];
const NEGATES: &[&str] = &["pas", "pa", "not", "isn", "nicht", "kein", "nein", "no", "non", "nan"];
/// Mots de liaison d’un « ce n’est pas Paul ».
const AROUND: &[&str] = &["c", "ce", "n", "est", "it", "s", "t", "that", "is", "isn", "das", "es", "ist", "e", "lui", "elle", "him", "her", "el", "ella", "lei", "er"];

/// Ce qui précède un nom : « non, c’est… », « il s’appelle… ».
const LEADS: &[&str] = &[
    "non", "nan", "oui", "euh", "ah", "alors", "alfred", "no", "yes", "nein", "ja", "sí", "sì", "um", "uh", "bah", "ben", "en fait", "plutôt", "actually",
];
const NAMES: &[&str] = &[
    "c'est", "c'était", "ça c'est", "il s'appelle", "elle s'appelle", "son nom est", "son nom c'est", "la voix de", "it's", "it is", "that's", "that is", "this is", "his name is",
    "her name is", "das ist", "es ist", "er heißt", "sie heißt", "es", "se llama", "è", "si chiama",
];
const POLITE_ENDS: &[&str] = &["s'il te plaît", "s'il vous plaît", "stp", "merci", "alfred", "please", "thanks", "bitte", "danke", "por favor", "gracias", "per favore", "grazie"];
/// Mots qui se glissent dans un nom.
const PARTICLES: &[&str] = &["de", "du", "des", "d'", "von", "van", "der", "den", "di", "da", "del", "della", "el", "la", "le", "ben", "y"];

/// Retire `lead` du début de `text`, s’il y est en entier.
fn after<'a>(text: &'a str, lead: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    for expected in lead.chars() {
        let said = rest.next()?;
        let same = said == expected || said.to_lowercase().eq(expected.to_lowercase()) || (expected == '\'' && said == '’');
        if !same {
            return None;
        }
    }
    let rest = rest.as_str();
    rest.chars().next().is_none_or(|next| !next.is_alphanumeric() && !matches!(next, '\'' | '’' | '-')).then_some(rest)
}

fn trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | '!' | ':' | ';' | '…' | '«' | '»' | '"'))
}

/// Ce qui reste d’une phrase sans ses mots d’entrée ni ses politesses ; `true` : elle annonçait un nom.
fn announced(text: &str) -> (&str, bool) {
    let (mut rest, mut names) = (trimmed(text), false);
    loop {
        let shorter = LEADS.iter().find_map(|lead| after(rest, lead)).or_else(|| {
            let found = NAMES.iter().filter(|_| !names).find_map(|lead| after(rest, lead));
            names |= found.is_some();
            found
        });
        match shorter {
            Some(shorter) if !trimmed(shorter).is_empty() => rest = trimmed(shorter),
            _ => break,
        }
    }
    let ends = |rest: &str| {
        POLITE_ENDS.iter().find_map(|end| {
            let from = rest.char_indices().rev().nth(end.chars().count() - 1).map(|(at, _)| at)?;
            let before = &rest[..from];
            (after(&rest[from..], end).is_some() && before.ends_with([' ', ','])).then_some(from)
        })
    };
    while let Some(from) = ends(rest) {
        rest = trimmed(&rest[..from]);
    }
    (rest, names)
}

/// Un nom de personne dit devant la question. `sure` : il s’applique ; sinon il se montre d’abord. `asked` : Alfred vient
/// de demander le nom, un seul mot en est donc un.
fn name_in(text: &str, known: &[String], asked: bool) -> Option<(String, bool)> {
    let (rest, names) = announced(text);
    let words: Vec<&str> = rest.split_whitespace().collect();
    if words.is_empty() || words.len() > 4 || rest.chars().count() > MAX_NAME {
        return None;
    }
    let found = super::ties::voices().matched(rest, known);
    if let Match::Known(name) = found {
        return Some((name, true));
    }
    // « Appelle Paul », « Très bien » : des mots de tous les jours, pas un nom.
    let written = |word: &&str| PARTICLES.contains(&word.to_lowercase().as_str()) || (is_name_word(word) && !consent::is_common(word));
    if !words.iter().all(written) || !words.iter().any(|word| is_name_word(word)) {
        return None;
    }
    if let Match::Near(name) = found {
        return Some((name, false));
    }
    // Une phrase commence toujours par une majuscule : seul, son premier mot n’est pas sûrement un nom.
    let starts = trimmed(text).starts_with(rest);
    Some((rest.to_string(), names || asked || !starts || words.len() > 1))
}

/// « C’est pas lui », « ce n’est pas Paul » : le nom proposé est faux, sans en donner un autre.
fn denies(text: &str, guess: Option<&Guess>) -> bool {
    let words = plain(text);
    let theirs = guess.map(|guess| plain(&guess.name)).unwrap_or_default();
    words.iter().any(|word| NEGATES.contains(&word.as_str())) && words.iter().all(|word| NEGATES.contains(&word.as_str()) || AROUND.contains(&word.as_str()) || theirs.contains(word))
}

/// Un vrai oui pour garder une voix : une phrase exacte, ou des mots qui disent oui et rien d’autre. Laya et l’agent
/// peuvent se tromper : une demande sans rapport, lue comme un accord, ne garde rien.
fn clear(words: &str, question: &Question) -> bool {
    let around: Vec<String> = plain(&question.question).into_iter().chain(EASY.iter().map(|word| word.to_string())).collect();
    ruled(words, question) == Some(press(KEEP)) || consent::only_agrees(words, &[AGREES, KEEPS, WILLING].concat(), &around)
}

fn press(id: &str) -> Act {
    Act::Answer(Answer::Action { id: id.into(), item: None })
}

/// Le bouton que désigne « la première », « le deuxième ».
fn ranked(text: &str, question: &Question) -> Option<Act> {
    let filler = ["le", "la", "l", "option", "reponse", "numero", "the", "one", "die", "der", "das", "el", "il", "opcion"];
    let words: Vec<String> = plain(text).into_iter().filter(|word| !filler.contains(&word.as_str())).collect();
    let [word] = words.as_slice() else { return None };
    let rank = gestures::rank_of(word, question.actions.len())?;
    question.actions.get(rank - 1).map(|action| press(&action.id))
}

/// Les phrases exactes, pour une question d’Alfred ; `None` : ce n’en est pas une.
pub(super) fn ruled(text: &str, question: &Question) -> Option<Act> {
    let own = question.own.as_ref()?;
    let label = plain(text);
    if label.is_empty() {
        return Some(Act::Words);
    }
    if let Some(action) = question.actions.iter().find(|action| plain(&action.label) == label && !text.contains('?')) {
        return Some(press(&action.id));
    }
    Some(match own {
        Own::Keep { .. } => {
            let yes = says(text, &[AGREES, KEEPS].concat());
            let has = |known: &[&str]| label.iter().any(|word| known.contains(&word.as_str()));
            let no = NEGATES.contains(&label[0].as_str()) || (has(NEGATES) && has(HOLDS_VOICE)) || says(text, LATER);
            match (yes, no, ranked(text, question)) {
                (true, false, _) => press(KEEP),
                (false, true, _) => press(NO),
                (_, _, Some(act)) => act,
                _ => Act::Words,
            }
        }
        Own::Name { guess, known, .. } => {
            let hears = label.len() <= 8 && label.iter().any(|word| HEARS.contains(&word.as_str())) && !consent::reserved(&text.replace(['?', '？', '¿'], ""), "");
            if hears {
                return Some(press(PLAY));
            }
            if text.contains(['?', '？', '¿']) {
                return Some(Act::Words);
            }
            let refuses = consent::refuses(text) || denies(text, guess.as_ref());
            if says(text, LATER) || (refuses && guess.is_none()) {
                return Some(Act::Close);
            }
            if refuses || says(text, ANOTHER) {
                return Some(press(OTHER));
            }
            if guess.is_some() && says(text, &[AGREES, RIGHT].concat()) {
                return Some(press(YES));
            }
            if let Some(act) = ranked(text, question) {
                return Some(act);
            }
            match name_in(text, known, guess.is_none()) {
                Some((name, _)) if guess.as_ref().is_some_and(|guess| is_guess(guess, &name)) => press(YES),
                Some((name, sure)) => Act::Named { name, sure },
                None => Act::Words,
            }
        }
    })
}

/// « Paul » devant « C’est Paul Meunier » : le nom proposé.
fn is_guess(guess: &Guess, name: &str) -> bool {
    let (guessed, said) = (plain(&guess.name), plain(name));
    guessed == said || (said.len() == 1 && guessed.first() == said.first())
}

/// Un geste lu par Laya, sur une question d’Alfred. Un nom se dit en toutes lettres : Laya ne le lit pas.
pub(super) fn read_by_laya(gesture: Gesture, text: &str, question: &Question) -> Option<Act> {
    let own = question.own.as_ref()?;
    let agrees = !consent::reserved(text, "");
    match (gesture, own) {
        (Gesture::Agree, Own::Name { guess: Some(_), .. }) => agrees.then(|| press(YES)),
        (Gesture::Agree, Own::Keep { .. }) => clear(text, question).then(|| press(KEEP)),
        (Gesture::Refuse, Own::Name { guess: Some(_), .. }) => Some(press(OTHER)),
        (Gesture::Refuse, Own::Keep { .. }) => Some(press(NO)),
        (Gesture::Close, _) => Some(Act::Close),
        _ => None,
    }
}

/// Ce que l’agent a compris des mots que Laya n’a pas lus. `target` : un bouton, ou le nom de la personne.
pub(super) fn meant(gesture: Gesture, target: Option<&str>, question: &Question) -> AppResult<Act> {
    let Some(own) = &question.own else { return Ok(Act::Words) };
    let named = matches!(own, Own::Name { .. });
    Ok(match gesture {
        Gesture::Agree if named && !question.actions.iter().any(|action| action.id == YES) => {
            return Err(AppError::new("Alfred ne propose aucun nom : donne-le avec `choisir --target`."));
        }
        Gesture::Agree => press(if named { YES } else { KEEP }),
        Gesture::Refuse => press(if named { OTHER } else { NO }),
        Gesture::Close => Act::Close,
        Gesture::Choose | Gesture::Change => {
            let target = target.map(str::trim).filter(|target| !target.is_empty()).ok_or_else(|| AppError::new("`target` manque : le bouton, ou le nom de la personne."))?;
            let button = question.actions.iter().find(|action| plain(&action.label) == plain(target));
            match button {
                Some(action) => press(&action.id),
                None if named => Act::Named { name: target.chars().take(MAX_NAME).collect(), sure: true },
                None => return Err(AppError::new(format!("Aucun bouton « {target} » : {}.", question.actions.iter().map(|action| action.label.as_str()).collect::<Vec<_>>().join(", ")))),
            }
        }
        _ => Act::Words,
    })
}

/// Consigne jointe aux mots que Laya n’a pas compris.
pub(super) fn context(question: &Question) -> Option<Value> {
    let own = question.own.as_ref()?;
    let gestures = match own {
        Own::Name { .. } => "`accord` (le nom proposé est le bon), `choisir --target \"Paul Meunier\"` (le nom que l’utilisateur a dit), `choisir --target \"Réécouter\"`, `refus` (un autre nom), `fermer` (plus tard), `autre`",
        Own::Keep { .. } => "`accord` (seulement un oui clair), `refus`, `autre`",
    };
    Some(json!({
        "title": "Mots dits devant une question d’Alfred",
        "text": format!(
            "Alfred lui-même a posé cette question, pendant la réunion {}. Il ne sait pas si ces mots y répondent. Commence par le lui dire, une fois : `alfred pill_gesture <geste>`, avec {gestures}. Alfred fait le geste. Si les mots demandent autre chose, réponds-y ; `alfred guide reunion` donne les outils.",
            own.meeting()
        ),
    }))
}

// ---------------------------------------------------------------------------------------------------------------
// La pastille
// ---------------------------------------------------------------------------------------------------------------

impl Pill {
    /// La question `id`, si c’est Alfred qui l’a posée.
    pub(super) fn own(&self, id: &str) -> Option<Question> {
        self.question(id).ok().filter(|question| question.own.is_some()).cloned()
    }

    /// Fait ce que veut une réponse à une question d’Alfred. `words` : les mots dits ; rien pour un bouton.
    pub(super) fn act_own(&mut self, question: Question, act: Act, words: Option<&str>) -> Effect {
        self.generation += 1;
        self.dismissed = None;
        self.preview = None;
        self.phase = Phase::Closed;
        let id = question.id.clone();
        match act {
            Act::Named { name, sure: true } => self.apply_name(question, name, false),
            Act::Named { name, sure: false } => {
                self.propose(&id, Some(Guess { name, voice: None, why: Why::Said }));
                Effect::None
            }
            Act::Answer(answer) => self.answer_own(question, answer, words),
            Act::Close | Act::Decline(_) => {
                self.forget(&id);
                Effect::None
            }
            _ => Effect::None,
        }
    }

    fn answer_own(&mut self, question: Question, answer: Answer, words: Option<&str>) -> Effect {
        let id = question.id.clone();
        let own = question.own.clone();
        let pressed = match &answer {
            Answer::Action { id, .. } => id.clone(),
            _ => String::new(),
        };
        match (own, pressed.as_str()) {
            // Le nom tapé, tel quel ou écrit comme on le connaît.
            (Some(Own::Name { known, .. }), _) if matches!(answer, Answer::Change { .. }) => {
                let Answer::Change { text, .. } = answer else { return Effect::None };
                let (typed, _) = announced(&text);
                let name = match super::ties::voices().matched(typed, &known) {
                    Match::Known(name) => name,
                    _ => typed.chars().take(MAX_NAME).collect(),
                };
                if name.is_empty() { Effect::None } else { self.apply_name(question, name, false) }
            }
            (Some(Own::Name { guess: Some(guess), .. }), YES) => self.apply_name(question, guess.name, false),
            (Some(Own::Name { meeting, at, .. }), PLAY) => Effect::Own(Step::Play { meeting, at }),
            // La saisie s’ouvre ; un nom peut aussi se dire. Le nom refusé ne se propose plus.
            (Some(Own::Name { meeting, at, guess, .. }), OTHER) => {
                self.propose(&id, None);
                self.phase = Phase::Typing { change: Some((id, TYPED.into())) };
                match guess.and_then(|guess| guess.voice) {
                    Some(voice) => Effect::Own(Step::Refuse { meeting, at, voice }),
                    None => Effect::None,
                }
            }
            (Some(Own::Keep { meeting, at, name }), KEEP) => {
                // Un doute ne garde rien : la question reste à l’écran.
                if words.is_some_and(|words| !clear(words, &question)) {
                    return Effect::None;
                }
                self.forget(&id);
                let known = tr(&format!("Je reconnaîtrai {name}"));
                self.phase = Phase::Confirmed { message: Some(known), undo: None };
                Effect::Own(Step::Keep { meeting, at, name })
            }
            (Some(Own::Keep { .. }), NO) => {
                self.forget(&id);
                Effect::None
            }
            _ => Effect::None,
        }
    }

    /// Le nom s’applique, et s’annule pendant quelques secondes.
    fn apply_name(&mut self, question: Question, name: String, replaces: bool) -> Effect {
        let Some(Own::Name { meeting, at, .. }) = question.own.clone() else { return Effect::None };
        let id = question.id.clone();
        self.answering.insert(id.clone());
        self.phase = Phase::Confirmed {
            message: Some(is_them(&name)),
            undo: Some(Undo { id: id.clone(), expires_at: super::now_ms() + UNDO_MS, waits: false }),
        };
        self.named = Some(Applied { question, name: name.clone() });
        Effect::Own(Step::Name { question: id, meeting, at, name, replaces })
    }

    /// La même question, avec un autre nom proposé, ou aucun. Elle reste à sa place.
    fn propose(&mut self, id: &str, name: Option<Guess>) {
        let Some(asked) = self.queue.iter_mut().find(|asked| asked.id == id) else { return };
        let Some(Own::Name { meeting, number, at, known, .. }) = asked.own.clone() else { return };
        let own = Own::Name { meeting, number, at, guess: name, known };
        *asked = Question { asked_at: asked.asked_at, ..question(Some(asked.id.clone()), own, &asked.conversation) };
    }

    /// « Annuler » : la voix redevient sans nom, et la question revient.
    pub(super) fn undo_name(&mut self, id: &str) -> Option<Effect> {
        let applied = self.named.take_if(|applied| applied.question.id == id)?;
        self.generation += 1;
        self.phase = Phase::Closed;
        let meeting = applied.question.own.as_ref()?.meeting().to_string();
        Some(Effect::Own(Step::Undo { question: applied.question.id, meeting }))
    }

    /// « Non », « non, c’est Julie », juste après un nom : il change, ou s’annule.
    pub(super) fn corrects_name(&mut self, text: &str) -> Option<Effect> {
        let applied = self.named.as_ref().filter(|_| consent::holds_back(text))?.clone();
        let id = applied.question.id.clone();
        let words = ruled(text, &applied.question);
        if let Some(Act::Named { name, sure: true }) = &words {
            self.generation += 1;
            return Some(self.apply_name(applied.question, name.clone(), true));
        }
        // La question revient avec le nom à vérifier, ou sans le nom refusé.
        match words {
            Some(Act::Named { name, .. }) => self.propose(&id, Some(Guess { name, voice: None, why: Why::Said })),
            Some(act) if act == press(OTHER) => self.propose(&id, None),
            _ => {}
        }
        self.undo_name(&id)
    }

    /// Le délai d’« Annuler » est passé. `Err(())` : l’utilisateur parle, il corrige peut-être ; attendre encore.
    fn name_settled(&mut self, id: &str, name: &str) -> Result<bool, ()> {
        if !self.named.as_ref().is_some_and(|applied| applied.question.id == id && applied.name == name) {
            return Ok(false);
        }
        if self.transcribing || self.phase == Phase::Listening {
            return Err(());
        }
        self.named = None;
        self.forget(id);
        if matches!(&self.phase, Phase::Confirmed { undo: Some(undo), .. } if undo.id == id) {
            self.phase = Phase::Closed;
        }
        Ok(true)
    }

    /// Le geste n’a pas pu se faire : la question revient, avec la raison.
    fn own_failed(&mut self, question: Option<&str>, message: String) {
        if let Some(id) = question {
            self.named.take_if(|applied| applied.question.id == id);
            self.release(id);
        }
        if !self.is_taken() {
            self.opened = false;
            self.phase = Phase::Failed { message, conversation: None };
        }
    }

    /// La réunion n’est plus en grand : la question sur ses voix s’en va, et reviendra avec elle.
    pub(super) fn leaves_meeting(&mut self) {
        let gone: Vec<(String, String, Moment)> = self
            .queue
            .iter()
            .filter(|question| !self.answering.contains(&question.id))
            .filter_map(|question| match &question.own {
                Some(Own::Name { meeting, at, .. }) => Some((question.id.clone(), meeting.clone(), *at)),
                _ => None,
            })
            .collect();
        for (id, meeting, at) in gone {
            self.forget(&id);
            self.asked_voices.retain(|(known, moment)| *known != meeting || *moment != at);
            if matches!(&self.phase, Phase::Typing { change: Some((typed, _)) } if *typed == id) {
                self.phase = Phase::Closed;
            }
        }
    }

    /// L’agent a lu ces mots et la question s’en va : la voix, encore sans nom, pourra se demander de nouveau.
    pub(super) fn asks_again(&mut self, id: &str) {
        let asked = self.queue.iter().find(|question| question.id == id).and_then(|question| question.own.clone());
        if let Some(Own::Name { meeting, at, .. }) = asked {
            self.asked_voices.retain(|(known, moment)| *known != meeting || *moment != at);
        }
    }

    /// Alfred a-t-il quelque chose à relire quand cette réunion change ?
    fn follows(&self, meeting: &str) -> bool {
        self.shows_meeting(meeting) || self.queue.iter().any(|question| question.own.as_ref().is_some_and(|own| own.meeting() == meeting))
    }

    fn shows_meeting(&self, meeting: &str) -> bool {
        self.meeting.as_ref().is_some_and(|big| big.id == meeting)
    }

    /// Une question sur une voix attend déjà, ou son nom s’annule encore.
    fn asks_name(&self) -> bool {
        self.named.is_some() || self.queue.iter().any(|question| matches!(question.own, Some(Own::Name { .. })))
    }

    fn ask_name(&mut self, meeting: &str, unknown: Unknown, conversation: &str) -> bool {
        if !self.shows_meeting(meeting) || self.asks_name() {
            return false;
        }
        let Unknown { number, at, guess, known } = unknown;
        self.asked_voices.push((meeting.to_string(), at));
        self.enqueue(question(None, Own::Name { meeting: meeting.to_string(), number, at, guess, known }, conversation)).is_ok()
    }

    /// Une seule fois par personne et par réunion.
    fn ask_keep(&mut self, meeting: &str, at: Moment, name: &str, conversation: &str) -> bool {
        let person = (meeting.to_string(), name.trim().to_lowercase());
        if self.asked_keeps.contains(&person) {
            return false;
        }
        self.asked_keeps.push(person);
        self.enqueue(question(None, Own::Keep { meeting: meeting.to_string(), at, name: name.to_string() }, conversation)).is_ok()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Hors du verrou
// ---------------------------------------------------------------------------------------------------------------

/// Une réunion a changé, ou vient de se montrer en grand : une question sans objet s’en va, et la voix suivante se demande.
/// La lecture se fait en arrière-plan, et seulement si la pastille s’occupe de cette réunion.
pub(crate) fn follow(state: &AppState, meeting: &str) {
    let Some(shared) = super::shared().filter(|shared| std::ptr::eq(Arc::as_ptr(shared), state)) else { return };
    if !super::pill().follows(meeting) {
        return;
    }
    let meeting = meeting.to_string();
    super::background(async move {
        match refresh(&shared, &meeting) {
            Ok(true) => {
                shared.port::<dyn crate::ai::api::Decisions>().ready(&shared);
                super::publish(&shared, false);
            }
            Ok(false) => {}
            Err(error) => log::warn!("Réunion {meeting} : voix à nommer non lues : {}", error.message),
        }
    });
}

/// `true` : ce que montre la pastille change.
fn refresh(state: &AppState, meeting: &str) -> AppResult<bool> {
    let (waiting, asked, wants) = {
        let pill = super::pill();
        let waiting: Vec<(String, Own)> = pill
            .queue
            .iter()
            .filter(|question| !pill.answering.contains(&question.id))
            .filter_map(|question| Some((question.id.clone(), question.own.clone().filter(|own| own.meeting() == meeting)?)))
            .collect();
        let asked: Vec<Moment> = pill.asked_voices.iter().filter(|(known, _)| known == meeting).map(|(_, at)| *at).collect();
        (waiting, asked, pill.shows_meeting(meeting))
    };
    let voices = state.port::<dyn Voices>();
    let mut gone = Vec::new();
    for (id, own) in &waiting {
        let still = match own {
            Own::Name { at, .. } => voices.name_at(state, meeting, *at)?.is_none(),
            Own::Keep { at, name, .. } => voices.name_at(state, meeting, *at)?.as_ref() == Some(name) && !voices.is_kept(state, name)?,
        };
        if !still {
            gone.push(id);
        }
    }
    let asks = waiting.iter().any(|(id, own)| matches!(own, Own::Name { .. }) && !gone.contains(&id));
    let next = if wants && !asks { voices.unknown(state, meeting, &asked)? } else { None };
    let conversation = match &next {
        Some(_) => super::pill_conversation(state)?,
        None => String::new(),
    };
    let mut pill = super::pill();
    let mut changed = false;
    for id in gone {
        // Une réponse est partie entre-temps : elle finit d’abord.
        if !pill.answering.contains(id) {
            changed |= pill.forget(id);
        }
    }
    if let Some(unknown) = next {
        changed |= pill.ask_name(meeting, unknown, &conversation);
    }
    Ok(changed)
}

/// Un nom vient d’être donné : Alfred demande s’il garde la voix, sauf s’il la connaît déjà.
pub(crate) fn offer(state: &AppState, meeting: &str, name: &str) -> AppResult<bool> {
    let voices = state.port::<dyn Voices>();
    if voices.is_kept(state, name)? {
        return Ok(false);
    }
    let Some(at) = voices.moment_of(state, meeting, name)? else { return Ok(false) };
    let conversation = super::pill_conversation(state)?;
    Ok(super::pill().ask_keep(meeting, at, name, &conversation))
}

/// [`offer`], puis la pastille se redessine. Une panne se note : le nom, lui, est donné.
pub(crate) fn offer_and_show(state: &Arc<AppState>, meeting: &str, name: &str) {
    match offer(state, meeting, name) {
        Ok(true) => {
            state.port::<dyn crate::ai::api::Decisions>().ready(state);
            super::hearing::show(state);
        }
        Ok(false) => {}
        Err(error) => log::warn!("Réunion {meeting} : « garder la voix » non demandé : {}", error.message),
    }
}

/// Fait l’étape. Le nom se voit avant d’être écrit ; un refus de la base le rend.
pub(super) async fn perform(state: &Arc<AppState>, step: Step) {
    let voices = state.port::<dyn Voices>();
    let done = match &step {
        Step::Name { meeting, at, name, replaces, .. } => {
            if *replaces { voices.give_instead(state, meeting, *at, name) } else { voices.give(state, meeting, *at, name) }
        }
        Step::Undo { meeting, .. } => voices.undo_naming(state, meeting),
        Step::Refuse { meeting, at, voice } => voices.refuse(state, meeting, *at, voice),
        Step::Play { meeting, at } => voices.play(state, meeting, *at),
        Step::Keep { meeting, at, name } => voices.keep(state, meeting, *at, name),
    };
    let question = match &step {
        Step::Name { question, .. } | Step::Undo { question, .. } => Some(question.as_str()),
        _ => None,
    };
    if let Err(error) = done {
        super::pill().own_failed(question, crate::kernel::i18n::translate(&error.message));
        super::hearing::show(state);
        return;
    }
    match step {
        Step::Name { question, meeting, name, .. } => {
            loop {
                tokio::time::sleep(Duration::from_millis(UNDO_MS as u64)).await;
                let settled = super::pill().name_settled(&question, &name);
                match settled {
                    Err(()) => continue,
                    Ok(true) => break,
                    // Annulé, ou changé : une autre étape s’en occupe.
                    Ok(false) => return,
                }
            }
            offer_and_show(state, &meeting, &name);
            super::hearing::show(state);
            follow(state, &meeting);
        }
        Step::Undo { question, .. } => {
            super::pill().release(&question);
            super::hearing::show(state);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::Heard;
    use super::*;

    const AT: Moment = Moment { start: 60_000, end: 66_000, track: Some(1) };

    fn paul(why: Why) -> Guess {
        Guess { name: "Paul Meunier".into(), voice: Some("v-paul".into()), why }
    }

    fn unknown(guess: Option<Guess>) -> Unknown {
        Unknown { number: 2, at: AT, guess, known: vec!["Paul Meunier".into(), "Claire".into()] }
    }

    /// La réunion en grand, et la question sur le locuteur 2.
    fn asked(guess: Option<Guess>) -> (Pill, String) {
        let mut pill = Pill::default();
        pill.enlarge("m1", None);
        assert!(pill.ask_name("m1", unknown(guess), "c-alfred"));
        let id = pill.shown().unwrap().id.clone();
        (pill, id)
    }

    fn keeps() -> (Pill, String) {
        let mut pill = Pill::default();
        assert!(pill.ask_keep("m1", AT, "Paul", "c-alfred"));
        let id = pill.shown().unwrap().id.clone();
        (pill, id)
    }

    fn named(effect: &Effect) -> Option<(&str, bool)> {
        match effect {
            Effect::Own(Step::Name { name, replaces, .. }) => Some((name, *replaces)),
            _ => None,
        }
    }

    fn kept(effect: &Effect) -> bool {
        matches!(effect, Effect::Own(Step::Keep { .. }))
    }

    #[test]
    fn alfred_asks_who_a_voice_is_with_its_reason() {
        let (pill, _) = asked(Some(paul(Why::Called { by: Some("Claire Fournier".into()), at: 723_000 })));
        let question = pill.shown().unwrap();
        assert_eq!((question.question.as_str(), question.context.as_deref()), ("Qui est Locuteur 2 ?", Some("Claire l’appelle Paul à 12:03")));
        let labels: Vec<&str> = question.actions.iter().map(|action| action.label.as_str()).collect();
        assert_eq!(labels, ["C’est Paul", "Réécouter", "Autre nom"]);
        assert!(question.actions[0].primary && question.actions.iter().all(|action| action.label.chars().count() <= questions::MAX_LABEL));
        // Ni la réunion, ni le moment, ni la voix gardée ne partent vers la fenêtre ; rien n’attend dans la base ni le menu.
        let view = serde_json::to_string(&pill.view("")).unwrap();
        assert!(!view.contains("v-paul") && !view.contains("60000") && pill.persisted().is_empty() && pill.view("").waiting.is_empty(), "{view}");
        // Sans nom à proposer, Alfred n’en invente pas.
        let (pill, _) = asked(None);
        assert_eq!(pill.shown().unwrap().actions.iter().map(|action| action.label.as_str()).collect::<Vec<_>>(), ["Dire son nom", "Réécouter"]);
        // Deux Paul connus : le bouton dit lequel.
        let mut pill = Pill::default();
        pill.enlarge("m1", None);
        let two = Unknown { known: vec!["Paul Meunier".into(), "Paul Roux".into()], ..unknown(Some(paul(Why::Sounds))) };
        assert!(pill.ask_name("m1", two, "c-alfred"));
        assert_eq!(pill.shown().unwrap().actions[0].label, "C’est Paul Meunier");
        // Un nom trop long pour un bouton.
        let long = Guess { name: "Marie-Christine de La Rochefoucauld".into(), voice: None, why: Why::Sounds };
        let (pill, _) = asked(Some(long));
        assert!(pill.shown().unwrap().actions[0].label.chars().count() <= questions::MAX_LABEL);
    }

    #[test]
    fn the_three_answers_are_said_without_an_agent() {
        for said in ["Oui", "Oui, c’est Paul", "C’est Paul", "c’est ça", "La première", "Paul Meunier", "Exactement", "Yes", "Ja, genau", "Sí", "C’est Paul Meunier."] {
            let (mut pill, _) = asked(Some(paul(Why::Sounds)));
            assert_eq!(named(&pill.route(said)), Some(("Paul Meunier", false)), "{said}");
        }
        for said in ["Réécouter", "Fais-moi réécouter", "Tu peux me la faire réécouter ?", "La deuxième", "Play it again", "Je veux l’entendre"] {
            let (mut pill, id) = asked(Some(paul(Why::Sounds)));
            assert_eq!(pill.route(said), Effect::Own(Step::Play { meeting: "m1".into(), at: AT }), "{said}");
            assert_eq!(pill.shown().map(|question| question.id.clone()), Some(id), "la question reste");
        }
        for said in ["Autre nom", "Non", "La troisième", "C’est pas lui", "Ce n’est pas Paul", "C’est quelqu’un d’autre", "No"] {
            let (mut pill, id) = asked(Some(paul(Why::Sounds)));
            assert_eq!(pill.route(said), Effect::Own(Step::Refuse { meeting: "m1".into(), at: AT, voice: "v-paul".into() }), "{said}");
            assert_eq!(pill.phase, Phase::Typing { change: Some((id.clone(), TYPED.into())) });
            // Le nom tapé s’écrit comme on le connaît.
            assert_eq!(named(&pill.route("claire")), Some(("Claire", false)));
        }
        for said in ["Plus tard", "Je ne sais pas", "Laisse tomber"] {
            let (mut pill, _) = asked(Some(paul(Why::Sounds)));
            assert_eq!(pill.route(said), Effect::None, "{said}");
            assert!(pill.shown().is_none(), "{said}");
        }
    }

    #[test]
    fn another_name_is_applied_as_it_is_said() {
        for (said, name) in [
            ("Non, c’est Julie", "Julie"),
            ("Non, c’est Julie Roux, merci", "Julie Roux"),
            ("Julie Roux", "Julie Roux"),
            ("Non, Julie", "Julie"),
            ("Elle s’appelle Anne-Sophie", "Anne-Sophie"),
            ("No, it’s Mark", "Mark"),
            ("Nein, das ist Ute", "Ute"),
            ("Non, c’est claire", "Claire"),
            ("C’est Jean de Vries", "Jean de Vries"),
        ] {
            let (mut pill, _) = asked(Some(paul(Why::Sounds)));
            assert_eq!(named(&pill.route(said)), Some((name, false)), "{said}");
        }
        // Un ordre, un avis, une question ou une phrase : l’agent lit.
        for said in ["Appelle Paul Martin", "Très bien", "Parfait", "C’est bon", "C’est qui ?", "Montre le compte rendu", "Je crois que c’est Julie ou Sophie", "Bonjour Alfred", "C’est la dame de la compta"] {
            let (mut pill, _) = asked(Some(paul(Why::Sounds)));
            assert!(matches!(pill.route(said), Effect::Send { conversation: Some(ref to), .. } if to == "c-alfred"), "{said}");
        }
    }

    #[test]
    fn an_unsure_name_is_shown_before_it_is_applied() {
        for (said, name) in [("Julie", "Julie"), ("C’est Clairo", "Claire")] {
            let (mut pill, id) = asked(Some(paul(Why::Sounds)));
            assert_eq!(pill.route(said), Effect::None, "{said}");
            let question = pill.shown().unwrap();
            assert_eq!((question.id.clone(), question.actions[0].label.clone()), (id, format!("C’est {name}")));
            assert_eq!(named(&pill.route("oui")), Some((name, false)));
        }
        // Alfred demande le nom : un seul mot suffit.
        let (mut pill, _) = asked(None);
        assert_eq!(named(&pill.route("Julie")), Some(("Julie", false)));
    }

    #[test]
    fn a_name_is_undone_or_corrected_during_its_delay() {
        let (mut pill, id) = asked(Some(paul(Why::Sounds)));
        pill.route("oui");
        assert!(matches!(&pill.phase, Phase::Confirmed { message: Some(said), undo: Some(undo) } if said == "C’est Paul Meunier" && !undo.waits && undo.id == id));
        assert!(pill.shown().is_none());
        let undo = Effect::Own(Step::Undo { question: id.clone(), meeting: "m1".into() });
        assert_eq!(pill.undo(&id), undo);
        assert_eq!(pill.undo(&id), Effect::None, "une seule fois");
        pill.release(&id);
        assert_eq!(pill.shown().map(|question| question.id.clone()), Some(id.clone()), "la question revient");
        // « Non, c’est Julie » : le premier nom s’efface, le second le remplace.
        pill.route("oui");
        assert_eq!(named(&pill.route("Non, c’est Julie")), Some(("Julie", true)));
        assert_eq!(pill.name_settled(&id, "Paul Meunier"), Ok(false), "le délai de Paul ne finit pas celui de Julie");
        // « Non » : il s’annule, et Paul n’est plus proposé.
        assert_eq!(pill.route("Non"), undo);
        pill.release(&id);
        assert_eq!(pill.shown().unwrap().actions[0].label, "Dire son nom");
    }

    #[test]
    fn the_delay_waits_for_someone_who_speaks() {
        let (mut pill, id) = asked(Some(paul(Why::Sounds)));
        pill.route("oui");
        pill.start_listening();
        assert_eq!(pill.name_settled(&id, "Paul Meunier"), Err(()));
        pill.phase = Phase::Closed;
        assert_eq!(pill.name_settled(&id, "Paul Meunier"), Ok(true));
        assert!(pill.queue.is_empty() && pill.undo(&id) == Effect::None);
    }

    #[test]
    fn a_voice_is_kept_on_a_clear_yes_only() {
        for said in ["Oui", "Oui, garde-la", "Garder", "Garde sa voix", "Oui merci", "Yes, keep it", "La première", "Sí"] {
            let (mut pill, _) = keeps();
            assert!(kept(&pill.route(said)), "{said}");
            assert!(pill.queue.is_empty());
        }
        for said in ["Non", "Non merci", "Pas maintenant", "Ne la garde pas", "Garde pas", "Plus tard", "Non, garde rien", "Nein, danke"] {
            let (mut pill, _) = keeps();
            assert_eq!(pill.route(said), Effect::None, "{said}");
            assert!(pill.queue.is_empty(), "{said}");
        }
        for said in ["Ok", "Oui ?", "Oui, si elle veut bien", "Je ne sais pas trop", "Peut-être", "Oui mais demande-lui", "Garde ?", "C’est légal ?"] {
            let (mut pill, _) = keeps();
            assert!(matches!(pill.route(said), Effect::Send { .. }), "{said}");
        }
        // Un doute lu comme un accord, par Laya ou par l’agent, ne garde rien.
        let (mut pill, id) = keeps();
        let screen = pill.screen().unwrap();
        assert_eq!(read_by_laya(Gesture::Agree, "Mouais, si tu veux", &screen.question), None);
        let heard = Heard::of(Gesture::Agree, press(KEEP), &id, None);
        assert_eq!(pill.route_heard("Mouais, si tu veux", Some(&heard)), Effect::None);
        assert_eq!(pill.shown().map(|question| question.id.clone()), Some(id.clone()), "la question reste");
        // Le bouton est un oui clair.
        assert!(kept(&pill.answer(&id, Answer::Action { id: KEEP.into(), item: None })));
    }

    /// Laya et l’agent peuvent se tromper : une demande sans rapport, lue comme un accord, ne garde aucune voix.
    #[test]
    fn a_request_misread_as_a_yes_keeps_no_voice() {
        for said in ["Montre la réunion en grand", "Vas-y, montre la réunion", "alfred meeting_show center", "Garde la réunion", "Très bien", "La voix", "Show the meeting", "Mach weiter"] {
            let (mut pill, id) = keeps();
            assert_eq!(read_by_laya(Gesture::Agree, said, pill.shown().unwrap()), None, "{said}");
            let heard = Heard::of(Gesture::Agree, press(KEEP), &id, None);
            assert_eq!(pill.route_heard(said, Some(&heard)), Effect::None, "{said}");
            assert_eq!(pill.shown().map(|question| question.id.clone()), Some(id), "la question reste : {said}");
        }
        // Un oui dit autrement passe toujours.
        for said in ["Oui, reconnais Paul la prochaine fois", "Bien sûr, garde sa voix", "Je veux bien, merci", "Yes please, of course", "Ja, gerne", "Claro, guarda su voz", "Certo, volentieri"] {
            let (mut pill, id) = keeps();
            assert_eq!(read_by_laya(Gesture::Agree, said, pill.shown().unwrap()), Some(press(KEEP)), "{said}");
            let heard = Heard::of(Gesture::Agree, press(KEEP), &id, None);
            assert!(kept(&pill.route_heard(said, Some(&heard))), "{said}");
        }
    }

    /// Laya lit le geste ; ni la phrase ni le nom ne deviennent un exemple, même corrigés.
    #[test]
    fn nothing_is_learned_from_these_answers() {
        let (mut pill, id) = asked(Some(paul(Why::Sounds)));
        let heard = Heard::of(Gesture::Agree, press(YES), &id, None);
        assert_eq!(named(&pill.route_heard("Bah oui, Paul, évidemment", Some(&heard))), Some(("Paul Meunier", false)));
        assert!(pill.made.is_none());
        pill.route("Non, c’est Julie");
        pill.undo(&id);
        assert!(pill.lessons.is_empty() && pill.made.is_none());
    }

    #[test]
    fn a_question_leaves_with_the_meeting_and_comes_back_with_it() {
        let (mut pill, _) = asked(None);
        assert!(!pill.ask_name("m1", unknown(None), "c-alfred"), "une question à la fois");
        assert!(pill.reduce(None) && pill.queue.is_empty() && pill.asked_voices.is_empty());
        assert!(!pill.ask_name("m1", unknown(None), "c-alfred"), "la réunion n’est plus en grand");
        pill.enlarge("m1", None);
        assert!(pill.ask_name("m1", unknown(None), "c-alfred"));
        // AP-167 : fermée par sa croix, elle se range : comptée, elle ne ressort pas seule.
        pill.close(super::super::Surface::Question);
        assert!(pill.shown().is_none() && pill.count() == 1 && pill.asked_voices.len() == 1);
        // « Garder sa voix ? » : une fois par personne, réunion en grand ou non.
        assert!(pill.ask_keep("m1", AT, "Paul", "c-alfred") && !pill.ask_keep("m1", AT, "paul ", "c-alfred"));
        pill.reduce(None);
        assert_eq!(pill.queue.len(), 1);
    }

    /// La question d’Alfred ne fait pas taire la réponse de son propre tour.
    #[test]
    fn an_own_question_does_not_speak_for_the_agent() {
        let (mut pill, _) = asked(None);
        pill.phase = Phase::Thinking;
        pill.generation = 7;
        pill.replied(7, "c-alfred", "C’est noté.", 0, None);
        assert_eq!(pill.phase, Phase::Reply { text: "C’est noté.".into(), reminder: None });
        assert_eq!(pill.asked_since("c-alfred", 0), None);
    }

    #[test]
    fn an_agent_reads_what_laya_did_not() {
        let (pill, _) = asked(Some(paul(Why::Sounds)));
        let question = pill.shown().unwrap();
        assert_eq!(meant(Gesture::Agree, None, question).unwrap(), press(YES));
        assert_eq!(meant(Gesture::Choose, Some("réécouter"), question).unwrap(), press(PLAY));
        assert_eq!(meant(Gesture::Choose, Some("Julie Roux"), question).unwrap(), Act::Named { name: "Julie Roux".into(), sure: true });
        assert!(meant(Gesture::Choose, None, question).is_err());
        assert!(context(question).unwrap()["text"].as_str().unwrap().contains("m1"));
        let (pill, _) = asked(None);
        assert!(meant(Gesture::Agree, None, pill.shown().unwrap()).is_err(), "aucun nom proposé");
    }

    /// Laya n’a pas compris ; l’agent dit le geste, et Alfred le fait. Rien ne s’apprend.
    #[test]
    fn the_gesture_told_by_the_agent_is_done_by_alfred() {
        let tells = |pill: &mut Pill, said: &str, gesture, target: Option<&str>| {
            let Effect::Send { contexts, .. } = pill.route(said) else { panic!("{said}") };
            assert!(contexts.last().unwrap()["text"].as_str().unwrap().contains("alfred pill_gesture"));
            let unclear = pill.unclear.last().unwrap().clone();
            pill.gestured(&unclear, gesture, target).unwrap()
        };
        let (mut pill, id) = asked(Some(paul(Why::Sounds)));
        let (effect, next) = tells(&mut pill, "Je crois que c’est Julie, du service achats", Gesture::Choose, Some("Julie Roux"));
        assert_eq!(named(&effect), Some(("Julie Roux", false)));
        assert!(next.contains("sans rien dire"), "{next}");
        // La fin du tour de l’agent ne touche pas au délai d’« Annuler ».
        pill.delivered(&id, true);
        assert_eq!(pill.name_settled(&id, "Julie Roux"), Ok(true));
        assert!(pill.lessons.is_empty() && pill.made.is_none());
        // Un doute ne garde rien, même si l’agent le lit comme un accord.
        let (mut pill, id) = keeps();
        let (effect, next) = tells(&mut pill, "Mouais, si tu veux", Gesture::Agree, None);
        assert!(effect == Effect::None && next.contains("reste affichée"), "{next}");
        pill.delivered(&id, true);
        assert_eq!(pill.shown().map(|question| question.id.clone()), Some(id));
        // Les mots parlaient d’autre chose : la question s’en va, et la voix pourra se redemander.
        let (mut pill, id) = asked(None);
        assert_eq!(tells(&mut pill, "Quand finit la réunion", Gesture::Other, None).0, Effect::None);
        pill.delivered(&id, true);
        assert!(pill.queue.is_empty() && pill.asked_voices.is_empty());
    }
}
