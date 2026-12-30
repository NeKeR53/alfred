//! Langue des textes du cœur montrés à l’utilisateur (messages d’erreur surtout), sur le modèle de l’interface
//! (`src/i18n`) : un fichier par langue dans `src-tauri/locales/`, le français pour référence, repli sur le français.
//!
//! - Le code écrit ses messages en français, comme avant : `AppError::new(format!("Le module « {id} » …"))`.
//! - `locales/fr.json` liste ces textes (gabarits : `{id}`, `{0}`…), relevés dans le code par
//!   `node scripts/rust-messages.mjs`. Chaque autre langue (`en.json`…) donne, pour chacun, sa traduction, avec les
//!   mêmes valeurs entre accolades ; le test `toutes_les_langues_ont_les_textes_du_francais` le vérifie.
//! - Le message reste en français dans le cœur (journaux, tests) ; il est traduit au dernier moment, quand une erreur
//!   part vers l’interface ou une page (`AppError` sérialisée), ou quand un texte est montré (`tr`).
//! - La langue est celle des réglages (`appearance.locale`) : lue au démarrage, changée par `settings.set`.
//!
//! Un message tout fait est retrouvé tel quel ; un message composé est reconnu à son gabarit, et les valeurs qu’il
//! contient (une erreur imbriquée, par exemple) sont traduites à leur tour. Un texte inconnu reste en français.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// Préférence de la langue de l’interface, la même que côté JavaScript.
pub const SETTING: &str = "appearance.locale";

/// Langues du cœur, en plus du français : celles de l’interface (`src/i18n/locales/index.ts`).
const LANGUAGES: [(&str, &str); 4] = [
    ("en", include_str!("../../locales/en.json")),
    ("es", include_str!("../../locales/es.json")),
    ("it", include_str!("../../locales/it.json")),
    ("de", include_str!("../../locales/de.json")),
];

#[cfg(test)]
const REFERENCE: &str = include_str!("../../locales/fr.json");

static LOCALE: RwLock<&'static str> = RwLock::new("fr");

/// Change la langue des textes du cœur. Un code inconnu revient au français.
pub fn set_locale(code: &str) {
    let known = LANGUAGES.iter().map(|(id, _)| *id).find(|id| *id == code).unwrap_or("fr");
    if let Ok(mut locale) = LOCALE.write() {
        *locale = known;
    }
}

/// Langue en cours (`fr`, `en`…).
pub fn locale() -> &'static str {
    LOCALE.read().map(|locale| *locale).unwrap_or("fr")
}

/// Applique la préférence enregistrée (une chaîne JSON, ou rien : le français).
pub fn apply_setting(value: Option<&serde_json::Value>) {
    set_locale(value.and_then(serde_json::Value::as_str).unwrap_or("fr"));
}

#[derive(Debug, Clone, PartialEq)]
enum Part {
    Text(String),
    Value(String),
}

/// Découpe un gabarit : textes et valeurs (`{nom}`) ; `{{` et `}}` sont des accolades du texte.
fn parse(template: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut chars = template.chars().peekable();
    while let Some(char) = chars.next() {
        match char {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                text.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                text.push('}');
            }
            '{' => {
                let name: String = chars.by_ref().take_while(|char| *char != '}').collect();
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                parts.push(Part::Value(name));
            }
            _ => text.push(char),
        }
    }
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    parts
}

