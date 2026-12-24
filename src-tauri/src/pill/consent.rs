//! Un accord ou un refus dit en quelques mots, lu sans l’agent. Un accord agit (le mail part) : il ne vaut que si la
//! phrase entière en est un. Une négation, une réserve, une question ou un mot de plus : rien n’est reconnu ici, les
//! mots vont à l’agent, qui comprend. Les cinq langues d’Alfred, mêlées : une transcription ne dit pas la sienne.

/// Accords pour une action montrée (« Envoyer », « Publier »).
const GO: &[&str] = &[
    // Français
    "oui", "ouais", "vas y", "allez y", "je confirme", "confirme", "confirmez", "confirmer", "je valide", "valide", "validez",
    "valider", "valide le", "valide la", "valide les", "valide ca", "envoie", "envoyez", "envoyer", "envoie le", "envoie la",
    "envoie les", "envoie ca", "envoyez le", "envoyez la", "envoyez les", "envoyez ca", "tu peux envoyer", "tu peux l envoyer",
    "tu peux y aller", "vous pouvez envoyer", "vous pouvez l envoyer", "vous pouvez y aller",
    // Anglais
    "yes", "yeah", "yep", "go", "go ahead", "do it", "confirm", "i confirm", "send", "send it", "send them", "send that",
    // Allemand
    "ja", "jawohl", "los", "mach das", "mach es", "machen sie das", "ich bestatige", "bestatige", "bestatigen", "schick es",
    "schicke es", "schick es ab", "schick sie ab", "schick ihn ab", "schicken", "schicken sie es", "schicken sie es ab",
    "abschicken", "sende es", "senden", "senden sie es", "absenden",
    // Espagnol
    "si", "adelante", "hazlo", "hagalo", "confirma", "confirmo", "confirme", "confirmar", "envia", "envie", "envialo",
    "enviala", "envialos", "envialas", "envielo", "enviela", "envielos", "envielas", "enviar", "mandalo", "mandala",
    "mandalos", "mandalas", "mandelo", "mandela",
    // Italien
    "vai", "vada", "procedi", "proceda", "fallo", "lo faccia", "conferma", "confermo", "confermi", "confermare", "invia",
    "invialo", "inviala", "inviali", "inviale", "invii", "lo invii", "la invii", "inviare", "manda", "mandali", "mandale",
    "lo mandi", "la mandi",
];

/// Accords pour une carte d’autorisation (« Autoriser », « Refuser »).
const ALLOW: &[&str] = &[
    "oui", "ouais", "ok", "okay", "d accord", "vas y", "allez y", "autorise", "autorisez", "autoriser", "j autorise",
    "autorise le", "autorise la", "autorise les", "autorise ca", "accepte", "acceptez", "accepter", "j accepte",
    "yes", "yeah", "yep", "allow", "allow it", "i allow it", "accept", "go ahead",
    "ja", "jawohl", "in ordnung", "einverstanden", "erlauben", "erlaube", "ich erlaube es", "erlaube es", "erlauben sie es",
    "akzeptieren", "zulassen",
    "si", "vale", "de acuerdo", "adelante", "autoriza", "autorizo", "autorizar", "autorice", "permitir", "permite", "permita",
    "acepta", "acepto", "aceptar",
    "va bene", "d accordo", "vai", "vada", "autorizza", "autorizzo", "autorizzi", "autorizzare", "consenti", "consenta",
    "consentire", "accetta", "accetto", "accettare",
];

/// Un non tout court. Jamais mêlé aux verbes de `CANCEL` : « non annullare », « no cancelar » veulent dire de ne pas
/// annuler.
const NO: &[&str] = &["non", "no", "nope", "nein"];

/// Refus entiers. « Non, envoie-le » n’en est pas un.
const CANCEL: &[&str] = &[
    "non annule", "non annulez", "non annule ca", "non laisse tomber", "annule", "annulez", "annuler", "annule ca", "annule tout", "annule le", "annule la", "laisse tomber", "stop",
    "cancel", "cancel it", "cancel that", "never mind",
    "nein abbrechen", "nein brich ab", "abbrechen", "brich ab", "brechen sie ab", "lass es",
    "cancela", "cancele", "cancelar", "cancelalo", "cancelala", "dejalo", "dejelo",
    "annulla", "annulli", "annullare", "annullalo", "annullala", "lascia stare", "lasci stare",
];

