//! La réponse de l’utilisateur : écrite, dite, ou lue dans ses mots.

use serde_json::Value;
use serde_json::json;
use super::{Item, Question, consent, gestures};

/// Ce que l’utilisateur a répondu.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Item(String),
    Choice(String),
    /// Un bouton, avec l’élément choisi s’il y en a un.
    Action { id: String, item: Option<String> },
    /// L’accord pour l’action du contenu montré (« Envoyer »).
    Approve(String),
    /// Le refus de l’action du contenu montré.
    Decline(String),
    /// Une modification demandée pour un élément.
    Change { item: String, text: String },
    /// Des mots, dits ou tapés, que l’agent interprète.
    Words(String),
}

/// Le message que reçoit l’agent : la question rappelée, puis la réponse.
pub fn answer_text(question: &Question, answer: &Answer) -> String {
    answer_told(question, answer, None)
}

/// `then` : ce qu’Alfred a déjà fait de cette réponse (AP-111), à la place de « Fais-le maintenant ».
pub fn answer_told(question: &Question, answer: &Answer, then: Option<&str>) -> String {
    let item = |id: &str| match question.item(id) {
        Some((rank, item)) => format!("élément {rank} — {}", item.title),
        None => format!("élément {id}"),
    };
    let label = |id: &str| question.actions.iter().find(|action| action.id == id).map(|action| action.label.clone());
    let reply = match answer {
        Answer::Item(id) => format!("l’utilisateur choisit l’{}.", item(id)),
        Answer::Choice(id) => match question.choices.iter().find(|choice| choice.id == *id) {
            Some(choice) => format!("l’utilisateur choisit « {} ».", choice.label),
            None => format!("l’utilisateur choisit le choix {id}."),
        },
        Answer::Action { id, item: selected } => {
            let button = label(id).unwrap_or_else(|| id.clone());
            match selected {
                Some(selected) => format!("l’utilisateur appuie sur « {button} » (avec l’{} choisi).", item(selected)),
                None => format!("l’utilisateur appuie sur « {button} »."),
            }
        }
        Answer::Approve(id) => {
            let action = question.item(id).and_then(|(_, item)| item.show.as_ref()).and_then(|show| show.action.as_ref());
            let verb = action.map(|action| action.label.clone()).unwrap_or_else(|| "Envoyer".into());
            match mockup_of(question, id) {
                _ if then.is_some() => format!("Accord : « {verb} » pour l’{}.", item(id)),
                Some((_, title)) => format!("Accord : « {verb} » pour l’{}. La maquette « {title} » est acceptée : la page peut être créée, telle que montrée. Fais-la créer maintenant, puis dis-le en une phrase.", item(id)),
                None => format!("Accord : « {verb} » pour l’{}. Fais-le maintenant, tel que montré, puis dis-le en une phrase.", item(id)),
            }
        }
        Answer::Decline(id) => format!("l’utilisateur refuse l’action proposée pour l’{} : ne fais rien.", item(id)),
        Answer::Change { item: id, text } => format!("l’utilisateur veut modifier l’{} : « {text} ». Prépare la nouvelle version et repose la question.", item(id)),
        Answer::Words(text) => format!("l’utilisateur répond : « {text} »."),
    };
    let reply = match then {
        Some(then) => format!("{reply} {then}"),
        None => reply,
    };
    let lead = format!("Réponse à ta question dans la pastille (« {} ») : ", question.question);
    if matches!(answer, Answer::Approve(_)) {
        format!("{lead}{reply}")
    } else {
        let mut chars = reply.chars();
        let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
        format!("{lead}{first}{}", chars.as_str())
    }
}

/// L’utilisateur a fermé la question sans répondre (AP-130). Un fait, pas une panne : l’agent décide de la suite.
pub fn closed_text(question: &Question) -> String {
    format!(
        "Question fermée sans réponse. L’utilisateur a fermé ta question dans la pastille (« {} ») : il l’a vue, et elle ne reviendra pas. Rien n’est accordé ni refusé. Continue sans sa réponse si tu le peux, sinon arrête là ce travail. Il ne lira pas de réponse à ce message.",
        question.question
    )
}