/// Noms des valeurs d’un gabarit, triés.
#[cfg(test)]
fn value_names(template: &str) -> Vec<String> {
    let mut names: Vec<String> = parse(template)
        .into_iter()
        .filter_map(|part| match part {
            Part::Value(name) => Some(name),
            Part::Text(_) => None,
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Reconnaît `message` comme une forme de `parts` : les valeurs trouvées, sinon rien. Une valeur prend le moins de
/// texte possible avant le texte qui la suit.
fn matches<'a>(parts: &[Part], message: &'a str, found: &mut Vec<(String, &'a str)>) -> bool {
    match parts.first() {
        None => message.is_empty(),
        Some(Part::Text(text)) => {
            message.strip_prefix(text.as_str()).is_some_and(|rest| matches(&parts[1..], rest, found))
        }
        Some(Part::Value(name)) => match parts.get(1) {
            None => {
                found.push((name.clone(), message));
                true
            }
            Some(Part::Text(next)) => {
                let mut from = 0;
                while let Some(offset) = message[from..].find(next.as_str()) {
                    let at = from + offset;
                    let before = found.len();
                    found.push((name.clone(), &message[..at]));
                    if matches(&parts[1..], &message[at..], found) {
                        return true;
                    }
                    found.truncate(before);
                    from = at + message[at..].chars().next().map_or(1, char::len_utf8);
                }
                false
            }
            // Deux valeurs collées : impossible à séparer, le gabarit n’est pas reconnu.
            Some(Part::Value(_)) => false,
        },
    }
}

struct Entry {
    parts: Vec<Part>,
    /// Longueur du texte fixe : le gabarit le plus précis est essayé d’abord.
    weight: usize,
    translation: String,
}

struct Table {
    exact: HashMap<String, String>,
    templates: Vec<Entry>,
}

fn load(json: &str) -> Table {
    let pairs: HashMap<String, String> = serde_json::from_str(json).unwrap_or_default();
    let mut exact = HashMap::new();
    let mut templates = Vec::new();
    for (french, translation) in pairs {
        let parts = parse(&french);
        if parts.iter().all(|part| matches!(part, Part::Text(_))) {
            exact.insert(parts.iter().map(|part| if let Part::Text(text) = part { text.as_str() } else { "" }).collect(), translation);
        } else {
            let weight = parts.iter().map(|part| if let Part::Text(text) = part { text.len() } else { 0 }).sum();
            templates.push(Entry { parts, weight, translation });
        }
    }
    templates.sort_by_key(|entry| std::cmp::Reverse(entry.weight));
    Table { exact, templates }
}

fn tables() -> &'static HashMap<&'static str, Table> {
    static TABLES: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    TABLES.get_or_init(|| LANGUAGES.iter().map(|(id, json)| (*id, load(json))).collect())
}

/// Remplit un gabarit traduit avec les valeurs trouvées, elles-mêmes traduites.
fn fill(template: &str, values: &[(String, &str)], table: &Table, depth: u8) -> String {
    parse(template)
        .into_iter()
        .map(|part| match part {
            Part::Text(text) => text,
            Part::Value(name) => values
                .iter()
                .find(|(candidate, _)| *candidate == name)
                .map(|(_, value)| translate_in(value, table, depth + 1))
                .unwrap_or_default(),
        })
        .collect()
}

fn translate_in(message: &str, table: &Table, depth: u8) -> String {
    if let Some(translation) = table.exact.get(message) {
        return translation.clone();
    }
    // Une valeur imbriquée trop profonde, ou une valeur vide, reste telle quelle.
    if depth > 3 || message.trim().is_empty() {
        return message.to_string();
    }
    for entry in &table.templates {
        let mut found = Vec::new();
        if matches(&entry.parts, message, &mut found) {
            return fill(&entry.translation, &found, table, depth);
        }
    }
    // Un résumé « déclencheur → action » (journaux) : chaque côté se traduit seul.
    if let Some((before, after)) = message.split_once(" → ") {
        return format!("{} → {}", translate_in(before, table, depth + 1), translate_in(after, table, depth + 1));
    }
    message.to_string()
}

/// Traduit un message écrit en français dans la langue en cours ; un message inconnu reste en français.
pub fn translate(message: &str) -> String {
    match tables().get(locale()) {
        Some(table) => translate_in(message, table, 0),
        None => message.to_string(),
    }
}

/// Un texte montré à l’utilisateur hors d’une erreur (notification, menu) : relevé dans `fr.json` comme les messages
/// d’erreur, traduit dans la langue en cours.
pub fn tr(french: &str) -> String {
    translate(french)
}

/// Un texte français relevé dans `fr.json` mais rendu tel quel : un libellé inséré dans un message (`{what}`, `{kind}`),
/// traduit avec lui quand le message part vers l’interface, ou un libellé traduit plus tard par `tr`.
pub const fn fr<T>(french: T) -> T {
    french
}

/// Traduit, partout dans `value`, les textes rangés sous l’une des `keys` (un texte, ou une liste de textes) : des
/// messages gardés en français (sur le disque, dans un détail d’erreur), montrés dans la langue en cours.
pub fn translate_fields(value: &mut serde_json::Value, keys: &[&str]) {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if keys.contains(&key.as_str()) {
                    match child {
                        Value::String(text) => *text = translate(text),
                        Value::Array(items) => {
                            for item in items.iter_mut() {
                                if let Value::String(text) = item {
                                    *text = translate(text);
                                } else {
                                    translate_fields(item, keys);
                                }
                            }
                        }
                        other => translate_fields(other, keys),
                    }
                } else {
                    translate_fields(child, keys);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| translate_fields(item, keys)),
        _ => {}
    }
}

/// Les gabarits de référence (`fr.json`).
#[cfg(test)]
fn reference() -> Vec<String> {
    serde_json::from_str(REFERENCE).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(pairs: &[(&str, &str)]) -> Table {
        let json = serde_json::to_string(&pairs.iter().copied().collect::<HashMap<_, _>>()).unwrap();
        load(&json)
    }

    #[test]
    fn toutes_les_langues_ont_les_textes_du_francais() {
        let mut reference = reference();
        reference.sort();
        assert!(!reference.is_empty());
        for (id, json) in LANGUAGES {
            let pairs: HashMap<String, String> =
                serde_json::from_str(json).unwrap_or_else(|error| panic!("{id}.json illisible : {error}"));
            let mut keys: Vec<String> = pairs.keys().cloned().collect();
            keys.sort();
            let missing: Vec<&String> = reference.iter().filter(|key| !pairs.contains_key(*key)).collect();
            let extra: Vec<&String> = keys.iter().filter(|key| !reference.contains(key)).collect();
            assert!(
                missing.is_empty() && extra.is_empty(),
                "{id}.json : {} textes manquants (`node scripts/rust-messages.mjs --missing {id}`), {} en trop : {:?} {:?}",
                missing.len(),
                extra.len(),
                missing.iter().take(5).collect::<Vec<_>>(),
                extra.iter().take(5).collect::<Vec<_>>()
            );
            for (french, translation) in &pairs {
                assert!(!translation.trim().is_empty(), "{id}.json : traduction vide pour « {french} »");
                assert_eq!(
                    value_names(translation),
                    value_names(french),
                    "{id}.json : les valeurs entre accolades diffèrent pour « {french} » → « {translation} »"
                );
            }
        }
    }

    #[test]
    fn un_message_tout_fait_et_un_message_compose_sont_traduits() {
        let table = table(&[
            ("La commande a été interrompue.", "The command was interrupted."),
            ("Le module « {id} » est introuvable.", "Module “{id}” not found."),
            ("Accès au disque impossible : {error}", "Disk access failed: {error}"),
            ("{a} puis {b}", "{b} after {a}"),
        ]);
        assert_eq!(translate_in("La commande a été interrompue.", &table, 0), "The command was interrupted.");
        assert_eq!(translate_in("Le module « notes » est introuvable.", &table, 0), "Module “notes” not found.");
        // Une valeur qui est elle-même un message connu est traduite aussi.
        assert_eq!(
            translate_in("Accès au disque impossible : Le module « x » est introuvable.", &table, 0),
            "Disk access failed: Module “x” not found."
        );
        // L’ordre des valeurs peut changer d’une langue à l’autre.
        assert_eq!(translate_in("lire puis écrire", &table, 0), "écrire after lire");
        // Un texte inconnu reste en français.
        assert_eq!(translate_in("Texte inconnu.", &table, 0), "Texte inconnu.");
    }

    #[test]
    fn accolades_du_texte_et_langue_inconnue() {
        let table = table(&[("Objet attendu : {{}} ou {{ \"a\": {n} }}.", "Object expected: {{}} or {{ \"a\": {n} }}.")]);
        assert_eq!(
            translate_in("Objet attendu : {} ou { \"a\": 1 }.", &table, 0),
            "Object expected: {} or { \"a\": 1 }."
        );
        set_locale("xx");
        assert_eq!(locale(), "fr");
        assert_eq!(translate("La commande a été interrompue."), "La commande a été interrompue.");
    }

    #[test]
    fn un_resume_garde_en_francais_se_lit_dans_la_langue_choisie() {
        // Les journaux gardent leurs résumés en français ; ils sont traduits à la lecture, valeurs comprises.
        let english = &tables()["en"];
        assert_eq!(translate_in("exécution manuelle → outils/echo", english, 0), "manual run → outils/echo");
        assert_eq!(translate_in("étape 2/6 outils/echo : réussie", english, 0), "step 2/6 outils/echo: succeeded");
        assert_eq!(translate_in("rattrapage de 7 h 30 → outils/echo", english, 0), "catch-up of 7:30 → outils/echo");
        assert_eq!(
            translate_in("« Import » en échec à l’étape 3 : Accès au disque impossible : refusé", english, 0),
            "“Import” failed at step 3: Disk access failed: refusé"
        );
    }

    #[test]
    fn chaque_gabarit_de_reference_se_reconnait_lui_meme() {
        // Un gabarit dont les valeurs sont remplacées par « X » se reconnaît : aucun gabarit n’est illisible.
        for template in reference() {
            let parts = parse(&template);
            let sample: String = parts
                .iter()
                .map(|part| match part {
                    Part::Text(text) => text.clone(),
                    Part::Value(_) => "X".to_string(),
                })
                .collect();
            let mut found = Vec::new();
            let adjacent = parts.windows(2).any(|pair| matches!(pair, [Part::Value(_), Part::Value(_)]));
            assert!(adjacent || matches(&parts, &sample, &mut found), "gabarit non reconnu : {template}");
        }
    }
}
