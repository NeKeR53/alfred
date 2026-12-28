//! La lecture des signes de mise en forme (AP-183) : ce qu’un agent écrit en Markdown devient un texte propre, pour ce que
//! la voix dit et ce que le système montre. La coquille a la même lecture, avec les endroits marqués
//! (`src/lib/inlineText.ts`). Les deux se vérifient sur le même tableau, `src/lib/inlineText.cases.json`.
//!
//! Un signe ouvert jamais fermé (texte coupé) disparaît. `2 * 3`, `a_b_c`, un chemin, une adresse et le contenu d’un code
//! restent tels quels.

use std::ops::Range;

struct Delimiter {
    sign: char,
    length: usize,
    opens: bool,
    closes: bool,
    /// Collé à des lettres ou des chiffres des deux côtés : sans sa paire, il reste écrit.
    inside: bool,
    /// Sa place dans la ligne, en caractères.
    at: usize,
    paired: bool,
}

enum Token {
    Text(String),
    Code(String),
    Delimiter(Delimiter),
}

fn is_space(c: Option<char>) -> bool {
    c.is_none_or(char::is_whitespace)
}

fn is_punctuation(c: Option<char>) -> bool {
    c.is_some_and(|c| !c.is_alphanumeric() && !c.is_whitespace())
}