/// Ce que dit Alfred quand la réponse est faite (« Envoyé à Paul »).
pub fn done_text(question: &Question, answer: &Answer) -> Option<String> {
    match answer {
        Answer::Approve(id) => question.item(id)?.1.show.as_ref()?.action.as_ref()?.done.clone(),
        _ => question.done.clone(),
    }
}

/// Le bouton ou le choix de cette réponse, tel que l’utilisateur le lit.
pub fn label_of(question: &Question, answer: &Answer) -> Option<String> {
    match answer {
        Answer::Approve(id) => Some(question.item(id)?.1.show.as_ref()?.action.as_ref()?.label.clone()),
        Answer::Action { id, .. } => question.actions.iter().find(|action| action.id == *id).map(|action| action.label.clone()),
        Answer::Choice(id) => question.choices.iter().find(|choice| choice.id == *id).map(|choice| choice.label.clone()),
        _ => None,
    }
}

/// La maquette que montre l’élément : son image et son titre.
pub(super) fn mockup_of<'a>(question: &'a Question, item: &str) -> Option<(&'a str, &'a str)> {
    let show = question.item(item)?.1.show.as_ref()?;
    Some((show.image.as_deref()?, show.mockup.as_deref()?))
}

/// Ce qu’une réponse dit au contrôle des maquettes (`mockup_gate.rs`) : les mots de l’utilisateur, tels quels, et son
/// avis sur la maquette montrée.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub words: Option<String>,
    pub mockup: Option<(String, bool)>,
}

pub fn said(question: &Question, answer: &Answer) -> Said {
    let judged = |id: &str, accepted: bool| mockup_of(question, id).map(|(image, _)| (image.to_string(), accepted));
    match answer {
        Answer::Approve(id) => Said { words: None, mockup: judged(id, true) },
        Answer::Decline(id) => Said { words: None, mockup: judged(id, false) },
        Answer::Change { item, text } => Said { words: Some(text.clone()), mockup: judged(item, false) },
        Answer::Words(text) => Said { words: Some(text.clone()), mockup: None },
        Answer::Choice(id) => Said {
            words: question.choices.iter().find(|choice| choice.id == *id).map(|choice| choice.label.clone()),
            mockup: None,
        },
        Answer::Action { id, .. } => Said {
            words: question.actions.iter().find(|action| action.id == *id).map(|action| action.label.clone()),
            mockup: None,
        },
        Answer::Item(_) => Said::default(),
    }
}

/// Question d’un passage d’automatisation (AP-53) : le fil de l’agent reçoit la réponse sans avoir vu le contenu montré.
/// Il part donc avec elle, tel que l’utilisateur l’a lu.
pub fn shown_context(question: &Question, answer: &Answer) -> Vec<Value> {
    if !question.conversation.starts_with(super::super::tell::AGENT_TARGET) {
        return Vec::new();
    }
    let chosen = match answer {
        Answer::Item(id) | Answer::Approve(id) | Answer::Decline(id) | Answer::Change { item: id, .. } => Some(id),
        Answer::Action { item, .. } => item.as_ref(),
        Answer::Choice(_) | Answer::Words(_) => None,
    };
    let texts: Vec<String> = question
        .items
        .iter()
        .filter(|item| chosen.is_none_or(|id| *id == item.id))
        .map(|item| {
            let mut lines = vec![item.title.clone()];
            lines.extend(item.detail.clone());
            if let Some(show) = &item.show {
                lines.extend(show.fields.iter().map(|field| format!("{} : {}", field.label, field.value)));
                lines.extend(show.image.iter().map(|image| format!("Image : {image}")));
                lines.extend(show.file.iter().map(|file| format!("Fichier : {}", file.path)));
                lines.push(String::new());
                lines.push(show.body.clone());
            }
            lines.join("\n")
        })
        .collect();
    if texts.is_empty() {
        return Vec::new();
    }
    vec![json!({ "title": "Ce que tu as montré à l’utilisateur pendant l’automatisation", "text": texts.join("\n\n---\n\n") })]
}

