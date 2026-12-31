//! Ce qui ne doit pas quitter le poste : chemins et secrets écrits dans un fichier.

use super::adapters::folders;
use std::collections::BTreeSet;
use std::path::Path;
use crate::kernel::space::Space;

pub(super) fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') || byte >= 0x80
}

/// `/Users/<nom>` en début de chemin. Précédé d’un caractère d’hôte ou de chemin, c’est la suite d’une adresse web
/// (« https://api.exemple.fr/Users/12 ») ; suivi d’un nombre seul, une route d’API : ni l’un ni l’autre ne
/// désigne un dossier personnel.
pub(super) fn has_user_path(line: &str) -> bool {
    let bytes = line.as_bytes();
    line.match_indices("/Users/").any(|(at, pattern)| {
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'.' | b'-' | b'_' | b'}' | b'%')) {
            return false;
        }
        let name: Vec<u8> = bytes[at + pattern.len()..].iter().copied().take_while(|byte| is_name_byte(*byte)).collect();
        !name.is_empty() && !name.iter().all(u8::is_ascii_digit)
    })
}

/// `C:\Users\…`, sous ses trois écritures : barres inverses, barres inverses doublées (JSON, chaînes), barres obliques.
pub(super) fn has_windows_user_path(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    [":\\users\\", ":\\\\users\\\\", ":/users/"].iter().any(|pattern| {
        lower.match_indices(pattern).any(|(at, _)| {
            at >= 1 && bytes[at - 1].is_ascii_alphabetic() && (at < 2 || !bytes[at - 2].is_ascii_alphanumeric())
        })
    })
}

pub(super) fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
}

/// « Bearer » suivi d’un long jeton écrit en dur ; `Bearer ${jeton}` n’en est pas un.
pub(super) fn has_bearer_token(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    lower.match_indices("bearer ").any(|(at, pattern)| {
        bytes[at + pattern.len()..].iter().take_while(|byte| is_token_byte(**byte)).count() >= 20
    })
}

pub(super) const SECRET_WORDS: [&str; 7] = ["password", "passwd", "secret", "token", "apikey", "api_key", "api-key"];

/// Champ dont le nom se termine par « password », « secret », « token »… et qui reçoit une longue valeur écrite en
/// dur, sans espace ni interpolation. Une description en clair ou une référence à une variable ne sont pas signalées.
pub(super) fn has_literal_secret(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let skip_spaces = |mut index: usize| {
        while bytes.get(index).is_some_and(|byte| *byte == b' ' || *byte == b'\t') {
            index += 1;
        }
        index
    };
    SECRET_WORDS.iter().any(|word| {
        lower.match_indices(word).any(|(at, _)| {
            let mut index = at + word.len();
            // Le mot doit terminer le nom du champ : « tokenUrl » ou « secretName » désignent autre chose.
            if bytes.get(index).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_') {
                return false;
            }
            if matches!(bytes.get(index), Some(b'"' | b'\'')) {
                index += 1;
            }
            index = skip_spaces(index);
            if !matches!(bytes.get(index), Some(b':' | b'=')) {
                return false;
            }
            index += 1;
            // « == » compare et « => » déclare une fonction : aucune valeur n’est affectée.
            if matches!(bytes.get(index), Some(b'=' | b'>')) {
                return false;
            }
            index = skip_spaces(index);
            let Some(quote @ (b'"' | b'\'' | b'`')) = bytes.get(index).copied() else { return false };
            let rest = &bytes[index + 1..];
            let Some(end) = rest.iter().position(|byte| *byte == quote) else { return false };
            let value = &rest[..end];
            value.len() >= 12
                && !value.iter().any(u8::is_ascii_whitespace)
                && !value.windows(2).any(|pair| pair == b"${")
        })
    })
}

pub(super) const TOKEN_PREFIXES: [&str; 8] = ["ghp_", "gho_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "sk-", "AKIA"];

/// Jeton d’un service connu, reconnaissable à son préfixe quel que soit l’endroit où il est écrit.
pub(super) fn has_known_token(line: &str) -> bool {
    let bytes = line.as_bytes();
    TOKEN_PREFIXES.iter().any(|prefix| {
        line.match_indices(prefix).any(|(at, _)| {
            if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'_' | b'-')) {
                return false;
            }
            let token: Vec<u8> = bytes[at + prefix.len()..]
                .iter()
                .copied()
                .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
                .collect();
            let minimum = if *prefix == "AKIA" { 16 } else { 20 };
            // Un chiffre au moins : écarte les noms de classes et d’identifiants à tirets (« sk-… »).
            token.len() >= minimum && token.iter().any(u8::is_ascii_digit)
        })
    })
}

/// Ce qu’une ligne contient et qui ne doit pas quitter le poste.
pub(super) fn scan_line(line: &str, local_paths: &[String]) -> Vec<&'static str> {
    let mut found = Vec::new();
    if local_paths.iter().any(|path| line.contains(path.as_str())) {
        found.push(crate::kernel::i18n::fr("Chemin absolu de ce poste (dossier de l’espace de travail ou dossier personnel)."));
    } else if has_user_path(line) || has_windows_user_path(line) {
        found.push(crate::kernel::i18n::fr("Chemin absolu d’un poste (/Users/… ou C:\\Users\\…)."));
    }
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
        found.push(crate::kernel::i18n::fr("Clé privée (bloc PEM)."));
    }
    if has_bearer_token(line) {
        found.push(crate::kernel::i18n::fr("Jeton écrit en clair après « Bearer »."));
    } else if has_literal_secret(line) {
        found.push(crate::kernel::i18n::fr("Valeur écrite en clair dans un champ de mot de passe, de secret ou de jeton."));
    } else if has_known_token(line) {
        found.push(crate::kernel::i18n::fr("Jeton d’accès reconnaissable à son préfixe."));
    }
    found
}

/// Chemins de ce poste à ne jamais publier, sous les écritures qu’ils prennent dans du code ou du JSON.
pub(super) fn local_paths(space: &Space) -> Vec<String> {
    let mut paths = BTreeSet::new();
    let mut add = |path: &Path| {
        let text = path.to_string_lossy().to_string();
        // Une racine (« / », « C:\ ») figurerait dans n’importe quel fichier.
        if text.len() >= 4 {
            paths.insert(text.replace('\\', "\\\\"));
            paths.insert(text.replace('\\', "/"));
            paths.insert(text);
        }
    };
    add(&space.root);
    if let Some(canonical) = folders::real_path(&space.root) {
        add(&canonical);
    }
    if let Some(home) = crate::kernel::layout::home_dir() {
        add(&home);
    }
    paths.into_iter().collect()
}
