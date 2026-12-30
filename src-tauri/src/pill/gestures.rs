//! Ce que des mots font de ce qui est affiché (AP-110) : un bouton, un choix, un accord, « suivant »… Deux lectures, dans
//! cet ordre : les phrases exactes ([`ruled`], immédiat, sans modèle), puis Laya pour toutes les autres
//! ([`understand`], décision `pastille/geste`). Laya ne donne que le genre du geste ; lequel (un rang, un libellé, un
//! titre) se lit dans les mots. Ce qui n’est pas sûr reste des mots pour l’agent.
//!
//! La lecture du modèle se fait hors du verrou de la pastille. Au retour, elle ne vaut que pour la même question et le
//! même contenu devant.

use std::collections::HashSet;
use std::sync::Arc;

use super::consent;
use super::questions::{self, Answer, Browse, Item, Question, Spoken, SpokenPreview};
use super::{voices, Pill};
use crate::kernel::error::{AppError, AppResult};
use super::ties::laya;
use crate::ai::api::{Gesture, GESTURE_MAX_WORDS};
use crate::kernel::state::AppState;

/// Ce que des mots font de la question ou du contenu affiché.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Browse(Browse),
    Close,
    /// Le contenu de cet élément s’ouvre.
    Show(String),
    /// L’accord pour l’action de cet élément.
    Approve(String),
    Decline(String),
    Change { item: String, text: String },
    /// « Modifie », sans dire quoi : la saisie s’ouvre.
    AskChange(String),
    /// Un élément, un choix ou un bouton.
    Answer(Answer),
    /// Le nom d’une voix, pour une question d’Alfred (`voices.rs`). `sure` : il s’applique ; sinon il se montre d’abord.
    Named { name: String, sure: bool },
    /// Rien de reconnu : l’agent interprète.
    Words,
}

/// Ce qui est affiché quand les mots arrivent : la question, et le contenu devant s’il y en a un.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub question: Question,
    pub front: Option<String>,
    /// Les pages du seul document montré ; 1 s’il ne se parcourt pas.
    pub pages: usize,
}

impl Screen {
    /// Il y a un suivant et un précédent : plusieurs contenus, ou les pages d’un seul.
    fn has_several(&self) -> bool {
        self.pages > 1 || self.question.items.iter().filter(|item| item.show.is_some()).count() > 1
    }

    /// L’élément dont « envoie » parle, et le libellé de son bouton.
    fn proposed(&self) -> Option<(&Item, &str)> {
        let item = match &self.front {
            Some(front) => self.question.item(self.question.meant(front)?)?.1,
            None => self.question.proposal()?.0,
        };
        let action = item.show.as_ref()?.action.as_ref()?;
        Some((item, &action.label))
    }

    /// Le bouton principal de la carte.
    fn primary(&self) -> Option<&questions::Action> {
        self.question.actions.iter().find(|action| action.primary && action.id != questions::SHOW_ACTION)
    }

    fn is(&self, question: &str, front: Option<&str>) -> bool {
        self.question.id == question && self.front.as_deref() == front
    }
}

/// Un geste compris par Laya, pour l’écran qu’elle a lu.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    question: String,
    front: Option<String>,
    pub gesture: Gesture,
    pub act: Act,
}

impl Heard {
    /// Un geste tel que Laya l’aurait lu.
    #[cfg(test)]
    pub fn read(screen: &Screen, gesture: Gesture, act: Act) -> Self {
        Self { question: screen.question.id.clone(), front: screen.front.clone(), gesture, act }
    }

    /// Vaut encore pour ce qui est affiché maintenant.
    pub fn holds_for(&self, screen: &Screen) -> bool {
        screen.is(&self.question, self.front.as_deref())
    }
}

