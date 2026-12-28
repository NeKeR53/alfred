//! Le sujet d’une réponse (AP-143) : ce qui la relie à sa demande, pour la suivre quand plusieurs tournent.
//!
//! L’agent l’écrit en tête de sa réponse, dans un commentaire HTML que personne ne voit : `<!-- sujet : Icônes des
//! agents | Pour les icônes des agents -->`. La coquille le retire et le joint à la réponse ; le cœur le retire aussi,
//! par sûreté. Sans lui, un repli : le nom de l’automatisation, le titre court de la mission, les premiers mots de la
//! demande. Rien de sûr : pas de sujet. Jamais une erreur, jamais une relance. La voix ne le dit pas.
//!
//! AP-145 : après une barre, la même ligne résume la demande (« Vous avez demandé… »), montré dans la carte. La phrase à
//! dire, elle, est marquée dans la réponse : `<say>Le chargeur est dans le panier.</say>`. Les balises ne se voient
//! nulle part, la phrase reste. `<say aloud>` (AP-159) : l’utilisateur a demandé à l’entendre, même s’il a écrit.

use serde_json::Value;

/// La consigne, écrite une fois : la pastille et la charte d’un agent la donnent.
pub const INSTRUCTION: &str = "Commence ta réponse finale par une ligne que l’utilisateur ne voit pas : `<!-- sujet : Icônes des agents | Vous avez demandé des icônes sans fond. -->`. Avant la barre, ce dont tu parles en 2 à 5 mots, sans verbe ni ponctuation finale ; après la barre, une phrase qui résume sa demande, en le vouvoyant ; le tout dans sa langue. Garde le même sujet pour la suite d’une même demande, et, au retour d’une mission, celui de la demande d’origine. Ne parle jamais de cette ligne ; elle ne compte pas dans la longueur de ta réponse.";

/// Ce qui relie une réponse à sa demande, à l’écran.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Reminder {
    /// De quoi elle parle.
    pub subject: String,
    /// Sa demande, en une phrase (AP-145).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
}

impl Reminder {
    pub fn of(subject: impl Into<String>) -> Self {
        Self { subject: subject.into(), request: None }
    }
}

/// Un sujet tient en une ligne de la pastille.
const MAX: usize = 48;
/// Le résumé d’une demande tient en deux lignes d’une carte.
const MAX_REQUEST: usize = 140;

/// Sans Markdown, sans espaces doublés ni ponctuation finale.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    // Un lien garde son libellé.
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|at| open + at) else { break };
        let Some(end) = rest[close..].find(')').map(|at| close + at) else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    let out: String = out.chars().filter(|c| !matches!(c, '*' | '`' | '#')).collect();
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    out.trim_matches(|c: char| c.is_whitespace() || matches!(c, '_' | '>' | '-' | '«' | '»' | '"' | '“' | '”'))
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!' | '?' | ':' | ';' | ',' | '…'))
        .to_string()
}

/// Un sujet propre, coupé entre deux mots (« … » le dit), ou rien.
pub fn clean(text: &str) -> Option<String> {
    cut(plain(text), MAX)
}

/// La phrase qui résume une demande, propre, avec son point.
pub fn clean_request(text: &str) -> Option<String> {
    let said = cut(plain(text), MAX_REQUEST)?;
    Some(if said.ends_with('…') { said } else { format!("{said}.") })
}

fn cut(text: String, max: usize) -> Option<String> {
    if text.chars().count() <= max {
        return Some(text).filter(|text| !text.is_empty());
    }
    let head: String = text.chars().take(max - 1).collect();
    let head = head.rfind(' ').map_or(head.as_str(), |at| &head[..at]);
    Some(format!("{}…", head.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';'))))
}

/// Ce qu’une ligne de sujet contient, et ce qui la suit sur la même ligne. `None` : ce n’en est pas une.
fn marked(line: &str) -> Option<(Option<&str>, &str)> {
    let inside = line.trim_start().strip_prefix("<!--")?.trim_start();
    let word = inside.get(..5)?;
    if !word.eq_ignore_ascii_case("sujet") {
        return None;
    }
    let inside = inside[5..].trim_start().strip_prefix(':')?;
    // Coupée avant sa fin : la ligne part, rien n’est pris.
    Some(inside.split_once("-->").map_or((None, ""), |(said, rest)| (Some(said), rest)))
}