/// Refus d’une autorisation, en plus de `NO` et `CANCEL`.
const DENY: &[&str] = &[
    "non refuse", "non refusez", "non je refuse", "refuse", "refusez", "refuser", "je refuse", "deny", "deny it", "refuse it", "i refuse", "ablehnen", "verweigern",
    "ich lehne ab", "rechaza", "rechazo", "rechazar", "rechace", "deniega", "denegar", "rifiuta", "rifiuto", "rifiutare",
    "rifiuti", "nega", "negare",
];

/// Ce qui accompagne un accord sans en être un : « ok » seul peut dire « j’ai lu ».
const WITH: &[&str] = &["ok", "okay", "d accord", "allez", "parfait", "tres bien", "vale", "de acuerdo", "va bene", "d accordo", "in ordnung"];

/// Politesses, sans effet sur le sens.
const POLITE: &[&str] = &[
    "alfred", "merci", "stp", "svp", "s il te plait", "s il vous plait", "please", "thanks", "thank you", "bitte", "danke",
    "por favor", "gracias", "per favore", "grazie",
];

/// Mots d’une phrase, sans accents, ponctuation ni majuscules.
pub(crate) fn plain(text: &str) -> Vec<String> {
    let fold = |c: char| match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    };
    let text: String = text.to_lowercase().chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(fold).collect();
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// Une lettre d’écart au plus : la transcription écrit parfois un nom de travers.
pub(crate) fn close(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 5 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    a.len().max(b.len()) - start - end <= 1
}

/// Toute la phrase est faite de `meant` et de `around`, avec au moins une expression de `meant`.
fn whole(text: &str, meant: &[&[&str]], around: &[&[&str]]) -> bool {
    // « Envoie ? » demande, il n’accorde pas.
    if text.contains(['?', '？', '¿']) {
        return false;
    }
    fn read(words: &[String], meant: &[&[&str]], around: &[&[&str]], found: bool) -> bool {
        if words.is_empty() {
            return found;
        }
        let next = |lists: &[&[&str]], found: bool| {
            lists.iter().flat_map(|list| list.iter()).any(|phrase| {
                let length = phrase.split(' ').count();
                words.len() >= length
                    && phrase.split(' ').zip(words).all(|(expected, word)| expected == word)
                    && read(&words[length..], meant, around, found)
            })
        };
        next(meant, true) || next(around, found)
    }
    let words = plain(text);
    words.len() <= 12 && read(&words, meant, around, false)
}

/// « Oui », « envoie-le », « ok, envoie », « vas-y » : la phrase entière accorde l’action montrée.
pub fn agrees(text: &str) -> bool {
    whole(text, &[GO], &[WITH, POLITE])
}

/// Toute la phrase dit l’une de ces expressions (sans accents ni majuscules), politesses comprises.
pub(super) fn says(text: &str, meant: &[&str]) -> bool {
    whole(text, &[meant], &[WITH, POLITE])
}

/// « Non », « annule », « non merci » : la phrase entière refuse.
pub fn refuses(text: &str) -> bool {
    whole(text, &[NO], &[POLITE]) || whole(text, &[CANCEL], &[POLITE])
}

/// « Autorise », « oui », « d’accord » : la phrase entière accorde l’autorisation demandée.
pub fn allows(text: &str) -> bool {
    whole(text, &[ALLOW], &[WITH, POLITE])
}

/// « Refuse », « non » : la phrase entière refuse l’autorisation demandée.
pub fn denies(text: &str) -> bool {
    refuses(text) || whole(text, &[DENY], &[POLITE])
}