/// Les phrases exactes.
pub fn ruled(text: &str, screen: &Screen) -> Act {
    // Devant le texte de la question seul (AP-162), les mots répondent comme sur sa carte ; « ferme » et « suivant »
    // parlent de la vue.
    if screen.front.as_deref() == Some("") {
        return match questions::interpret_browse(text, &screen.question, screen.pages) {
            Some(SpokenPreview::Browse(Browse::Next)) => Act::Browse(Browse::Next),
            Some(SpokenPreview::Close) => Act::Close,
            _ => ruled(text, &Screen { question: screen.question.clone(), front: None, pages: 1 }),
        };
    }
    let question = &screen.question;
    if let Some(act) = voices::ruled(text, question) {
        return act;
    }
    let Some(front) = &screen.front else {
        return match questions::interpret(text, question) {
            Spoken::Pick(rank) => match (question.items.get(rank - 1), question.choices.get(rank - 1)) {
                (Some(item), _) => Act::Answer(Answer::Item(item.id.clone())),
                (None, Some(choice)) => Act::Answer(Answer::Choice(choice.id.clone())),
                _ => Act::Words,
            },
            Spoken::Show(rank) => question.items.get(rank - 1).map_or(Act::Words, |item| Act::Show(item.id.clone())),
            Spoken::Action(id) => Act::Answer(Answer::Action { id, item: None }),
            Spoken::Free => carded(text, screen),
        };
    };
    match questions::interpret_browse(text, question, screen.pages) {
        Some(SpokenPreview::Browse(to)) => return Act::Browse(to),
        Some(SpokenPreview::Close) => return Act::Close,
        _ => {}
    }
    let Some(item) = question.meant(front).map(str::to_string) else { return Act::Words };
    let label = screen.proposed().map(|(_, label)| label);
    match questions::interpret_preview(text, label) {
        SpokenPreview::Approve if label.is_some() => Act::Approve(item),
        SpokenPreview::Approve | SpokenPreview::Free | SpokenPreview::Browse(_) | SpokenPreview::Close => Act::Words,
        SpokenPreview::Decline => Act::Decline(item),
        SpokenPreview::Change(change) if change.is_empty() => Act::AskChange(item),
        SpokenPreview::Change(text) => Act::Change { item, text },
    }
}

/// « Oui », « envoie », « non » dits devant une carte : pour la proposition qu’elle montre, ou son bouton principal.
fn carded(text: &str, screen: &Screen) -> Act {
    if let Some((item, label)) = screen.proposed() {
        return match questions::interpret_preview(text, Some(label)) {
            SpokenPreview::Approve => Act::Approve(item.id.clone()),
            SpokenPreview::Decline => Act::Decline(item.id.clone()),
            _ => Act::Words,
        };
    }
    match screen.primary() {
        Some(action) if consent::agrees(text) => Act::Answer(Answer::Action { id: action.id.clone(), item: None }),
        _ => Act::Words,
    }
}

/// Ce que fait un geste lu par Laya sur cet écran, s’il y est possible et si les mots disent lequel sans hésiter.
/// `known` : les mots déjà entendus dans un accord ([`crate::ai::api::Decisions::agreements`]).
pub fn act(gesture: Gesture, text: &str, screen: &Screen, known: &HashSet<String>) -> Option<Act> {
    let question = &screen.question;
    if question.own.is_some() {
        return voices::read_by_laya(gesture, text, question);
    }
    match gesture {
        Gesture::Other => None,
        Gesture::Agree => {
            if let Some((item, label)) = screen.proposed() {
                return consent::may_agree(text, known, label).then(|| Act::Approve(item.id.clone()));
            }
            let action = screen.primary().filter(|_| screen.front.is_none())?;
            consent::may_agree(text, known, &action.label).then(|| Act::Answer(Answer::Action { id: action.id.clone(), item: None }))
        }
        Gesture::Refuse => screen.proposed().map(|(item, _)| Act::Decline(item.id.clone())),
        Gesture::Change => screen.proposed().map(|(item, _)| Act::Change { item: item.id.clone(), text: text.to_string() }),
        Gesture::Next | Gesture::Previous if screen.front.is_none() || !screen.has_several() => None,
        Gesture::Next => Some(Act::Browse(Browse::Next)),
        Gesture::Previous => Some(Act::Browse(Browse::Previous)),
        Gesture::Close => screen.front.is_some().then_some(Act::Close),
        Gesture::See if screen.pages > 1 => page_in(text).map(|page| Act::Browse(Browse::Page(page))),
        Gesture::See => {
            let shows: Vec<(usize, &Item)> = question.items.iter().enumerate().filter(|(_, item)| item.show.is_some()).collect();
            let names: Vec<Name> = shows.iter().map(|(rank, item)| Name { rank: rank + 1, text: described(item) }).collect();
            let item = match (named(text, &names), shows.as_slice()) {
                (Named::One(index), _) => shows[index].1,
                (Named::None, [(_, only)]) if screen.front.is_none() => only,
                _ => return None,
            };
            if consent::reserved(text, &described(item)) && !text.contains('?') {
                return None;
            }
            Some(match screen.front {
                Some(_) => Act::Browse(Browse::Item(item.id.clone())),
                None => Act::Show(item.id.clone()),
            })
        }
        Gesture::Choose if screen.front.is_some() => None,
        Gesture::Choose => {
            let (names, mut answers) = options(question);
            let Named::One(index) = named(text, &names) else { return None };
            let answer = answers.swap_remove(index);
            let label = &names[index].text;
            let free = match &answer {
                // Un bouton agit, et un choix qui a une action préparée aussi : même prudence qu’un accord.
                Answer::Action { .. } => consent::may_agree(text, known, label),
                answer if super::prepared::of(question, answer).is_some() => consent::may_agree(text, known, label),
                _ => !consent::reserved(text, label),
            };
            free.then_some(Act::Answer(answer))
        }
    }
}