fn is_letter(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

/// Le mot, au sens large, où tombe `at` : un chemin, une adresse, un nom de fichier.
fn word_around(chars: &[char], at: usize) -> &[char] {
    let from = chars[..at].iter().rposition(|c| c.is_whitespace()).map_or(0, |space| space + 1);
    let to = chars[at..].iter().position(|c| c.is_whitespace()).map_or(chars.len(), |space| at + space);
    &chars[from..to]
}

/// Un `_` de chemin, d’adresse ou d’identifiant ; une `*` de motif de fichiers.
fn is_written(sign: char, word: &[char]) -> bool {
    let pairs = || word.windows(2).map(|pair| (pair[0], pair[1]));
    match sign {
        '_' => {
            word.iter().any(|c| matches!(c, '/' | '\\' | '@'))
                || pairs().any(|(one, next)| one == '.' && next.is_alphanumeric())
                || word.windows(3).any(|w| w[0].is_alphanumeric() && w[1] == '_' && w[2].is_alphanumeric())
        }
        '*' => {
            word.starts_with(&['*', '.'])
                || pairs().any(|pair| pair == ('/', '*') || pair == ('\\', '*'))
                || word.windows(3).any(|w| w[0] != '*' && w[1] == '*' && w[2] == '/')
                || word.windows(4).any(|w| w[0] != '*' && w[1] == '*' && w[2] == '*' && w[3] == '/')
        }
        _ => false,
    }
}

fn run(chars: &[char], at: usize) -> usize {
    chars[at..].iter().take_while(|c| **c == chars[at]).count()
}

/// Le `closing` qui ferme le signe ouvert en `at`.
fn closing_of(chars: &[char], at: usize, opening: char, closing: char) -> Option<usize> {
    let mut depth = 0;
    let mut index = at;
    while index < chars.len() {
        if chars[index] == '\\' {
            index += 1;
        } else if chars[index] == opening {
            depth += 1;
        } else if chars[index] == closing {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

/// La fin de l’adresse d’un lien, ouverte en `at`. Entre chevrons, ou pour une vue avec ses données, les parenthèses de
/// l’intérieur ne comptent pas.
fn address_end(chars: &[char], at: usize) -> Option<usize> {
    let start: String = chars[at + 1..].iter().take(40).collect();
    let start = start.trim_start();
    let data = |rest: &str| rest.find('{').is_some_and(|brace| !rest[..brace].trim_end().contains([' ', ')']));
    let last = if start.starts_with('<') {
        '>'
    } else if start.strip_prefix("vue:").is_some_and(data) {
        '}'
    } else {
        return closing_of(chars, at, '(', ')');
    };
    (at + 1..chars.len()).find(|&index| chars[index] == ')' && chars[index - 1] == last)
}

/// `C:\…`, `\\serveur\…` : une barre y sépare des dossiers, elle n’échappe rien.
fn is_windows_path(word: &[char]) -> bool {
    let start = word.iter().position(|c| c.is_alphabetic() || *c == '\\').unwrap_or(word.len());
    matches!(&word[start..], ['\\', '\\', ..]) || matches!(&word[start..], [drive, ':', '\\', ..] if drive.is_ascii_alphabetic())
}

/// Les morceaux d’une ligne. `offset` : la place de `chars` dans la ligne entière.
fn tokens_of(chars: &[char], offset: usize, tokens: &mut Vec<Token>) {
    let cut = chars.last() == Some(&'…');
    let mut plain = String::new();
    macro_rules! flush {
        () => {
            if !plain.is_empty() {
                tokens.push(Token::Text(std::mem::take(&mut plain)));
            }
        };
    }
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        match c {
            '\\' if next.is_some_and(|next| next.is_ascii_punctuation()) && !is_windows_path(word_around(chars, at)) => {
                plain.extend(next);
                at += 2;
            }
            '`' => {
                let length = run(chars, at);
                let mut end = at + length;
                while end < chars.len() && !(chars[end] == '`' && run(chars, end) == length) {
                    end += if chars[end] == '`' { run(chars, end) } else { 1 };
                }
                if end < chars.len() {
                    let inside: String = chars[at + length..end].iter().collect();
                    let spaced = inside.strip_prefix(' ').and_then(|inside| inside.strip_suffix(' ')).filter(|inside| !inside.trim().is_empty());
                    flush!();
                    tokens.push(Token::Code(spaced.map_or(inside.clone(), str::to_string)));
                    at = end + length;
                } else {
                    at += length;
                }
            }
            '[' | '!' if c == '[' || next == Some('[') => {
                let open = if c == '[' { at } else { at + 1 };
                let close = closing_of(chars, open, '[', ']');
                match close {
                    Some(close) if chars.get(close + 1) == Some(&'(') => {
                        let end = address_end(chars, close + 1);
                        flush!();
                        tokens_of(&chars[open + 1..close], offset + open + 1, tokens);
                        // Coupé dans l’adresse : le libellé reste, la coupe aussi.
                        if end.is_none() && cut {
                            tokens.push(Token::Text("…".to_string()));
                        }
                        at = end.map_or(chars.len(), |end| end + 1);
                    }
                    None if cut => at = open + 1,
                    _ => {
                        plain.push(c);
                        at += 1;
                    }
                }
            }
            '*' | '_' | '~' => {
                let length = run(chars, at);
                let before = at.checked_sub(1).map(|at| chars[at]);
                let after = chars.get(at + length).copied();
                let left = !is_space(after) && (!is_punctuation(after) || is_space(before) || is_punctuation(before));
                let right = !is_space(before) && (!is_punctuation(before) || is_space(after) || is_punctuation(after));
                let inside = is_letter(before) && is_letter(after);
                let literal = length > 3
                    || (c == '~' && length != 2)
                    || (inside && (c == '_' || length == 1 || before.is_some_and(|c| c.is_ascii_digit())))
                    || (is_space(before) && is_space(after) && (length == 1 || after.is_some()))
                    || is_written(c, word_around(chars, at));
                if literal {
                    plain.extend(std::iter::repeat_n(c, length));
                } else {
                    flush!();
                    tokens.push(Token::Delimiter(Delimiter { sign: c, length, opens: left, closes: right, inside, at: offset + at, paired: false }));
                }
                at += length;
            }
            _ => {
                plain.push(c);
                at += 1;
            }
        }
    }
    flush!();
}

fn pair(tokens: &mut [Token]) {
    let mut open: Vec<usize> = Vec::new();
    for index in 0..tokens.len() {
        let Token::Delimiter(token) = &tokens[index] else { continue };
        let (sign, length, opens, closes) = (token.sign, token.length, token.opens, token.closes);
        let found = closes
            .then(|| {
                open.iter().rposition(|&one| matches!(&tokens[one], Token::Delimiter(one) if one.sign == sign && one.length == length))
            })
            .flatten();
        match found {
            Some(at) => {
                for one in [open[at], index] {
                    if let Token::Delimiter(one) = &mut tokens[one] {
                        one.paired = true;
                    }
                }
                open.truncate(at);
            }
            None if opens => open.push(index),
            None => {}
        }
    }
}

/// Une ligne sans ses signes, et les places (en caractères) des signes restés sans paire qui en sont partis.
fn line_of(line: &str, keep_code: &dyn Fn(&str) -> bool) -> (String, Vec<Range<usize>>) {
    let chars: Vec<char> = line.chars().collect();
    let mut tokens = Vec::new();
    tokens_of(&chars, 0, &mut tokens);
    pair(&mut tokens);
    let cut = line.ends_with('…');
    let (mut text, mut dropped) = (String::new(), Vec::new());
    for token in tokens {
        match token {
            Token::Text(plain) => text.push_str(&plain),
            Token::Code(code) if keep_code(&code) => text.push_str(&code),
            Token::Code(_) => {}
            Token::Delimiter(one) if one.paired => {}
            // Sans sa paire : un signe double part ; un simple ne part que d’un texte coupé, il peut être un nom.
            Token::Delimiter(one) => {
                let left = if one.length > 1 { one.inside } else { !(cut && one.opens && !one.closes) };
                if left {
                    text.extend(std::iter::repeat_n(one.sign, one.length));
                } else {
                    dropped.push(one.at..one.at + one.length);
                }
            }
        }
    }
    (text, dropped)
}

/// La ligne sans ses signes de bloc : citation, titre, puce, numéro, case à cocher.
fn without_block(line: &str) -> &str {
    let mut rest = line.trim_start();
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start();
    }
    let followed = |after: &str| after.is_empty() || after.starts_with(char::is_whitespace);
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    if (1..=6).contains(&hashes) && followed(&rest[hashes..]) {
        return rest[hashes..].trim_start();
    }
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let marker = match rest[digits..].chars().next() {
        Some('.' | ')') if (1..=3).contains(&digits) => digits + 1,
        Some(c @ ('-' | '*' | '+' | '•')) if digits == 0 => c.len_utf8(),
        _ => return rest,
    };
    if !followed(&rest[marker..]) {
        return rest;
    }
    let item = rest[marker..].trim_start();
    ["[ ]", "[x]", "[X]"].iter().find_map(|task| item.strip_prefix(task).filter(|after| after.starts_with(char::is_whitespace))).map_or(item, str::trim_start)
}

/// Une ligne de séparation : `---`, `***`, `___`.
fn is_rule(line: &str) -> bool {
    let signs: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    signs.len() >= 3 && matches!(signs[0], '-' | '*' | '_') && signs.iter().all(|c| *c == signs[0])
}

fn fence_of(line: &str) -> Option<&'static str> {
    ["```", "~~~"].into_iter().find(|fence| line.trim_start().starts_with(fence))
}

/// Comme [`plain`], en gardant seulement le code que `keep_code` accepte : la voix n’épelle pas une commande.
pub fn plain_keeping(markdown: &str, keep_code: &dyn Fn(&str) -> bool) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut fence: Option<&str> = None;
    for raw in markdown.lines() {
        let found = fence_of(raw);
        if fence.map_or(found.is_some(), |open| found == Some(open)) {
            fence = if fence.is_some() { None } else { found };
            continue;
        }
        if fence.is_some() {
            lines.push(raw.to_string());
        } else if !is_rule(raw) {
            lines.push(line_of(without_block(raw).trim_end(), keep_code).0);
        }
    }
    lines.join("\n").trim().to_string()
}