/// Négations, réserves et conditions : un geste n’est pas voulu, ou pas maintenant. Sans accents, dans les cinq langues ;
/// les formes d’une transcription abîmée (« pa », « nan ») comprises.
const RESERVES: &[&str] = &[
    // Français
    "pas", "pa", "ne", "n", "non", "nan", "nope", "jamais", "rien", "plus", "sans", "aucun", "aucune", "personne", "ni", "mais", "sauf",
    "attends", "attend", "attendez", "attendre", "minute", "sinon", "si", "arrete", "stop", "annule", "laisse", "oublie", "presque",
    "crois", "penses", "avis", "est ce", "pourquoi", "comment", "combien", "quand", "lorsque",
    // Anglais
    "not", "don", "dont", "never", "no", "nothing", "without", "none", "nobody", "but", "except", "wait", "hold", "until", "till",
    "when", "if", "unless", "maybe", "almost", "cancel", "forget", "should", "why", "how", "what", "who",
    // Allemand
    "nicht", "nich", "nie", "niemals", "nein", "kein", "keine", "keinen", "nichts", "ohne", "aber", "ausser", "warte", "warten",
    "moment", "wenn", "falls", "vielleicht", "fast", "soll", "sollen", "sollte", "warum", "wann",
    // Espagnol
    "nunca", "jamas", "nada", "nadie", "sin", "pero", "salvo", "excepto", "espera", "espere", "cuando", "tal vez", "quizas", "casi",
    "por que",
    // Italien
    "mai", "niente", "nulla", "nessuno", "senza", "ma", "tranne", "aspetta", "aspetti", "se", "quando", "forse", "quasi", "perche",
];

/// Mots qui changent ou déplacent un geste : un moment, un destinataire, un ajout, une autre chose.
const MOVES: &[&str] = &[
    // Français
    "faut", "seconde", "abord", "avant", "apres", "des", "ou", "plutot", "aussi", "encore", "puis", "ensuite", "tard", "demain", "soir",
    "matin", "midi", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche", "heure", "heures", "h", "semaine", "mois",
    "a", "au", "aux", "chez", "avec", "et", "copie", "change", "changer", "modifie", "ajoute", "ajouter", "enleve", "retire", "remplace",
    "corrige", "mets", "qui", "quoi", "que", "sur", "peut", "voir", "relire", "brouillon", "test", "irait", "serait", "pourrait",
    "aurait", "autre", "envoie moi", "envoyez moi", "supprime",
    // Anglais
    "before", "after", "first", "later", "tomorrow", "tonight", "morning", "evening", "monday", "tuesday", "wednesday", "thursday",
    "friday", "saturday", "sunday", "to", "also", "and", "add", "remove", "replace", "edit", "instead", "with", "could", "would", "or",
    "send me",
    // Allemand
    "erst", "bevor", "nach", "spater", "morgen", "heute", "abend", "montag", "dienstag", "mittwoch", "donnerstag", "freitag", "samstag",
    "sonntag", "uhr", "auch", "und", "oder", "zu", "zum", "zur", "andere", "andern", "statt", "lieber", "mit", "mir", "wer", "wie",
    // Espagnol (« y » manque : c’est aussi « vas-y »)
    "antes", "despues", "luego", "manana", "noche", "tarde", "lunes", "martes", "miercoles", "jueves", "viernes", "sabado", "domingo",
    "tambien", "o", "al", "para", "cambia", "anade", "quita", "con", "quien", "como", "mandame", "enviame",
    // Italien
    "prima", "dopo", "poi", "domani", "stasera", "sera", "lunedi", "martedi", "mercoledi", "giovedi", "venerdi", "sabato", "domenica",
    "anche", "e", "ad", "ai", "alla", "allo", "agli", "togli", "aggiungi", "chi", "come", "mandami", "inviami",
];

/// Les accords de `GO` qui disent de le faire ; un simple « oui » au milieu d’une phrase ne suffit pas.
const SENDS: &[&str] = &[
    "vas y", "allez y", "confirme", "valide", "envoie", "envoyez", "envoyer", "do it", "confirm", "send", "los", "abschicken",
    "schicken", "senden", "absenden", "adelante", "hazlo", "confirma", "confirmo", "envia", "envialo", "enviala", "enviar", "enviarlo",
    "mandalo", "mandala", "vai", "procedi", "fallo", "conferma", "confermo", "invia", "invialo", "inviala", "inviare", "inviarlo",
];

/// Verbes et tours qui font partir, en plus de `GO`. Sans l’un d’eux, « super, merci » n’accorde rien.
const ACTS: &[&str] = &[
    "lance", "balance", "expedie", "partir", "part", "parti", "vazy", "pars", "publie", "publier", "fais", "fait", "faire", "y va", "y aller",
    "feu vert", "envoi", "procede", "execute", "poste",
    "ship", "go", "launch", "publish", "post", "out",
    "raus", "losschicken", "mach", "schick", "schicke", "sende", "leg los", "ab",
    "manda", "lanza", "publica", "haz", "salga", "despacha",
    "spedisci", "spediscilo", "pubblica", "parti", "partire", "fai", "lancia", "mandalo",
];