/// La page que ces mots nomment, si un seul nombre s’y lit.
fn page_in(text: &str) -> Option<usize> {
    let mut numbers = text.split(|c: char| !c.is_alphanumeric()).filter_map(|word| word.parse::<usize>().ok());
    numbers.next().filter(|page| *page > 0 && numbers.next().is_none())
}

/// Ce qui se choisit : éléments, choix, boutons.
fn options(question: &Question) -> (Vec<Name>, Vec<Answer>) {
    let items = question.items.iter().enumerate().map(|(rank, item)| (Name { rank: rank + 1, text: described(item) }, Answer::Item(item.id.clone())));
    let choices = question.choices.iter().enumerate().map(|(rank, choice)| (Name { rank: rank + 1, text: choice.label.clone() }, Answer::Choice(choice.id.clone())));
    // Un bouton n’a pas de rang : « le deuxième » parle d’un élément ou d’un choix.
    let buttons = question
        .actions
        .iter()
        .filter(|action| action.id != questions::SHOW_ACTION)
        .map(|action| (Name { rank: 0, text: action.label.clone() }, Answer::Action { id: action.id.clone(), item: None }));
    items.chain(choices).chain(buttons).unzip()
}

/// Ces mots désignent-ils quelque chose de la carte : un élément, un choix, un bouton ?
pub fn names_something(text: &str, screen: &Screen) -> bool {
    named(text, &options(&screen.question).0) != Named::None
}

/// Les gestes possibles sur cet écran, pour l’agent qui lit les mots à la place de Laya.
pub fn possible(screen: &Screen) -> Vec<Gesture> {
    let question = &screen.question;
    let shows = question.items.iter().filter(|item| item.show.is_some()).count();
    let front = screen.front.is_some();
    let proposed = screen.proposed().is_some();
    let all = [
        (proposed || (!front && screen.primary().is_some()), Gesture::Agree),
        (proposed, Gesture::Refuse),
        (proposed, Gesture::Change),
        (front && screen.has_several(), Gesture::Next),
        (front && screen.has_several(), Gesture::Previous),
        (shows > usize::from(front) || screen.pages > 1, Gesture::See),
        (front, Gesture::Close),
        (!front && !options(question).0.is_empty(), Gesture::Choose),
        (true, Gesture::Other),
    ];
    all.into_iter().filter_map(|(can, gesture)| can.then_some(gesture)).collect()
}