/// Ce que des mots dits à la voix veulent dire pour la question affichée, si Alfred le reconnaît sans l’agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Spoken {
    /// L’élément ou le choix de ce rang (à partir de 1).
    Pick(usize),
    /// « Montre-moi le 2 ».
    Show(usize),
    /// Un bouton de la question.
    Action(String),
    /// Rien de reconnu : l’agent interprète.
    Free,
}

/// Rang dit par un mot : « 1 », « un », « premier », « first », « zweite », « primero », « terzo »…
pub(super) fn rank_of(word: &str) -> Option<usize> {
    let word = consent::plain(word).pop().unwrap_or_default();
    match word.as_str() {
        // Devant une question, « un » désigne la première ligne.
        "un" | "une" | "one" => Some(1),
        digit if digit.len() == 1 && digit != "0" && digit.parse::<usize>().is_ok() => digit.parse().ok(),
        word => gestures::ordinal(word),
    }
}

/// La lettre d’un choix dit seul (AP-155) : « A », « option B », « la réponse C ». Une lettre dans une phrase n’en est
/// pas une : « il a raison ».
pub(super) fn letter_of(said: &[String]) -> Option<usize> {
    const BEFORE: [&str; 18] =
        ["option", "opción", "opcion", "opzione", "choix", "choice", "réponse", "reponse", "lettre", "letter", "letra", "lettera", "buchstabe", "la", "le", "l", "the", "die"];
    let (letter, before) = said.split_last()?;
    let [letter @ b'a'..=b'z'] = letter.as_bytes() else { return None };
    before.iter().all(|word| BEFORE.contains(&word.as_str())).then(|| usize::from(letter - b'a') + 1)
}

pub(in crate::pill) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .flat_map(|word| word.split('-').map(str::to_string).collect::<Vec<_>>())
        .filter(|word| !word.is_empty())
        .collect()
}

pub(super) fn normalized(text: &str) -> String {
    words(text).join(" ")
}

/// Lit une réponse courte dite à la voix : « le premier », « montre-moi le 2 », « plus tard ». Le reste va à l’agent.
pub fn interpret(text: &str, question: &Question) -> Spoken {
    let said = words(text);
    let count = question.items.len().max(question.choices.len());
    if said.is_empty() {
        return Spoken::Free;
    }
    let phrase = said.join(" ");
    // Un bouton dit par son libellé exact.
    if let Some(action) = question.actions.iter().find(|action| normalized(&action.label) == phrase) {
        return Spoken::Action(action.id.clone());
    }
    // Un choix dit par son libellé.
    if let Some(index) = question.choices.iter().position(|choice| normalized(&choice.label) == phrase) {
        return Spoken::Pick(index + 1);
    }
    // Les lignes à choisir de la carte, dans son ordre : les éléments quand l’un d’eux se prend, sinon les choix ; puis les
    // boutons. La lettre et le rang désignent la même ligne.
    let picks = if question.items.is_empty() || question.items.iter().any(|item| item.show.is_none()) { count } else { 0 };
    let listed = |rank: usize| match rank.checked_sub(picks + 1) {
        None => Some(Spoken::Pick(rank)),
        Some(at) => question.actions.get(at).map(|action| Spoken::Action(action.id.clone())),
    };
    if let Some(spoken) = letter_of(&said).and_then(listed) {
        return spoken;
    }
    let showing = said.iter().any(|word| matches!(word.as_str(), "montre" | "montrez" | "affiche" | "voir" | "show"));
    let filler = |word: &str| {
        matches!(
            word,
            "le" | "la" | "l" | "les" | "moi" | "numéro" | "numero" | "n" | "the" | "number" | "me" | "et" | "c" | "est"
                | "prends" | "choisis" | "ok" | "alors" | "plutôt" | "plutot" | "montre" | "montrez" | "affiche" | "voir"
                | "show" | "pick" | "take" | "élément" | "element" | "item" | "choix" | "option" | "opción" | "opcion"
                | "opzione" | "el" | "il" | "die" | "der" | "das"
        )
    };
    let ranks: Vec<usize> = said.iter().filter(|word| !filler(word)).filter_map(|word| rank_of(word)).collect();
    let rest = said.iter().filter(|word| !filler(word) && rank_of(word).is_none()).count();
    match (ranks.as_slice(), rest) {
        ([rank], 0) if *rank <= count => {
            if showing {
                let shows = question.items.get(rank - 1).is_some_and(|item| item.show.is_some());
                if shows {
                    return Spoken::Show(*rank);
                }
                return Spoken::Free;
            }
            Spoken::Pick(*rank)
        }
        // Au-delà des lignes, ou sans aucune : le rang d’un bouton de la liste.
        ([rank], 0) if !showing && picks == count => listed(*rank).unwrap_or(Spoken::Free),
        _ => Spoken::Free,
    }
}