/// Mots d’approbation, sans effet sur le sens d’un accord.
const FINE: &[&str] = &[
    "c", "ca", "cela", "est", "bon", "bonne", "bien", "tout", "tres", "super", "parfait", "parfaite", "nickel", "impeccable", "genial",
    "top", "exactement", "voila", "roule", "marche", "me", "va", "convient", "semble", "je", "suis", "on", "peut", "tu", "peux", "vous",
    "pouvez", "le", "la", "les", "l", "comme", "tel", "tels", "telle", "quel", "quels", "quelle", "allez", "alors", "moi", "pour", "mail",
    "message", "hop", "bah", "ben", "eh", "maintenant", "tout de suite", "suite", "direct", "directement", "ok", "d", "accord", "ce", "cet", "cette",
    "good", "great", "perfect", "fine", "looks", "sounds", "all", "it", "that", "this", "them", "is", "s", "i", "m", "just", "now", "you",
    "can", "please", "right", "for", "the", "ready", "sure", "of", "course", "email",
    "gut", "passt", "so", "perfekt", "alles", "klar", "dann", "jetzt", "bitte", "einverstanden", "es", "das", "die", "den", "du", "kannst",
    "sie", "konnen", "ist", "sieht", "aus", "gerne",
    "esta", "perfecto", "correcto", "venga", "claro", "lo", "ya", "puedes", "puede", "todo", "ahora", "el", "correo", "mensaje",
    "bene", "benissimo", "perfetto", "ottimo", "dai", "pure", "puoi", "puo", "tutto", "certo", "adesso", "ora", "il", "messaggio",
];

/// « Sì » et « sí » : un oui, jamais le « si » d’une condition. « È » : « est », jamais « et ».
fn spelled(text: &str) -> String {
    let said = |word: &str| match word {
        "sì" | "sí" => "oui".to_string(),
        "è" => "est".to_string(),
        other => other.to_string(),
    };
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(said).collect::<Vec<_>>().join(" ")
}

/// Des ordres et des mots de salut : une majuscule en début de phrase n’en fait pas des noms.
const ORDERS: &[&str] = &[
    "montre", "affiche", "appelle", "ouvre", "ferme", "cherche", "trouve", "ecris", "lis", "dis", "demande", "prends", "note", "resume", "continue", "reviens",
    "regarde", "ecoute", "coupe", "parle", "donne", "voila", "bonjour", "bonsoir", "salut",
    "show", "call", "open", "close", "find", "write", "read", "tell", "ask", "give", "look", "hello", "hi", "hey",
    "zeig", "zeige", "ruf", "offne", "schliess", "such", "frag", "sag", "gib", "hallo", "guten",
    "muestra", "llama", "abre", "cierra", "busca", "pregunta", "escribe", "lee", "dime", "dame", "hola", "buenos",
    "mostra", "chiama", "apri", "chiudi", "cerca", "chiedi", "scrivi", "leggi", "dimmi", "dammi", "ciao", "buongiorno",
];

/// Un mot de tous les jours : un accord, une réserve, un ordre. Jamais un nom de personne.
pub(super) fn is_common(word: &str) -> bool {
    let words = plain(word);
    let known = |word: &String| {
        [GO, WITH, POLITE, ACTS, FINE, RESERVES, MOVES, HOLDS, CANCEL, ORDERS].iter().flat_map(|list| list.iter()).any(|phrase| phrase.split(' ').any(|part| part == word))
    };
    !words.is_empty() && words.iter().any(known)
}

fn holds(words: &[String], lists: &[&[&str]]) -> bool {
    lists.iter().flat_map(|list| list.iter()).any(|held| {
        let held: Vec<&str> = held.split(' ').collect();
        words.windows(held.len()).any(|window| window.iter().zip(&held).all(|(word, held)| word == held))
    })
}