/// Ce que l’agent a compris des mots `text`. `target` : le numéro ou le libellé, pour choisir ou montrer. Une erreur dit
/// ce qui n’est pas à l’écran.
pub fn meant_by_agent(gesture: Gesture, text: &str, target: Option<&str>, screen: &Screen) -> AppResult<Act> {
    let question = &screen.question;
    if question.own.is_some() {
        return voices::meant(gesture, target, question);
    }
    let absent = |what: &str| AppError::new(format!("Rien à l’écran pour ce geste : {what}."));
    let item = || screen.proposed().map(|(item, _)| item.id.clone()).unwrap_or_default();
    let find = |names: &[Name]| {
        let target = target.ok_or_else(|| AppError::new("`target` manque : le numéro ou le libellé."))?;
        match named(target, names) {
            Named::One(index) => Ok(index),
            _ => Err(AppError::new(format!("« {target} » ne désigne pas une seule chose à l’écran : donne le numéro ou le libellé entier."))),
        }
    };
    let open = |to: Browse| if screen.front.is_some() { Ok(Act::Browse(to)) } else { Err(absent("aucun contenu n’est ouvert")) };
    match gesture {
        Gesture::Agree => match (screen.proposed(), screen.primary()) {
            (Some((item, _)), _) => Ok(Act::Approve(item.id.clone())),
            (None, Some(action)) => Ok(Act::Answer(Answer::Action { id: action.id.clone(), item: None })),
            (None, None) => Err(absent("aucune action n’est proposée")),
        },
        Gesture::Refuse => Ok(Act::Decline(item())),
        Gesture::Change => Ok(Act::Change { item: item(), text: text.to_string() }),
        Gesture::Next => open(Browse::Next),
        Gesture::Previous => open(Browse::Previous),
        Gesture::Close => screen.front.is_some().then_some(Act::Close).ok_or_else(|| absent("aucun contenu n’est ouvert")),
        Gesture::See if screen.pages > 1 => {
            let page = target.or(Some(text)).and_then(page_in);
            page.map(|page| Act::Browse(Browse::Page(page))).ok_or_else(|| AppError::new("`target` manque : le numéro de la page."))
        }
        Gesture::See => {
            let shows: Vec<(usize, &Item)> = question.items.iter().enumerate().filter(|(_, item)| item.show.is_some()).collect();
            let names: Vec<Name> = shows.iter().map(|(rank, item)| Name { rank: rank + 1, text: described(item) }).collect();
            let id = shows[find(&names)?].1.id.clone();
            Ok(if screen.front.is_some() { Act::Browse(Browse::Item(id)) } else { Act::Show(id) })
        }
        Gesture::Choose => {
            let (names, mut answers) = options(question);
            Ok(Act::Answer(answers.swap_remove(find(&names)?)))
        }
        Gesture::Other => Ok(Act::Words),
    }
}

/// Le geste que fait `act` ; `None` : des mots pour l’agent.
pub fn gesture_of(act: &Act) -> Option<Gesture> {
    Some(match act {
        Act::Browse(Browse::Next) => Gesture::Next,
        Act::Browse(Browse::Previous) => Gesture::Previous,
        Act::Browse(_) | Act::Show(_) => Gesture::See,
        Act::Close => Gesture::Close,
        Act::Approve(_) => Gesture::Agree,
        Act::Decline(_) => Gesture::Refuse,
        Act::Change { .. } | Act::AskChange(_) => Gesture::Change,
        Act::Answer(_) => Gesture::Choose,
        // Le nom d’une personne n’est jamais un exemple.
        Act::Named { .. } | Act::Words => return None,
    })
}

/// Le champ qui dit de qui vient un mail, dans les cinq langues (`reading/people.ts`).
const SENDERS: [&str; 8] = ["de", "from", "von", "da", "expéditeur", "absender", "remitente", "mittente"];

/// Le nom d’un élément tel que l’utilisateur le lit : titre, nom du contenu, petite ligne, expéditeur (« celui de Paul »).
pub(super) fn described(item: &Item) -> String {
    let show = item.show.as_ref();
    let label = show.map(|show| show.label.as_str()).unwrap_or_default();
    let caption = show.and_then(|show| show.caption.as_deref()).unwrap_or_default();
    let from = show
        .and_then(|show| show.fields.iter().find(|field| SENDERS.contains(&field.label.trim().to_lowercase().as_str())))
        // Le nom suffit : une adresse ajouterait ses mots (« exemple », « com ») à ceux de l’élément.
        .map(|field| field.value.split('<').next().unwrap_or_default().trim())
        .unwrap_or_default();
    format!("{} {label} {caption} {from}", item.title)
}

