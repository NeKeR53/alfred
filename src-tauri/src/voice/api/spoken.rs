//! Ce qui se dit et comment l’écrire : les règles de la phrase, sans état (AP-134, AP-145).

use crate::kernel::error::{AppError, AppResult};

/// Longueur maximale de la phrase dite.
pub const MAX_SPOKEN: usize = 200;
/// Phrases dites, au plus, dans la phrase de `say`.
const MAX_SENTENCES: usize = 2;

/// Consigne jointe à une demande faite à la voix (pastille ; la page Agent a la même, `spokenRequest.ts`).
pub const SPOKEN_CONTEXT_TITLE: &str = "Demande vocale";
pub fn spoken_context_text() -> String {
    format!(
        "Demande faite à la voix : dans ta réponse finale, entoure de `<say>…</say>` la seule phrase qu’Alfred dira à voix haute (une phrase courte, {MAX_SPOKEN} caractères au plus, à la première personne, dans la langue de l’utilisateur, sans Markdown, lien ni chemin) : « <say>Le chargeur est dans le panier.</say> » Elle fait partie de ta réponse : il la lit aussi, écris-la bien. Marque seulement ce qu’il attend. Pas encore de résultat : aucune marque. Jamais « je m’en occupe », « je confie à… » ni le récit de tes étapes. Jamais un brouillon (mail, message), un contenu montré, du code, un tableau, une liste ou un lien : il les lit. Avec `ask_user`, la question est dite après ta phrase et Alfred l’écrit dans la conversation : ne la répète pas."
    )
}

/// Ce que dit la conversation vocale quand la réponse est un brouillon à montrer.
pub(crate) fn draft_phrase() -> String {
    crate::kernel::i18n::tr("J’ai préparé une réponse : elle est dans la conversation.")
}

/// Ce que dit la conversation vocale quand la réponse ne se dit pas en une phrase courte.
pub(crate) fn long_phrase() -> String {
    crate::kernel::i18n::tr("J’ai répondu dans la conversation.")
}

/// Un mot qui ne se dit pas : lien ou chemin.
pub(crate) fn unspeakable_word(word: &str) -> bool {
    let word = word.trim_matches(|c: char| matches!(c, '(' | ')' | '«' | '»' | '"' | ',' | ';' | '.' | '!' | '?' | ':'));
    let lower = word.to_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("www.")
        || word.starts_with('/')
        || word.starts_with("~/")
        || word.starts_with("./")
        || word.starts_with("../")
        || word.matches('/').count() >= 2
        || word.contains('\\')
}

/// Nombre de phrases : une fin de phrase suivie d’un blanc puis d’une majuscule en ouvre une autre.
pub(crate) fn sentences(text: &str) -> usize {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut count = 1;
    for (index, c) in chars.iter().enumerate() {
        if !matches!(c, '.' | '!' | '?' | '…') {
            continue;
        }
        let mut next = index + 1;
        if chars.get(next).is_none_or(|c| !c.is_whitespace()) {
            continue;
        }
        while chars.get(next).is_some_and(|c| c.is_whitespace() || matches!(c, '«' | '"' | '“')) {
            next += 1;
        }
        if chars.get(next).is_some_and(|c| c.is_uppercase()) {
            count += 1;
        }
    }
    count
}

/// Où finit la première phrase de `text`, si une autre la suit (même règle que [`sentences`]).
pub(crate) fn first_sentence_end(text: &str) -> Option<usize> {
    text.char_indices().filter(|(_, c)| matches!(c, '.' | '!' | '?' | '…')).map(|(at, c)| at + c.len_utf8()).find(|end| {
        let rest = &text[*end..];
        rest.starts_with(char::is_whitespace)
            && rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '«' | '"' | '“')).starts_with(char::is_uppercase)
    })
}

/// Vérifie la phrase de `say`. Rien n’est coupé : tout écart est refusé avec sa raison.
pub fn check(text: &str) -> AppResult<String> {
    let phrase = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if phrase.is_empty() {
        return Err(AppError::new("La phrase à dire est vide : dis en une phrase ce que tu as fait ou trouvé."));
    }
    let count = phrase.chars().count();
    if count > MAX_SPOKEN {
        return Err(AppError::new(format!(
            "Phrase à dire trop longue ({count} caractères, {MAX_SPOKEN} au plus) : reformule en une ou deux phrases courtes, sans couper. Le détail reste dans ta réponse écrite."
        )));
    }
    let markup = text.contains('\n')
        || text.contains('`')
        || text.contains('|')
        || text.contains("](")
        || text.contains("**")
        || ["- ", "* ", "# ", "> "].iter().any(|start| phrase.starts_with(start))
        || phrase.split(' ').any(unspeakable_word);
    if markup {
        return Err(AppError::new(
            "La phrase à dire se lit à voix haute : sans Markdown, code, lien, chemin ni liste. Dis seulement l’utile, en mots simples.",
        ));
    }
    let count = sentences(&phrase);
    if count > MAX_SENTENCES {
        return Err(AppError::new(format!(
            "La phrase à dire tient en une ou deux phrases ({count} ici) : reformule plus court."
        )));
    }
    Ok(phrase)
}