/// Où aller parmi les contenus montrés.
#[derive(Debug, Clone, PartialEq)]
pub enum Browse {
    Next,
    Previous,
    First,
    Last,
    Item(String),
    /// Une page du seul document montré, à partir de 1.
    Page(usize),
}

/// Mots qui ne disent rien de l’élément voulu : verbes d’affichage, articles, noms de genre (« le mail », « la slide »).
pub(super) const FILLERS: &[&str] = &[
    "affiche", "affichez", "afficher", "montre", "montrez", "montrer", "ouvre", "ouvrez", "ouvrir", "va", "allez", "aller",
    "passe", "passez", "passer", "voir", "vois", "moi", "me", "m", "au", "aux", "à", "a", "le", "la", "les", "l", "un", "une",
    "celui", "celle", "ceux", "de", "du", "des", "d", "ça", "ca", "numéro", "numero", "n", "no", "mail", "mails", "message",
    "messages", "photo", "photos", "image", "images", "slide", "slides", "diapo", "diapos", "diapositive", "diapositives",
    "page", "pages", "ticket", "tickets", "élément", "éléments", "element", "contenu", "show", "open", "go", "to", "the",
    "number", "please", "stp", "svp", "die", "der", "das", "den", "zum", "el", "al", "il",
];
// Les mots de place, dans les cinq langues, sans accents.
pub(super) const NEXT: &[&str] = &["suivant", "suivante", "apres", "next", "siguiente", "nachste", "nachsten", "nachstes", "weiter", "successivo", "successiva", "prossimo", "prossima", "avanti"];
pub(super) const PREVIOUS: &[&str] = &["precedent", "precedente", "avant", "reviens", "revenir", "retour", "previous", "back", "anterior", "atras", "vorherige", "vorherigen", "vorige", "vorigen", "zuruck", "indietro"];
pub(super) const FIRST: &[&str] = &["premier", "premiere", "debut", "first", "start", "primero", "primera", "erste", "ersten", "erstes", "primo", "prima"];
/// En plus de `gestures::LAST`.
pub(super) const END: &[&str] = &["fin", "end"];
pub(super) const CLOSE: &[&str] = &["ferme", "fermer", "fermez", "cache", "cacher", "cachez", "close", "hide"];