/// Le texte sans ses signes, ligne par ligne.
pub fn plain(markdown: &str) -> String {
    plain_keeping(markdown, &|_| true)
}

/// Le Markdown coupé à `max` caractères, avec « … », sans signe ouvert : il se montre encore mis en forme.
pub fn cut(markdown: &str, max: usize) -> String {
    let text = markdown.trim();
    let Some((end, _)) = text.char_indices().nth(max) else { return text.to_string() };
    let head = format!("{}…", text[..end].trim_end());
    // Dans un bloc de code, rien n’est un signe : seul le bloc se referme.
    let mut fence: Option<&str> = None;
    for line in head.lines() {
        let found = fence_of(line);
        if fence.map_or(found.is_some(), |open| found == Some(open)) {
            fence = if fence.is_some() { None } else { found };
        }
    }
    if let Some(fence) = fence {
        return format!("{head}\n{fence}");
    }
    let start = head.rfind("\n\n").map_or(0, |at| at + 2);
    format!("{}{}", &head[..start], closed(&head[start..]))
}

/// Le dernier paragraphe d’un texte coupé, sans les signes restés ouverts.
fn closed(paragraph: &str) -> String {
    let mut chars: Vec<char> = paragraph.chars().collect();
    // Un lien coupé : son libellé reste.
    if let Some(open) = paragraph.rfind('[') {
        let rest = &paragraph[open + 1..];
        let label = match rest.split_once("](") {
            Some((label, address)) if !address.contains(')') => Some(format!("{label}…")),
            None if !rest.contains(']') => Some(rest.to_string()),
            _ => None,
        };
        if let Some(label) = label {
            let before = &paragraph[..open];
            chars = format!("{}{label}", before.strip_suffix('!').unwrap_or(before)).chars().collect();
        }
    }
    let line: String = chars.iter().collect();
    let mut drop = line_of(&line, &|_| true).1;
    drop.extend(open_code(&chars));
    drop.sort_by_key(|range| range.start);
    for range in drop.into_iter().rev() {
        chars.drain(range);
    }
    chars.into_iter().collect()
}

