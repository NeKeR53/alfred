//! Ce que des mots demandent à voir : un contenu, l’application, un récit à lancer.






use super::consent;



use super::gestures::{self};
use super::question::{Item, Question};




/// Verbes qui demandent à voir, dans les cinq langues, sans accents.
pub(super) const SEE: &[&str] = &[
    "montre", "montrez", "montrer", "affiche", "affichez", "afficher", "ouvre", "ouvrez", "ouvrir", "voir", "lis", "lisez", "lire",
    "show", "open", "display", "see", "read",
    "zeig", "zeige", "zeigen", "offne", "offnen", "lies", "lesen", "anzeigen", "sehen",
    "muestra", "muestre", "muestrame", "muestralo", "muestramelo", "mostrar", "abre", "abra", "abrelo", "abrir", "lee", "leeme", "leer", "ver",
    "mostra", "mostri", "mostrami", "mostralo", "mostramelo", "mostrare", "apri", "apra", "aprilo", "aprire", "leggi", "leggimi", "leggere", "vedere",
];

/// Ce qui accompagne « montre » sans désigner autre chose : pronoms, politesses, genre du contenu.
pub(super) const WITH: &[&str] = &[
    "le", "la", "les", "l", "un", "une", "ce", "cet", "cette", "ces", "ca", "cela", "moi", "me", "m", "nous", "vous", "te", "t", "tu", "je", "j",
    "veux", "voudrais", "aimerais", "peux", "pouvez", "fais", "faites", "donc", "alors", "oui", "ok", "vas", "y", "allez", "en", "grand", "au", "du",
    "de", "des", "d", "s", "il", "plait", "stp", "svp", "merci", "alfred", "bien", "maintenant", "tout", "entier", "ecran", "sur", "l",
    "mail", "message", "ticket", "document", "image", "photo", "contenu", "texte", "compte", "rendu", "rapport", "reponse", "resultat", "nouvelle", "notification",
    "it", "that", "this", "the", "to", "please", "yes", "can", "you", "i", "want", "let", "us", "email", "report", "now",
    "es", "das", "den", "die", "der", "mir", "bitte", "ja", "ich", "will", "kannst", "du", "sie", "nachricht", "bericht",
    "lo", "el", "por", "favor", "si", "quiero", "puedes", "correo", "mensaje", "informe",
    "per", "favore", "voglio", "puoi", "messaggio", "rapporto", "documento",
];

/// Ce que « ouvre Alfred » ou « ouvre la conversation » demande à voir : l’application, pas la grande vue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum AppAsk {
    Window,
    Conversation,
}

/// « Ouvre », dans les cinq langues, sans accents.
pub(super) const OPEN_APP: &[&str] = &["ouvre", "ouvrez", "ouvrir", "open", "offne", "offnen", "abre", "abra", "abrir", "apri", "apra", "aprire"];

pub(super) const APP_WORDS: &[&str] = &["application", "appli", "app", "aplicacion", "applicazione", "anwendung"];

pub(super) const CONVERSATION_WORDS: &[&str] = &["conversation", "unterhaltung", "conversacion", "conversazione"];

/// Articles et politesses, sans aucun mot qui désigne un contenu.
pub(super) const AROUND: &[&str] = &[
    "le", "la", "les", "l", "moi", "me", "nous", "stp", "svp", "merci", "s", "il", "te", "plait", "donc", "alors",
    "the", "please", "bitte", "die", "das", "mir", "el", "por", "favor", "lo", "per", "favore",
];

/// L’application ou sa conversation, demandée en toutes lettres et rien d’autre (AP-149).
pub(super) fn asks_app(text: &str) -> Option<AppAsk> {
    let said = consent::plain(text);
    let any = |words: &[&str]| said.iter().any(|word| words.contains(&word.as_str()));
    let known = [OPEN_APP, APP_WORDS, CONVERSATION_WORDS, AROUND, &["alfred"]];
    if !any(OPEN_APP) || !said.iter().all(|word| known.iter().any(|words| words.contains(&word.as_str()))) {
        return None;
    }
    if any(CONVERSATION_WORDS) {
        Some(AppAsk::Conversation)
    } else {
        (any(APP_WORDS) || any(&["alfred"])).then_some(AppAsk::Window)
    }
}