/// Un nom à l’écran, et son rang (0 : aucun).
struct Name {
    rank: usize,
    text: String,
}

#[derive(Debug, PartialEq)]
enum Named {
    One(usize),
    None,
    /// Deux noms, ou un rang et un nom qui ne vont pas ensemble : l’agent demandera.
    Unclear,
}

/// « Le dernier », dans les cinq langues, sans accents.
pub(super) const LAST: &[&str] = &["dernier", "derniere", "last", "letzte", "letzten", "letztes", "ultimo", "ultima"];

/// Rang de 1 à 9 dit par un mot, dans les cinq langues, sans accents. « Un » n’en est pas un : c’est aussi un article.
pub(super) fn ordinal(word: &str) -> Option<usize> {
    const RANKS: [&[&str]; 9] = [
        &["premier", "premiere", "first", "1er", "1re", "erste", "ersten", "erster", "erstes", "primero", "primera", "primer", "primo", "prima"],
        &["deux", "deuxieme", "second", "seconde", "two", "zwei", "zweite", "zweiten", "zweites", "dos", "segundo", "segunda", "due", "secondo", "seconda"],
        &["trois", "troisieme", "three", "third", "drei", "dritte", "dritten", "drittes", "tres", "tercero", "tercera", "tercer", "tre", "terzo", "terza"],
        &["quatre", "quatrieme", "four", "fourth", "vier", "vierte", "vierten", "viertes", "cuatro", "cuarto", "cuarta", "quattro", "quarto", "quarta"],
        &["cinq", "cinquieme", "five", "fifth", "funf", "funfte", "funften", "cinco", "quinto", "quinta", "cinque"],
        &["six", "sixieme", "sixth", "sechs", "sechste", "sechsten", "seis", "sexto", "sexta", "sei", "sesto", "sesta"],
        &["sept", "septieme", "seven", "seventh", "sieben", "siebte", "siebten", "siete", "septimo", "septima", "sette", "settimo", "settima"],
        &["huit", "huitieme", "eight", "eighth", "acht", "achte", "achten", "ocho", "octavo", "octava", "otto", "ottavo", "ottava"],
        &["neuf", "neuvieme", "nine", "ninth", "neun", "neunte", "neunten", "nueve", "noveno", "novena", "nove", "nono", "nona"],
    ];
    RANKS.iter().position(|words| words.contains(&word)).map(|index| index + 1)
}

/// Le rang dit par un mot, ou écrit en chiffres, parmi `count` lignes.
pub(super) fn rank_of(word: &str, count: usize) -> Option<usize> {
    if LAST.contains(&word) {
        return (count > 0).then_some(count);
    }
    word.parse().ok().or_else(|| ordinal(word)).filter(|rank| (1..=count).contains(rank))
}

/// Le seul nom que ces mots désignent : par son rang, ou par des mots qu’aucun autre ne porte.
fn named(text: &str, names: &[Name]) -> Named {
    let said = consent::plain(text);
    let labels: Vec<Vec<String>> = names.iter().map(|name| consent::plain(&name.text)).collect();
    let tells = |word: &String| word.chars().count() >= 3 || word.chars().all(|c| c.is_ascii_digit());
    let mut found: Vec<usize> = Vec::new();
    let mut used: Vec<&String> = Vec::new();
    for word in said.iter().filter(|word| tells(word)) {
        let holders: Vec<usize> = (0..names.len()).filter(|index| labels[*index].iter().any(|known| consent::close(known, word))).collect();
        if let [only] = holders.as_slice() {
            used.push(word);
            found.push(*only);
        }
    }
    let count = names.iter().map(|name| name.rank).max().unwrap_or(0);
    for word in said.iter().filter(|word| !used.contains(word)) {
        let holders: Vec<usize> = match rank_of(word, count) {
            Some(rank) => (0..names.len()).filter(|index| names[*index].rank == rank).collect(),
            None => continue,
        };
        match holders.as_slice() {
            [only] => found.push(*only),
            _ => return Named::Unclear,
        }
    }
    found.sort_unstable();
    found.dedup();
    match found.as_slice() {
        [] => Named::None,
        [only] => Named::One(*only),
        _ => Named::Unclear,
    }
}