/// La marque d’ouverture et de fermeture de la phrase à dire (AP-145). `<say aloud>` : demandée à entendre (AP-159).
/// `voice="…"` : la voix de la bibliothèque qui la dit (AP-169).
const SAY: &str = "<say";
const SAY_END: &str = "</say>";

/// La première phrase marquée d’une réponse, la première marquée `aloud`, et la première voix demandée.
#[derive(Debug, Default, PartialEq)]
struct Marked {
    say: Option<String>,
    aloud: Option<String>,
    voice: Option<String>,
}

struct Opening {
    /// Octets de la balise.
    length: usize,
    aloud: bool,
    voice: Option<String>,
}

/// La balise ouvrante au début de `rest` : `<say>`, `<say aloud>`, avec ou sans `voice="…"`.
fn opening(rest: &str) -> Option<Opening> {
    let word = |rest: &str, word: &str| rest.get(..word.len()).is_some_and(|found| found.eq_ignore_ascii_case(word));
    if !word(rest, SAY) {
        return None;
    }
    let mut left = &rest[SAY.len()..];
    let (mut aloud, mut voice) = (false, None);
    loop {
        let spaced = left.starts_with(' ');
        left = left.trim_start_matches(' ');
        if let Some(after) = left.strip_prefix('>') {
            return Some(Opening { length: rest.len() - after.len(), aloud, voice });
        }
        if spaced && word(left, "aloud") {
            (aloud, left) = (true, &left[5..]);
        } else if spaced && word(left, "voice=") {
            let value = &left[6..];
            let quote = value.chars().next()?;
            let closing = match quote {
                '"' | '\'' => quote,
                '“' => '”',
                _ => return None,
            };
            let value = &value[quote.len_utf8()..];
            let end = value.find(closing)?;
            voice = Some(value[..end].trim().to_string()).filter(|voice| !voice.is_empty());
            left = &value[end + closing.len_utf8()..];
        } else {
            return None;
        }
    }
}

/// La ligne sans ses balises `<say>`, et ce qu’elles marquent. Dans du code entre accents graves, elles restent. Une
/// balise sans sa pareille part aussi : la réponse s’écrit peut-être encore.
fn untagged(line: &str, marked: &mut Marked) -> String {
    let mut out = String::new();
    let mut open = None;
    let mut code = false;
    let mut rest = line;
    let tagged = |rest: &str, tag: &str| rest.get(..tag.len()).is_some_and(|found| found.eq_ignore_ascii_case(tag));
    while let Some(first) = rest.chars().next() {
        if let Some(found) = (!code).then(|| opening(rest)).flatten() {
            open = Some((out.len(), found.aloud));
            marked.voice = marked.voice.take().or(found.voice);
            rest = &rest[found.length..];
        } else if !code && tagged(rest, SAY_END) {
            if let Some((from, aloud)) = open.take() {
                let said = Some(out[from..].trim().to_string()).filter(|said: &String| !said.is_empty());
                if aloud {
                    marked.aloud = marked.aloud.take().or_else(|| said.clone());
                }
                marked.say = marked.say.take().or(said);
            }
            rest = &rest[SAY_END.len()..];
        } else {
            code ^= first == '`';
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}

/// Ce qu’une réponse porte en caché.
#[derive(Debug, Default, PartialEq)]
struct Read {
    text: String,
    subject: Option<String>,
    request: Option<String>,
    marked: Marked,
}

fn read(text: &str) -> Read {
    let mut found = Read::default();
    let mut fenced = false;
    let mut kept = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            kept.push(line.to_string());
            continue;
        }
        let line = match marked(line) {
            Some((said, rest)) => {
                if found.subject.is_none() {
                    let mut parts = said.unwrap_or_default().splitn(2, '|');
                    found.subject = parts.next().and_then(clean);
                    found.request = parts.next().and_then(clean_request);
                }
                if rest.trim().is_empty() {
                    continue;
                }
                rest.trim_start()
            }
            None => line,
        };
        let line = untagged(line, &mut found.marked);
        kept.push(line);
    }
    found.text = kept.join("\n").trim().to_string();
    found
}

/// Le texte sans ses marques cachées, et ce que sa ligne de sujet portait. Un bloc de code reste tel quel.
pub fn strip(text: &str) -> (String, Option<Reminder>) {
    if !text.contains('<') {
        return (text.to_string(), None);
    }
    let found = read(text);
    let request = found.request;
    (found.text, found.subject.map(|subject| Reminder { subject, request }))
}