/// Les accents graves qu’aucun autre ne ferme.
fn open_code(chars: &[char]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] != '`' {
            at += 1;
            continue;
        }
        let length = run(chars, at);
        let mut end = at + length;
        while end < chars.len() && !(chars[end] == '`' && run(chars, end) == length) {
            end += if chars[end] == '`' { run(chars, end) } else { 1 };
        }
        if end < chars.len() {
            at = end + length;
        } else {
            found.push(at..at + length);
            at += length;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{cut, plain};

    #[test]
    fn the_shared_table_reads_the_same_as_in_the_shell() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../src/lib/inlineText.cases.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let (from, text) = (case["from"].as_str().unwrap(), case["text"].as_str().unwrap());
            assert_eq!(plain(from), text.trim(), "{}", case["why"]);
        }
    }

    #[test]
    fn a_cut_never_leaves_a_sign_open() {
        for (from, max, shown) in [
            ("Le **réglage** est fait", 40, "Le **réglage** est fait"),
            ("Le **réglage** est fait", 8, "Le rég…"),
            ("Le **réglage** est fait", 16, "Le **réglage** e…"),
            ("Le *réglage* est fait", 7, "Le rég…"),
            ("Lance `npm test` ici", 10, "Lance npm…"),
            ("Voir [le devis](https://exemple.fr)", 25, "Voir le devis…"),
            ("Voir [le devis](https://exemple.fr)", 11, "Voir le de…"),
            ("Avant\n\n**un\ndeux** fin", 14, "Avant\n\nun\nde…"),
            ("```sh\nls **\n```", 10, "```sh\nls *…\n```"),
            ("Il faut *relire le texte", 14, "Il faut relir…"),
        ] {
            assert_eq!(cut(from, max), shown, "{from} coupé à {max}");
        }
    }
}