/// Une ligne mise à plat pour la reconnaître : sans citation, emphase ni casse.
fn bare(line: &str) -> String {
    line.trim()
        .trim_start_matches(|c: char| c == '>' || c.is_whitespace())
        .trim_start_matches(['*', '_'])
        .to_lowercase()
}

const DRAFT_FIELDS: &[&str] = &[
    "objet :", "objet:", "à :", "a :", "cc :", "subject:", "to:", "cc:", "betreff:", "an:", "asunto:", "para:",
    "oggetto:", "a:",
];
const GREETINGS: &[&str] = &[
    "bonjour", "bonsoir", "salut", "cher ", "chère ", "madame", "monsieur", "hello", "hi ", "dear ", "hallo", "liebe",
    "lieber", "sehr geehrte", "hola", "estimad", "buongiorno", "ciao", "gentile",
];
const CLOSINGS: &[&str] = &[
    "cordialement", "bien à vous", "bien à toi", "bonne journée", "bonne soirée", "à bientôt", "merci d’avance",
    "merci d'avance", "bises", "best regards", "kind regards", "regards", "cheers", "sincerely", "best,", "thanks,",
    "mit freundlichen", "viele grüße", "beste grüße", "saludos", "atentamente", "un saludo", "cordiali saluti",
    "distinti saluti", "un saluto",
];

/// La réponse contient-elle un brouillon (mail, message) : des champs « Objet : », ou une formule d’appel suivie d’une
/// formule de politesse ? Les blocs de code et les citations comptent : un brouillon s’y range souvent.
fn has_draft(markdown: &str) -> bool {
    let lines: Vec<String> = markdown.lines().map(bare).filter(|line| !line.starts_with("```")).collect();
    if lines.iter().any(|line| DRAFT_FIELDS.iter().any(|field| line.starts_with(field) && line.len() > field.len())) {
        return true;
    }
    let Some(greeting) = lines.iter().position(|line| GREETINGS.iter().any(|word| line.starts_with(word))) else {
        return false;
    };
    lines[greeting + 1..].iter().any(|line| CLOSINGS.iter().any(|word| line.starts_with(word)))
}

/// Une ligne qui n’est pas de la prose : titre, liste, tableau, citation, séparateur, image.
fn structured(line: &str) -> bool {
    let line = line.trim_start();
    let numbered = {
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
    };
    numbered
        || ["#", "|", ">", "- ", "* ", "+ ", "---", "***", "![", "<"].iter().any(|start| line.starts_with(start))
}

/// Retire les blocs de code (```…``` et ~~~…~~~), questions comprises.
fn without_fences(markdown: &str) -> String {
    let mut kept = Vec::new();
    let mut fence: Option<&str> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        match fence {
            Some(mark) if trimmed.starts_with(mark) => fence = None,
            Some(_) => {}
            None if trimmed.starts_with("```") => fence = Some("```"),
            None if trimmed.starts_with("~~~") => fence = Some("~~~"),
            None => kept.push(line),
        }
    }
    kept.join("\n")
}

/// Met un texte écrit en texte à dire : sans ses signes (`inline_text.rs`), adresses et chemins retirés. D’un code, un
/// mot simple reste ; une commande ou un chemin part.
pub(crate) fn speakable(prose: &str) -> String {
    let simple = |code: &str| !code.contains(['/', '\\', '.', '(', '=', '_', '{']) && code.split_whitespace().count() <= 2;
    let spoken = crate::kernel::inline_text::plain_keeping(prose, &simple);
    let words: Vec<&str> = spoken.split_whitespace().filter(|word| !unspeakable_word(word)).collect();
    let mut joined = words.join(" ");
    for (gap, fixed) in [(" ,", ","), (" .", "."), ("( )", ""), (" )", ")")] {
        joined = joined.replace(gap, fixed);
    }
    joined.trim().to_string()
}

/// Filet sans `say` : la phrase à dire tirée de la réponse écrite (Markdown), ou `None` si elle est vide ou se lit à l’écran.
pub fn fallback(markdown: &str) -> Option<String> {
    if has_draft(markdown) {
        return None;
    }
    let text = without_fences(markdown);
    let mut lines = text.lines().map(str::trim).skip_while(|line| line.is_empty());
    // Le premier paragraphe, tant qu’il est de la prose.
    let mut prose = Vec::new();
    let mut more = false;
    for line in lines.by_ref() {
        if line.is_empty() {
            break;
        }
        if structured(line) {
            more = true;
            break;
        }
        prose.push(line);
    }
    more = more || lines.any(|line| !line.is_empty());
    let mut phrase = speakable(&prose.join(" "));
    // La première phrase seulement : le reste se lit.
    if let Some(end) = first_sentence_end(&phrase) {
        phrase.truncate(end);
        more = true;
    }
    // Rien à dire, une annonce de ce qui suit (« Voici les tickets : »), ou trop long : la réponse est à lire.
    if phrase.is_empty() || (more && phrase.ends_with(':')) || phrase.chars().count() > MAX_SPOKEN {
        return None;
    }
    Some(phrase)
}

/// Rien à dire de cette réponse, et rien d’autre ne la signale (conversation vocale) : Alfred dit qu’elle est là.
pub fn signal(markdown: &str) -> Option<String> {
    (!markdown.trim().is_empty()).then(|| if has_draft(markdown) { draft_phrase() } else { long_phrase() })
}
