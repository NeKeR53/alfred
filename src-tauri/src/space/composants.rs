//! Fiches courtes des composants d’une page (`docs/espace/composants.json`, écrit par `scripts/gen-composants.mjs`
//! depuis les types de la version installée de socle-ui) : options, types, exemple. `alfred guide <Composant>` les
//! montre ; la spec complète reste dans `docs/alfred/socle/specs/`. `check` compare ce que la page écrit aux mêmes
//! types (`design_lint/shapes.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde::Deserialize;

const SOURCE: &str = include_str!("../../../docs/espace/composants.json");

#[derive(Deserialize)]
struct Source {
    composants: BTreeMap<String, String>,
    /// `@alfred/kit` : `Stack` et `Text` y ont d’autres options que ceux de socle-ui.
    kit: BTreeMap<String, String>,
}

static ALL: LazyLock<Source> = LazyLock::new(|| serde_json::from_str(SOURCE).expect("composants.json, généré"));

fn names() -> BTreeSet<&'static str> {
    ALL.composants.keys().chain(ALL.kit.keys()).map(String::as_str).collect()
}

/// La fiche d’un composant. Une page prend `Stack`, `Row` et `Text` dans `@alfred/kit`.
fn card(name: &str) -> Option<&'static str> {
    ALL.kit.get(name).or_else(|| ALL.composants.get(name)).map(String::as_str)
}

/// Fiches à écrire dans l’espace : le nom du fichier et son texte.
pub fn files() -> Vec<(String, String)> {
    names().into_iter().filter_map(|name| Some((format!("{name}.md"), format!("{}\n", card(name)?)))).collect()
}

/// Fiches des composants nommés dans la demande, si elle ne contient que des noms de composants.
pub fn cards(query: &str) -> Option<String> {
    let words = query.split(|c: char| c.is_whitespace() || c == ',').filter(|word| !word.is_empty());
    let found: Vec<&str> = words.map(card).collect::<Option<_>>()?;
    (!found.is_empty()).then(|| found.join("\n\n---\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_composant_d_une_page_a_sa_fiche_courte() {
        for name in ["ListPage", "Page", "PageSection", "PageGrid", "Drawer", "DetailPage", "FormPage", "Badge", "useOpenForm", "Stack"] {
            let card = cards(name).unwrap_or_else(|| panic!("{name} sans fiche"));
            assert!(card.starts_with(&format!("# {name}\n")), "{card}");
            assert!(card.len() < 9_000, "{name} : {} octets, la fiche doit tenir dans une lecture courte", card.len());
        }
        assert!(cards("ListPage Drawer").unwrap().contains("\n\n---\n\n# Drawer"));
        assert!(cards("page").is_none(), "« page » est une marche, pas le composant");
        assert!(cards("ListPage inventé").is_none());
    }
}