/// « Suivant », « la 4 », « la photo de Boris », « la dernière », « ferme », dit devant les contenus de `question`
/// (AP-90, AP-92). `pages` : les pages du seul document montré, 1 s’il ne se parcourt pas. Ce qui n’est pas à l’écran, ou une vraie demande, n’est pas compris ici : l’agent s’en charge.
pub fn interpret_browse(text: &str, question: &Question, pages: usize) -> Option<SpokenPreview> {
    let said = words(text);
    if said.is_empty() || said.len() > 8 {
        return None;
    }
    let phrase = said.join(" ");
    // Un accord attendu ne se confond pas avec « c’est bon ».
    if !question.awaits() && ["c est bon", "merci", "ok", "ok merci", "thanks", "thank you", "that s all"].contains(&phrase.as_str()) {
        return Some(SpokenPreview::Close);
    }
    let is = |word: &str, known: &[&str]| known.contains(&word);
    let rest: Vec<&str> = said.iter().map(String::as_str).filter(|word| !is(word, FILLERS)).collect();
    // « Ferme ça », « cache les mails » : rien d’autre que fermer.
    if rest.iter().any(|word| is(word, CLOSE)) {
        return rest.iter().all(|word| is(word, CLOSE)).then_some(SpokenPreview::Close);
    }
    let contents: Vec<&Item> = question.contents().collect();
    if contents.len() < 2 && pages < 2 {
        return None;
    }
    let to = |item: &Item| Some(SpokenPreview::Browse(Browse::Item(item.id.clone())));
    let at = |word: &str, known: &[&str]| consent::plain(word).first().is_some_and(|word| known.contains(&word.as_str()));
    let last = |word: &str| at(word, gestures::LAST) || at(word, END);
    let named: Vec<&str> = rest.iter().copied().filter(|word| !last(word) && ![NEXT, PREVIOUS, FIRST].iter().any(|known| at(word, known))).collect();
    if named.is_empty() {
        // Seulement des mots de place : « passe au suivant », « reviens au début ».
        let has = |known: &[&str]| rest.iter().any(|word| at(word, known));
        return match (has(NEXT), has(PREVIOUS), has(FIRST), rest.iter().any(|word| last(word))) {
            (true, false, false, false) => Some(SpokenPreview::Browse(Browse::Next)),
            (false, _, true, false) => Some(SpokenPreview::Browse(Browse::First)),
            (false, false, false, true) => Some(SpokenPreview::Browse(Browse::Last)),
            (false, true, false, false) => Some(SpokenPreview::Browse(Browse::Previous)),
            _ => None,
        };
    }
    // « La 4 », « la quatrième », « diapo numéro 11 ».
    if let [word] = named.as_slice() {
        let rank = word.parse::<usize>().ok().or_else(|| rank_of(word));
        if let Some(rank) = rank.filter(|_| pages > 1) {
            return Some(SpokenPreview::Browse(Browse::Page(rank)));
        }
        if let Some(rank) = rank {
            return question.items.get(rank.wrapping_sub(1)).filter(|item| item.show.is_some()).and_then(to);
        }
    }
    if pages > 1 {
        return None;
    }
    // « La photo de Boris », « celui de Jenkins » : tous les mots dans le titre ou la petite ligne d’un seul contenu.
    let mut found = contents.iter().filter(|item| {
        let show = item.show.as_ref();
        let label = show.map(|show| show.label.as_str()).unwrap_or_default();
        let caption = show.and_then(|show| show.caption.as_deref()).unwrap_or_default();
        let known = words(&format!("{} {label} {caption}", item.title));
        named.iter().all(|word| known.iter().any(|known| known == word))
    });
    match (found.next(), found.next()) {
        (Some(item), None) => to(item),
        // Deux contenus portent ce nom : l’agent demandera lequel.
        _ => None,
    }
}

/// Ce que des mots dits pendant « Montre-moi » veulent dire.
#[derive(Debug, Clone, PartialEq)]
pub enum SpokenPreview {
    /// Un autre contenu devant : « suivant », « montre-moi le calendrier ».
    Browse(Browse),
    /// « Ferme ».
    Close,
    Approve,
    Decline,
    Change(String),
    Free,
}

/// « Envoie », « annule », « modifie : … » ; le libellé du bouton principal dit tel quel vaut aussi l’accord. Un accord
/// et un refus sont des phrases entières (`consent.rs`) : « envoie pas » ou « non, envoie-le » vont à l’agent.
pub fn interpret_preview(text: &str, action_label: Option<&str>) -> SpokenPreview {
    let said = words(text);
    let Some(first) = said.first() else { return SpokenPreview::Free };
    let labelled = action_label.is_some_and(|label| normalized(label) == said.join(" ")) && !text.contains('?');
    if labelled || consent::agrees(text) {
        return SpokenPreview::Approve;
    }
    if consent::refuses(text) {
        return SpokenPreview::Decline;
    }
    // « Modifie pas », « change rien » : rien à changer.
    let nothing = ["pas", "rien", "plus", "nothing", "not"];
    if ["modifie", "modifiez", "change", "changez", "corrige", "edit"].contains(&first.as_str())
        && !said.get(1).is_some_and(|second| nothing.contains(&second.as_str()))
    {
        let rest = text.trim().splitn(2, char::is_whitespace).nth(1).unwrap_or("").trim().trim_start_matches([':', ',']).trim();
        return SpokenPreview::Change(rest.to_string());
    }
    SpokenPreview::Free
}