impl Pill {
    /// Ce qui est affiché et que des mots peuvent actionner : ni une carte d’autorisation (ses mots exacts seulement), ni
    /// une modification en cours de saisie.
    pub(super) fn screen(&self) -> Option<Screen> {
        if matches!(self.phase, super::Phase::Typing { change: Some(_) }) {
            return None;
        }
        if let Some((question, front)) = &self.preview {
            return self.question(question).ok().map(|question| Screen {
                question: question.clone(),
                front: Some(front.clone()),
                pages: self.pages().map_or(1, |pages| pages.count),
            });
        }
        self.in_words_reach().filter(|question| question.approval.is_none()).map(|question| Screen { question: question.clone(), front: None, pages: 1 })
    }
}

/// Assez court pour un geste : au-delà, une réponse pour l’agent, sans rien à apprendre.
pub fn is_short(text: &str) -> bool {
    text.chars().count() <= GESTURE_MAX_WORDS && !text.contains('\n')
}

/// Lit avec Laya les mots que les règles ne comprennent pas, pour ce qui est affiché. `None` : rien d’affiché, déjà
/// compris, pas sûr, ou modèle absent, froid, lent ou en panne. Les mots vont alors à l’agent.
pub(super) async fn understand(state: &Arc<AppState>, text: &str) -> Option<Heard> {
    let text = text.trim();
    // La couche de décision (AP-174) : une action reconnue se fera au passage des mots, sans autre lecture.
    super::orders::learn_voices(state);
    if super::orders::decide(state, text).await.is_some() {
        return None;
    }
    let (screen, old) = {
        let pill = super::pill();
        let screen = pill.screen()?;
        let old = pill.is_old(&screen);
        (screen, old)
    };
    // Un ordre d’affichage (AP-171) se fait sans attendre le modèle.
    let ordered = super::pill().takes_order(text, super::ties::speaking());
    if text.is_empty() || ordered || ruled(text, &screen) != Act::Words || !old && super::contents::asked_on(text, &screen).is_some() {
        return None;
    }
    let gesture = laya().read_gesture(state, text).await?;
    if gesture == Gesture::Other {
        // Devant une vieille question : une nouvelle demande, sans rien demander à l’agent.
        return old.then(|| Heard { question: screen.question.id, front: None, gesture, act: Act::Words });
    }
    // « Montre-moi… », « change… » nomment une chose qui peut être ailleurs : devant une vieille question, le modèle tranche.
    if old && matches!(gesture, Gesture::See | Gesture::Change) {
        return None;
    }
    let known = crate::kernel::blocking::run(|| laya().agreements(state));
    let act = act(gesture, text, &screen, &known)?;
    Some(Heard { question: screen.question.id, front: screen.front, gesture, act })
}