/// Une question, une négation, une réserve ou une condition : aucun geste ne se fait sur ces mots. `chosen` : les mots
/// du bouton ou du choix nommé, qui ne comptent pas (« Pas maintenant »).
pub fn reserved(text: &str, chosen: &str) -> bool {
    let chosen = plain(chosen);
    let words: Vec<String> = plain(&spelled(text)).into_iter().filter(|word| !chosen.contains(word)).collect();
    text.contains(['?', '？', '¿']) || holds(&words, &[RESERVES])
}

/// Négations et attentes qui retiennent un accord déjà donné. Une nouvelle demande (« Comment va… ») n’en est pas une.
const HOLDS: &[&str] = &[
    "non", "nan", "nope", "pas", "jamais", "attends", "attend", "attendez", "minute", "seconde", "arrete", "arretez", "stop", "annule", "annulez",
    "annuler", "laisse", "oublie", "retiens", "no", "not", "don", "dont", "never", "wait", "hold", "cancel", "forget", "nein", "nicht", "warte",
    "warten", "moment", "halt", "abbrechen", "nunca", "espera", "espere", "cancela", "cancelar", "aspetta", "aspetti", "fermo", "annulla", "ferma",
];

/// Des mots qui commencent par une négation ou une attente (« non », « attends », « euh non, change l’objet ») retiennent
/// l’accord qui vient d’être donné.
pub fn holds_back(text: &str) -> bool {
    let words = plain(&spelled(text));
    holds(&words[..words.len().min(3)], &[HOLDS])
}

/// Un accord que Laya lit ne vaut que si rien ne le retient, ne le change ni ne le déplace, et si chaque mot est déjà
/// connu dans un accord : ceux des règles, des exemples (`known`) et du bouton (`label`). Il faut au moins un mot qui
/// fait partir. Un nombre, un nom, un mot jamais entendu : à l’agent.
pub fn may_agree(text: &str, known: &std::collections::HashSet<String>, label: &str) -> bool {
    let words = plain(text);
    let label = plain(label);
    let ruled = |word: &String| [GO, WITH, POLITE, ACTS, FINE].iter().flat_map(|list| list.iter()).any(|phrase| phrase.split(' ').any(|part| part == word));
    let free: Vec<String> = plain(&spelled(text)).into_iter().filter(|word| !label.contains(word)).collect();
    !words.is_empty()
        && words.len() <= 14
        && !text.contains(['?', '？', '¿'])
        && !holds(&plain(&spelled(text)), &[RESERVES])
        && !holds(&free, &[MOVES])
        && (holds(&words, &[SENDS, ACTS]) || (!label.is_empty() && words.windows(label.len()).any(|window| window == label)))
        && words.iter().all(|word| !word.chars().any(|c| c.is_ascii_digit()) && (known.contains(word) || label.contains(word) || ruled(word)))
}

/// Rien ne nie, ne retient, ne change ni ne déplace ces mots.
pub fn is_plain(text: &str) -> bool {
    !reserved(text, "") && !holds(&plain(&spelled(text)), &[MOVES])
}

/// Un oui qui ne dit rien d’autre : une phrase de `yes`, sans réserve, et chaque mot est connu (les oui, les politesses,
/// `around`). « Vas-y, montre la réunion » demande autre chose.
pub(super) fn only_agrees(text: &str, yes: &[&str], around: &[String]) -> bool {
    let words = plain(&spelled(text));
    let known = |word: &String| around.contains(word) || [yes, WITH, POLITE].iter().flat_map(|list| list.iter()).any(|phrase| phrase.split(' ').any(|part| part == word));
    !reserved(text, "") && holds(&words, &[yes]) && words.iter().filter(|word| !word.is_empty()).all(known)
}

/// Les mots des accords connus, pour [`may_agree`].
pub fn vocabulary<'a>(agreements: impl Iterator<Item = &'a str>) -> std::collections::HashSet<String> {
    agreements.flat_map(plain).collect()
}

#[cfg(test)]
mod tests {
    use super::super::questions::{interpret_preview, SpokenPreview};
    use super::*;

    /// Un mail montré, avec son bouton « Envoyer ».
    fn mail(said: &str) -> SpokenPreview {
        interpret_preview(said, Some("Envoyer"))
    }

