//! Les balises de la phrase à dire, dans une réponse (AP-145) : `<say>`, `<say aloud>` (AP-159) et `<say voice="…">`
//! (AP-169). Elles ne se voient nulle part, la phrase reste.

/// La marque d’ouverture et de fermeture de la phrase à dire (AP-145). `<say aloud>` : demandée à entendre (AP-159).
/// `voice="…"` : la voix de la bibliothèque qui la dit (AP-169).
const SAY: &str = "<say";
const SAY_END: &str = "</say>";

/// La première phrase marquée d’une réponse, la première marquée `aloud`, et la première voix demandée.
#[derive(Debug, Default, PartialEq)]
pub struct Marked {
    pub say: Option<String>,
    pub aloud: Option<String>,
    pub voice: Option<String>,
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
pub fn untagged(line: &str, marked: &mut Marked) -> String {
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

/// Ce qu’une réponse marque pour la voix. Un bloc de code et la ligne cachée de tête ne marquent rien.
pub fn marks(reply: &str) -> Marked {
    let mut found = Marked::default();
    if !reply.contains('<') {
        return found;
    }
    let mut fenced = false;
    for line in reply.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced {
            let line = line.trim_start().strip_prefix("<!--").map_or(line, |inside| inside.split_once("-->").map_or("", |(_, rest)| rest));
            untagged(line, &mut found);
        }
    }
    found
}
