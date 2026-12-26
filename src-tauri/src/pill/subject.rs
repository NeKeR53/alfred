//! Le sujet d’une réponse (AP-143) : ce qui la relie à sa demande, pour la suivre quand plusieurs tournent.
//!
//! L’agent l’écrit en tête de sa réponse, dans un commentaire HTML que personne ne voit : `<!-- sujet : Icônes des
//! agents | Pour les icônes des agents -->`. La coquille le retire et le joint à la réponse ; le cœur le retire aussi,
//! par sûreté. Sans lui, un repli : le nom de l’automatisation, le titre court de la mission, les premiers mots de la
//! demande. Rien de sûr : pas de sujet. Jamais une erreur, jamais une relance. La voix ne le dit pas.

use serde_json::Value;

/// La consigne, écrite une fois : la pastille et la charte d’un agent la donnent.
pub const INSTRUCTION: &str = "Commence ta réponse finale par une ligne que l’utilisateur ne voit pas : `<!-- sujet : Icônes des agents -->`. Ce dont tu parles en 2 à 5 mots, sans verbe ni ponctuation finale, dans la langue de l’utilisateur. Garde le même sujet pour la suite d’une même demande, et, au retour d’une mission, celui de la demande d’origine. Ne parle jamais de cette ligne ; elle ne compte pas dans la longueur de ta réponse.";

/// Ce qui relie une réponse à sa demande, à l’écran.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Reminder {
    /// De quoi elle parle.
    pub subject: String,
}

/// Un sujet tient en une ligne de la pastille.
const MAX: usize = 48;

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
    let text = plain(text);
    if text.chars().count() <= MAX {
        return Some(text).filter(|text| !text.is_empty());
    }
    let head: String = text.chars().take(MAX - 1).collect();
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

/// Le texte sans sa ligne de sujet, et le sujet qu’elle portait. Un bloc de code reste tel quel.
pub fn strip(text: &str) -> (String, Option<Reminder>) {
    if !text.contains("<!--") {
        return (text.to_string(), None);
    }
    let mut subject = None;
    let mut fenced = false;
    let mut kept = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        match marked(line).filter(|_| !fenced) {
            Some((said, rest)) => {
                if subject.is_none() {
                    // Une marque après une barre n’est pas le sujet.
                    subject = said.and_then(|said| clean(said.split('|').next().unwrap_or_default()));
                }
                if !rest.trim().is_empty() {
                    kept.push(rest.trim_start());
                }
            }
            None => kept.push(line),
        }
    }
    (kept.join("\n").trim().to_string(), subject.map(|subject| Reminder { subject }))
}

/// Les premiers mots d’une demande.
fn of_words(request: &str) -> Option<String> {
    clean(request.lines().map(str::trim).find(|line| !line.is_empty())?)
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
    /// Le titre de la mission dont elle rend compte.
    pub mission: Option<String>,
    /// La demande de l’utilisateur.
    pub request: Option<String>,
}

pub fn resolve(about: About) -> Option<Reminder> {
    about
        .written
        .and_then(|written| clean(&written))
        .or_else(|| about.mission.and_then(|key| of_key(&key)))
        .or_else(|| about.request.and_then(|request| of_words(&request)))
        .map(|subject| Reminder { subject })
}

/// Le sujet qu’une réponse de la coquille porte.
pub fn written(answer: &Value) -> Option<String> {
    clean(answer["subject"].as_str()?)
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
        Some(Reminder { subject: text.to_string() })
    }

    #[test]
    fn the_line_is_read_and_removed() {
        let (text, found) = strip("<!-- sujet : Icônes des agents -->\n\nTrois images sont prêtes.");
        assert_eq!((text.as_str(), found), ("Trois images sont prêtes.", some("Icônes des agents")));
        assert_eq!(strip("<!--sujet: Panier | autre chose-->C’est fait."), ("C’est fait.".to_string(), some("Panier")));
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
            resolve(About { written: written.map(Into::into), mission: mission.map(Into::into), request: request.map(Into::into) })
        };
        assert_eq!(all(Some("Écrit"), Some("tri"), Some("Trie")), some("Écrit"));
        assert_eq!(all(None, Some("corrige-fond-icones"), Some("Trie")), some("corrige-fond-icones"));
        assert_eq!(all(None, Some("Mails · 3f2a"), Some("Trie mes mails.")), some("Trie mes mails"));
        assert_eq!(all(None, None, Some("  \n ")), None);
        assert!(opens_with("Relevé : 3 mails", "Relevé") && !opens_with("Relevés", "Relevé"));
    }
}