/// La phrase que l’agent a marquée pour la voix.
pub fn said(text: &str) -> Option<String> {
    text.contains('<').then(|| read(text).marked.say).flatten()
}

/// La phrase que l’utilisateur a demandé à entendre : `<say aloud>` (AP-159).
pub fn said_aloud(text: &str) -> Option<String> {
    text.contains('<').then(|| read(text).marked.aloud).flatten()
}

/// La voix demandée pour la phrase : `<say voice="…">` (AP-169).
pub fn said_voice(text: &str) -> Option<String> {
    text.contains('<').then(|| read(text).marked.voice).flatten()
}

/// Les premiers mots d’une demande.
fn first_line(request: &str) -> Option<&str> {
    request.lines().map(str::trim).find(|line| !line.is_empty())
}

/// Le titre court d’une mission ; celui qu’Alfred donne faute de mieux (« Mails · 3f2a ») n’en dit rien.
fn of_key(key: &str) -> Option<String> {
    let default = key.rsplit_once(" · ").is_some_and(|(_, mark)| mark.len() == 4 && mark.chars().all(|c| c.is_ascii_hexdigit()));
    (!default).then(|| clean(key)).flatten()
}

/// Ce qu’on sait d’une réponse, du plus sûr au moins sûr.
#[derive(Debug, Default)]
pub struct About {
    /// Écrit par l’agent.
    pub written: Option<String>,
    /// Le résumé de la demande, écrit par l’agent.
    pub summary: Option<String>,
    /// Le titre de la mission dont elle rend compte.
    pub mission: Option<String>,
    /// La demande de l’utilisateur.
    pub request: Option<String>,
}

pub fn resolve(about: About) -> Option<Reminder> {
    let words = about.request.as_deref().and_then(first_line);
    let subject = about.written.and_then(|written| clean(&written)).or_else(|| about.mission.and_then(|key| of_key(&key))).or_else(|| words.and_then(clean))?;
    // Sans résumé écrit, ses premiers mots ; les mêmes que le sujet ne se répètent pas.
    let request = about.summary.as_deref().and_then(clean_request).or_else(|| words.and_then(clean_request).filter(|words| words.trim_end_matches('.') != subject));
    Some(Reminder { subject, request })
}

/// Le sujet qu’une réponse de la coquille porte.
pub fn written(answer: &Value) -> Option<String> {
    clean(answer["subject"].as_str()?)
}

/// Le résumé de la demande qu’une réponse de la coquille porte.
pub fn summary(answer: &Value) -> Option<String> {
    answer["request"].as_str().map(str::to_string)
}