#[cfg(test)]
impl Heard {
    pub fn of(gesture: Gesture, act: Act, question: &str, front: Option<&str>) -> Self {
        Self { question: question.to_string(), front: front.map(str::to_string), gesture, act }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::ai::learned::gestes;

    fn screen(args: Value, front: Option<&str>) -> Screen {
        Screen { question: questions::parse(&args, "c1", "Mails", 0).unwrap(), front: front.map(str::to_string), pages: 1 }
    }

    fn known() -> HashSet<String> {
        let starts = gestes::starts();
        consent::vocabulary(starts.iter().filter(|example| example.label == "accord").map(|example| example.text.as_str()))
    }

    fn done(gesture: Gesture, text: &str, screen: &Screen) -> Option<Act> {
        act(gesture, text, screen, &known())
    }

    /// Trois mails à lire, dont un avec une réponse à envoyer.
    fn mails(front: Option<&str>) -> Screen {
        let show = |label: &str| json!({ "label": label, "body": "Bonjour." });
        let mut reply = show("Réponse à Boris");
        reply["action"] = json!({ "label": "Envoyer", "irreversible": true });
        let items = json!([
            { "id": "a", "title": "Jenkins", "show": show("Build cassé") },
            { "id": "b", "title": "Boris", "show": reply },
            { "id": "c", "title": "Claire", "show": show("Vacances") },
        ]);
        screen(json!({ "question": "Lequel ?", "items": items }), front)
    }

    fn days() -> Screen {
        let choices = json!([{ "id": "mer", "label": "Mercredi" }, { "id": "jeu", "label": "Jeudi" }, { "id": "no", "label": "Pas cette semaine" }]);
        screen(json!({ "question": "Quel jour ?", "choices": choices }), None)
    }

    /// Un document seul : « suivant » et « la 42 » tournent ses pages, pour Laya comme pour l’agent (AP-124).
    #[test]
    fn the_pages_of_a_document_are_browsed_like_contents() {
        let file = json!({ "question": "Bilan", "items": [{ "title": "Bilan.pptx", "show": { "label": "Bilan.pptx", "file": "/tmp/Bilan.pptx" } }] });
        let mut shown = screen(file, Some("1"));
        assert!(!possible(&shown).contains(&Gesture::Next), "pas encore de pages");
        assert_eq!(act(Gesture::Next, "on avance", &shown, &HashSet::new()), None);
        shown.pages = 100;
        assert!([Gesture::Next, Gesture::Previous, Gesture::See].iter().all(|gesture| possible(&shown).contains(gesture)));
        assert_eq!(act(Gesture::Next, "on avance", &shown, &HashSet::new()), Some(Act::Browse(Browse::Next)));
        assert_eq!(act(Gesture::See, "je veux revoir la 42", &shown, &HashSet::new()), Some(Act::Browse(Browse::Page(42))));
        assert_eq!(act(Gesture::See, "entre la 4 et la 6", &shown, &HashSet::new()), None);
        assert_eq!(meant_by_agent(Gesture::See, "celle des coûts", Some("12"), &shown).unwrap(), Act::Browse(Browse::Page(12)));
        assert!(meant_by_agent(Gesture::See, "celle des coûts", None, &shown).is_err());
    }

    #[test]
    fn an_agreement_read_by_laya_still_needs_free_words() {
        let shown = mails(Some("b"));
        for said in ["Nickel, balance", "C’est tout bon, envoie-le", "Oui oui c’est très bien, envoie", "Sounds good, send it", "Sí, perfecto, envíalo"] {
            assert_eq!(done(Gesture::Agree, said, &shown), Some(Act::Approve("b".into())), "{said}");
        }
        for said in [
            "envoie pas", "envoie pa", "n’envoie rien", "parfait mais envoie pas", "c’est bon, n’envoie pas", "vas-y pas trop vite", "envoie-le à Marie",
            "envoie-le demain", "envoie-le à 18 heures", "envoie d’abord une copie", "envoie-moi le texte", "envoie la facture", "c’est bon ?",
            "tu peux l’envoyer ou pas", "super, merci", "oui", "ok d’accord", "si c’est bon envoie", "great, thanks", "send it to Mark", "don’t send it",
            "schick es nicht", "no lo mandes", "non mandarlo", "envoie-le quand Paul aura répondu", "",
        ] {
            assert_eq!(done(Gesture::Agree, said, &shown), None, "{said}");
        }
        // Rien à accorder devant ce contenu.
        assert_eq!(done(Gesture::Agree, "Nickel, balance", &mails(Some("a"))), None);
    }

    #[test]
    fn the_words_tell_which_one() {
        for (said, id) in [("Plutôt jeudi", "jeu"), ("Va pour mercredi", "mer"), ("Je préfère la deuxième option", "jeu"), ("Allez, le premier", "mer"), ("On dit mercredy", "mer"), ("Pas cette semaine alors", "no")] {
            assert_eq!(done(Gesture::Choose, said, &days()), Some(Act::Answer(Answer::Choice(id.into()))), "{said}");
        }
        // Aucun, deux, ou une réserve : l’agent demandera.
        for said in ["Vendredi", "Mercredi ou jeudi", "Pas mercredi", "Jeudi, mais pas trop tôt", "Celui que tu veux", "Jeudi ça irait ?"] {
            assert_eq!(done(Gesture::Choose, said, &days()), None, "{said}");
        }
    }

    #[test]
    fn contents_open_and_turn_by_gesture() {
        assert_eq!(done(Gesture::Next, "Fais défiler", &mails(Some("a"))), Some(Act::Browse(Browse::Next)));
        assert_eq!(done(Gesture::Previous, "Oups, reviens", &mails(Some("b"))), Some(Act::Browse(Browse::Previous)));
        assert_eq!(done(Gesture::See, "Je voudrais lire celui de Claire", &mails(Some("a"))), Some(Act::Browse(Browse::Item("c".into()))));
        assert_eq!(done(Gesture::See, "Tu me montres le deuxième ?", &mails(None)), Some(Act::Show("b".into())));
        assert_eq!(done(Gesture::Close, "C’est vu, merci", &mails(Some("a"))), Some(Act::Close));
        // Rien d’ouvert : rien à tourner ni à fermer. Rien à choisir devant un contenu.
        for gesture in [Gesture::Next, Gesture::Previous, Gesture::Close] {
            assert_eq!(done(gesture, "Allez", &mails(None)), None);
        }
        assert_eq!(done(Gesture::Choose, "Le deuxième", &mails(Some("a"))), None);
        assert_eq!(done(Gesture::Next, "Continue", &days()), None);
    }

    #[test]
    fn a_refusal_or_a_change_is_about_the_proposed_action() {
        assert_eq!(done(Gesture::Refuse, "Finalement non", &mails(Some("b"))), Some(Act::Decline("b".into())));
        assert_eq!(done(Gesture::Refuse, "Finalement non", &days()), None);
        let change = Act::Change { item: "b".into(), text: "Mets Sophie en copie".into() };
        assert_eq!(done(Gesture::Change, "Mets Sophie en copie", &mails(Some("b"))), Some(change));
        assert_eq!(done(Gesture::Change, "Mets Sophie en copie", &mails(Some("a"))), None);
    }

    #[test]
    fn exact_words_answer_a_card_without_the_model() {
        let actions = json!([{ "id": "go", "label": "Créer", "primary": true }, { "id": "later", "label": "Plus tard" }]);
        let asked = screen(json!({ "question": "Je crée le ticket ?", "actions": actions }), None);
        assert_eq!(ruled("oui", &asked), Act::Answer(Answer::Action { id: "go".into(), item: None }));
        assert_eq!(ruled("plus tard", &asked), Act::Answer(Answer::Action { id: "later".into(), item: None }));
        for said in ["oui mais attends", "non", "oui ?"] {
            assert_eq!(ruled(said, &asked), Act::Words, "{said}");
        }
        let show = json!({ "label": "Réponse", "body": "D’accord.", "action": { "label": "Envoyer" } });
        let proposed = screen(json!({ "question": "Je l’envoie ?", "items": [{ "id": "r", "title": "Réponse", "show": show }] }), None);
        assert_eq!(ruled("envoie", &proposed), Act::Approve("r".into()));
        assert_eq!(ruled("non", &proposed), Act::Decline("r".into()));
        assert_eq!(ruled("envoie pas", &proposed), Act::Words);
    }

    #[test]
    fn a_button_is_named_as_carefully_as_an_agreement() {
        let actions = json!([{ "id": "go", "label": "Créer le ticket", "primary": true }, { "id": "later", "label": "Plus tard" }]);
        let asked = screen(json!({ "question": "Je crée le ticket ?", "actions": actions }), None);
        let pressed = |id: &str| Some(Act::Answer(Answer::Action { id: id.into(), item: None }));
        assert_eq!(done(Gesture::Agree, "Oui vas-y c’est bon", &asked), pressed("go"));
        assert_eq!(done(Gesture::Agree, "Oui mais plus tard", &asked), None);
        assert_eq!(done(Gesture::Choose, "Créer le ticket demain", &asked), None);
    }
}