/// Ces mots demandent-ils à voir `item`, et rien d’autre ? Un mot qui ne le désigne pas (« montre mes tickets »), un refus
/// (« ne l’ouvre pas ») : non.
pub(super) fn wants(text: &str, item: &Item) -> bool {
    asks_for(text, &gestures::described(item))
}

/// Ce mot demande à voir (« montre »).
pub(super) fn is_asking(word: &str) -> bool {
    SEE.contains(&word)
}

/// Ces mots demandent-ils à voir un des éléments de `question` ?
pub(super) fn asked_for(text: &str, question: &Question) -> bool {
    // « Relance la présentation » : un contenu raconté se lance (AP-170).
    let tells = question.is_told() && asks_to_start(text);
    question.items.iter().any(|item| wants(text, item) || tells && asks_with(text, &format!("{} {} {TALE}", question.question, gestures::described(item)), START))
}

pub(super) fn asks_for(text: &str, described: &str) -> bool {
    asks_with(text, described, &[])
}

/// `verbs` : ceux qui valent en plus de [`SEE`].
pub(super) fn asks_with(text: &str, described: &str, verbs: &[&str]) -> bool {
    let said = consent::plain(text);
    let named: Vec<String> = consent::plain(described);
    let asks = |word: &str| SEE.contains(&word) || verbs.contains(&word);
    said.iter().any(|word| asks(word))
        && said.iter().all(|word| {
            asks(word) || WITH.contains(&word.as_str()) || named.iter().any(|known| consent::close(known, word))
        })
}

/// Débuts de demande à voir, sans accents.
pub(super) const ASKS_TO_SEE: &[&str] = &["montre", "montrez", "affiche", "affichez", "ouvre", "ouvrez", "lis", "lisez", "show", "display", "zeig", "zeige", "muestra", "muestrame", "mostra", "mostrami"];

/// Verbes qui lancent un récit, dans les cinq langues, sans accents. Seuls, ils valent pour un contenu raconté : « relance le
/// build » n’ouvre rien.
pub(super) const START: &[&str] = &[
    "lance", "lancer", "lancez", "relance", "relancer", "relancez", "demarre", "demarrer", "demarrez", "redemarre", "redemarrer",
    "commence", "commencer", "commencez", "recommence", "recommencer", "joue", "jouer", "rejoue", "rejouer", "presente", "presenter", "raconte", "raconter",
    "start", "restart", "launch", "relaunch", "play", "replay", "begin", "present",
    "starte", "starten", "start", "spiel", "spiele", "abspielen", "beginne", "prasentiere",
    "lanza", "lanzala", "lanzar", "inicia", "iniciar", "empieza", "reproduce", "reproducir", "presenta", "cuenta",
    "avvia", "avviala", "avviare", "lancia", "lanciala", "riproduci", "comincia", "racconta",
];

/// Le nom du contenu raconté.
pub(super) const TALE: &str = "présentation diaporama diapositives diapos récit presentation slideshow slides deck Präsentation Folien presentación diapositivas presentazione diapositive again nochmal otra vez";

/// Des mots qui demandent à voir. « Ne l’ouvre pas » demande le contraire.
pub(super) fn asks_to_see(said: &str) -> bool {
    asks_by(said, ASKS_TO_SEE)
}

/// Des mots qui demandent de lancer.
pub(super) fn asks_to_start(said: &str) -> bool {
    asks_by(said, START)
}

pub(super) fn asks_by(said: &str, verbs: &[&str]) -> bool {
    let words = consent::plain(said);
    let is = |at: usize, known: &[&str]| words.get(at).is_some_and(|word| known.contains(&word.as_str()));
    (0..words.len()).any(|at| {
        let refused = (1..=2).any(|back| at >= back && is(at - back, &["ne", "n", "not", "don"])) || is(at + 1, &["pas", "nicht"]) || is(at + 2, &["nicht"]);
        is(at, verbs) && !refused
    })
}

/// Le champ qui dit de qui vient un mail, dans les cinq langues (`reading/people.ts`).
pub(super) const SENDERS: [&str; 8] = ["de", "from", "von", "da", "expéditeur", "absender", "remitente", "mittente"];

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