    #[test]
    fn a_whole_phrase_of_agreement_sends() {
        for said in [
            "oui", "Oui.", "envoie", "envoie-le", "Envoie-les !", "envoyez", "Envoyer", "oui envoie", "Oui, envoie-le.", "vas-y",
            "Vas-y, envoie", "allez-y", "ok envoie", "D’accord, envoie-le", "oui oui", "Envoie ça, merci", "Oui Alfred, vas-y",
            "je confirme", "valide", "envoie-le s’il te plaît", "allez, envoie",
            "yes", "Send it", "yes, send it please", "ok go ahead", "go", "confirm",
            "ja", "Ja, bitte", "schick es ab", "okay, senden", "ich bestätige",
            "sí", "si", "envíalo", "vale, envíalo", "Sí, adelante", "confirmo",
            "sì", "invialo", "va bene, invia", "sì, procedi", "confermo",
        ] {
            assert_eq!(mail(said), SpokenPreview::Approve, "{said}");
        }
    }

    #[test]
    fn a_negation_a_reserve_or_one_more_word_never_sends() {
        for said in [
            "envoie pas", "envoie pas ça", "n’envoie pas", "ne l’envoie pas", "envoie rien", "envoie plus", "oui mais attends",
            "oui mais non", "oui non", "oui et non", "vas-y pas", "vas-y doucement", "vas-tu l’envoyer", "ok", "d’accord", "merci",
            "envoie ?", "oui ?", "envoie demain", "envoie à Marie", "oui demain", "oui à Paul", "valide pas", "confirme avec Paul",
            "non, envoie-le", "non non envoie", "allez", "allez non", "ouille", "attends", "pas encore", "pas maintenant",
            "don’t send", "do not send it", "yes but wait", "yes but no", "go back", "go away", "send later", "send it to Paul",
            "nicht senden", "ja aber warte", "ja nein", "schick es nicht", "senden Sie nicht",
            "no lo envíes", "sí pero espera", "sí no", "envíalo mañana", "no envíes",
            "non inviarlo", "sì ma aspetta", "sì no", "invia dopo", "non inviare",
        ] {
            assert_eq!(mail(said), SpokenPreview::Free, "{said}");
        }
    }

    #[test]
    fn only_a_whole_refusal_refuses() {
        for said in [
            "non", "Non merci", "non non", "annule", "Annule ça", "non, annule", "stop", "laisse tomber", "no", "No thanks", "cancel",
            "nein", "Nein danke", "abbrechen", "cancela", "no gracias", "annulla", "no grazie",
        ] {
            assert_eq!(mail(said), SpokenPreview::Decline, "{said}");
        }
        for said in [
            "non, envoie-le", "non mais envoie", "non attends", "non plutôt demain", "annule pas", "stop ou encore", "nous verrons",
            "no wait", "no, send it", "nein, schick es", "no, envíalo", "no, invialo", "non annullare", "no cancelar", "no cancel",
        ] {
            assert_eq!(mail(said), SpokenPreview::Free, "{said}");
        }
    }

    #[test]
    fn a_change_needs_something_to_change() {
        assert_eq!(mail("Modifie : mets mardi 24"), SpokenPreview::Change("mets mardi 24".into()));
        assert_eq!(mail("modifie"), SpokenPreview::Change(String::new()));
        for said in ["modifie pas", "change rien, envoie", "ne modifie rien", "change nothing"] {
            assert_eq!(mail(said), SpokenPreview::Free, "{said}");
        }
    }

    #[test]
    fn an_authorization_needs_a_whole_phrase_too() {
        for said in ["Autorise", "oui", "ok", "D’accord", "oui, autorise", "vas-y", "j’accepte", "allow", "yes please", "erlauben", "sí, autoriza", "va bene"] {
            assert!(allows(said) && !denies(said), "{said}");
        }
        for said in ["Refuse", "non", "non merci", "je refuse", "non, refuse", "deny", "nein", "rechazar", "rifiuta"] {
            assert!(denies(said) && !allows(said), "{said}");
        }
        for said in [
            "oui mais attends", "autorise pas", "n’autorise pas", "ok non", "oui non", "okapi", "non, autorise", "nous verrons", "refuse pas",
            "d’accord mais pas là", "vas-y pas", "yes but no", "not now", "ja nein", "no, autoriza", "non rifiutare", "no rechazar", "autorise ?", "",
        ] {
            assert!(!allows(said) && !denies(said), "{said}");
        }
    }
}