/// Le titre commence-t-il déjà par le sujet ?
pub fn opens_with(text: &str, subject: &str) -> bool {
    let (text, subject) = (text.to_lowercase(), subject.to_lowercase());
    text.strip_prefix(&subject).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(text: &str) -> Option<Reminder> {
        Some(Reminder::of(text))
    }

    #[test]
    fn the_line_is_read_and_removed() {
        let (text, found) = strip("<!-- sujet : Icônes des agents -->\n\nTrois images sont prêtes.");
        assert_eq!((text.as_str(), found), ("Trois images sont prêtes.", some("Icônes des agents")));
        let asked = strip("<!--sujet: Panier | Vous avez demandé un chargeur-->C’est fait.");
        assert_eq!(asked, ("C’est fait.".to_string(), Some(Reminder { subject: "Panier".into(), request: Some("Vous avez demandé un chargeur.".into()) })));
        assert_eq!(strip("Rien à retirer <!-- ici -->."), ("Rien à retirer <!-- ici -->.".to_string(), None));
    }

    #[test]
    fn a_broken_line_never_shows_and_gives_nothing_wrong() {
        assert_eq!(strip("<!-- sujet : Icônes\nLa réponse."), ("La réponse.".to_string(), None));
        assert_eq!(strip("<!-- sujet : Icô"), (String::new(), None));
        assert_eq!(strip("<!-- sujet : -->\nOui."), ("Oui.".to_string(), None));
        assert_eq!(strip("<!-- sujet : **Scripts** de [Gmail](https://x.fr). -->").1, some("Scripts de Gmail"));
        let long = strip("<!-- sujet : Les icônes de tous les agents de la pastille sur le Mac et sur Windows -->").1.unwrap().subject;
        assert!(long.chars().count() <= MAX && long.ends_with('…'), "{long}");
        // Seule, sans texte : le sujet se lit, rien ne reste.
        assert_eq!(strip("<!-- sujet : Panier -->"), (String::new(), some("Panier")));
        let code = "```html\n<!-- sujet : exemple -->\n```";
        assert_eq!(strip(code), (code.to_string(), None));
    }

    #[test]
    fn the_fallback_follows_its_order_and_never_invents() {
        let all = |written: Option<&str>, mission: Option<&str>, request: Option<&str>| {
            resolve(About { written: written.map(Into::into), mission: mission.map(Into::into), request: request.map(Into::into), summary: None }).map(|found| Reminder::of(found.subject))
        };
        assert_eq!(all(Some("Écrit"), Some("tri"), Some("Trie")), some("Écrit"));
        assert_eq!(all(None, Some("corrige-fond-icones"), Some("Trie")), some("corrige-fond-icones"));
        assert_eq!(all(None, Some("Mails · 3f2a"), Some("Trie mes mails.")), some("Trie mes mails"));
        assert_eq!(all(None, None, Some("  \n ")), None);
        assert!(opens_with("Relevé : 3 mails", "Relevé") && !opens_with("Relevés", "Relevé"));
    }

    /// AP-145 : les balises partent, la phrase reste ; deux marques : la première ; pas fermée ou dans du code.
    #[test]
    fn the_said_sentence_is_marked_in_the_reply() {
        let reply = "<say>Le chargeur est dans le panier.</say> C’est le 70 W, à 45 €.";
        assert_eq!(strip(reply).0, "Le chargeur est dans le panier. C’est le 70 W, à 45 €.");
        assert_eq!(said(reply).as_deref(), Some("Le chargeur est dans le panier."));
        assert_eq!(said("<say>Un.</say> <say>Deux.</say>").as_deref(), Some("Un."));
        assert_eq!(strip("<say>Un.</say> <say>Deux.</say>").0, "Un. Deux.");
        assert_eq!((strip("<say>Le chargeur est").0, said("<say>Le chargeur est")), ("Le chargeur est".to_string(), None));
        for code in ["Écris `<say>` devant.", "```\n<say>x</say>\n```"] {
            assert_eq!((strip(code).0.as_str(), said(code)), (code, None));
        }
        assert_eq!(said("Sans marque."), None);
        // AP-159 : `aloud` se lit à part, et ne se voit pas davantage, même coupée.
        let aloud = "<say aloud>Paul arrive jeudi.</say> Détail.";
        assert_eq!((strip(aloud).0.as_str(), said_aloud(aloud).as_deref(), said(aloud).as_deref()), ("Paul arrive jeudi. Détail.", Some("Paul arrive jeudi."), Some("Paul arrive jeudi.")));
        assert_eq!((said_aloud(reply), strip("<say aloud>Paul").0.as_str()), (None, "Paul"));
    }

    #[test]
    fn the_request_is_written_or_taken_from_its_words() {
        let request = |summary: Option<&str>, words: Option<&str>| resolve(About { written: Some("Icônes".into()), summary: summary.map(Into::into), request: words.map(Into::into), mission: None }).unwrap().request;
        assert_eq!(request(Some("Vous avez demandé des icônes"), Some("fais-les")).as_deref(), Some("Vous avez demandé des icônes."));
        assert_eq!(request(None, Some("Fais des icônes sans fond")).as_deref(), Some("Fais des icônes sans fond."));
        assert_eq!(request(None, None), None);
    }

    /// AP-169 : la voix demandée se lit dans la balise, qui ne se montre pas.
    #[test]
    fn a_say_tag_names_its_voice_without_showing_it() {
        for tag in ["<say voice=\"Ma voix\">", "<say aloud voice='Ma voix'>", "<say voice=“Ma voix” aloud>"] {
            let text = format!("Voici. {tag}Bonjour.</say>");
            assert_eq!(said_voice(&text).as_deref(), Some("Ma voix"), "{tag}");
            assert_eq!(said(&text).as_deref(), Some("Bonjour."));
            assert_eq!(strip(&text).0, "Voici. Bonjour.");
        }
        assert_eq!(said_voice("<say>Bonjour.</say>"), None);
        assert_eq!(strip("`<say voice=\"x\">` et <sayonara>").0, "`<say voice=\"x\">` et <sayonara>");
    }
}
