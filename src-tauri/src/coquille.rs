//! La coquille d’Alfred, zone par zone (`docs/espace/coquille.json`) : la seule source des règles de placement.
//!
//! Pourquoi : les mêmes règles étaient écrites à la main dans les guides, les descriptions des outils et les messages
//! de `check`, et dérivaient dès que le socle changeait une zone (audit du 14 décembre 2026). Les guides en sont
//! maintenant générés (`scripts/gen-coquille.mjs`), `tests/coquille.test.ts` la confronte au socle installé, et ce
//! module la lit pour `place_page`, `layout_plan` et `check` : les usages du panneau, les sortes de place, les zones
//! et les éléments permis dans chacune.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

const SOURCE: &str = include_str!("../../docs/espace/coquille.json");

#[derive(Debug, Deserialize)]
pub struct Coquille {
    pub zones: Vec<Zone>,
    pub elements: Vec<Element>,
    pub panneau: Vec<PanelUse>,
    /// Sortes de place de `place_page` : vérifiées contre son schéma par `tests/coquille.test.ts`.
    #[allow(dead_code)]
    pub placements: Vec<String>,
    pub interdits: Interdits,
}

/// Ce qu’Alfred refuse dans une page, même si socle-ui le propose : les cartes et ce qui y ressemble (décision
/// d’Alexandre, 14 décembre 2026 : « aucune carte, nulle part »).
#[derive(Debug, Deserialize)]
pub struct Interdits {
    pub composants: Vec<Interdit>,
    pub options: Vec<OptionInterdite>,
    pub recettes: Vec<Interdit>,
}

#[derive(Debug, Deserialize)]
pub struct Interdit {
    pub nom: String,
    pub raison: String,
    #[serde(rename = "aLaPlace")]
    pub a_la_place: String,
}

#[derive(Debug, Deserialize)]
pub struct OptionInterdite {
    pub composant: String,
    pub option: String,
    pub raison: String,
    #[serde(rename = "aLaPlace")]
    pub a_la_place: String,
}

/// Composant de socle-ui refusé dans une page (`Card`, `StatusTiles`).
pub fn forbidden_component(name: &str) -> Option<&'static Interdit> {
    get().interdits.composants.iter().find(|item| item.nom == name)
}

/// Recette de socle-ui écartée (`Dashboard`, `TrackingBoard`).
pub fn forbidden_recipe(name: &str) -> Option<&'static Interdit> {
    get().interdits.recettes.iter().find(|item| item.nom.eq_ignore_ascii_case(name))
}

/// Une zone de la coquille : sa responsabilité et les éléments du catalogue qu’elle reçoit.
#[derive(Debug, Deserialize)]
pub struct Zone {
    pub id: String,
    pub nom: String,
    pub permis: Vec<String>,
    pub jamais: String,
}

/// Un élément du catalogue : le besoin auquel il répond, ce qu’on pose, sa zone et l’outil.
#[derive(Debug, Deserialize)]
pub struct Element {
    pub id: String,
    pub besoin: String,
    pub element: String,
    pub zone: String,
    pub outil: String,
}

/// Un usage du panneau de droite.
#[derive(Debug, Deserialize)]
pub struct PanelUse {
    pub role: String,
    pub quand: String,
    pub rend: String,
    pub affiche: String,
}

/// La coquille, lue une fois.
pub fn get() -> &'static Coquille {
    static COQUILLE: OnceLock<Coquille> = OnceLock::new();
    COQUILLE.get_or_init(|| serde_json::from_str(SOURCE).expect("docs/espace/coquille.json illisible"))
}

/// Usages du panneau de droite, dans l’ordre de la coquille (`detail` d’abord).
pub fn panel_roles() -> Vec<&'static str> {
    get().panneau.iter().map(|usage| usage.role.as_str()).collect()
}

pub fn panel_use(role: &str) -> Option<&'static PanelUse> {
    get().panneau.iter().find(|usage| usage.role == role)
}

pub fn zone(id: &str) -> Option<&'static Zone> {
    get().zones.iter().find(|zone| zone.id == id)
}

pub fn element(id: &str) -> Option<&'static Element> {
    get().elements.iter().find(|element| element.id == id)
}

/// Les zones d’un plan (`layout_plan --zones`), vérifiées : chaque zone existe, chaque élément est au catalogue et
/// permis dans sa zone. Rend la liste des erreurs, toutes à la fois, pour que l’agent corrige en un appel.
pub fn check_zones(zones: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    let mut errors = Vec::new();
    for (zone_id, elements) in zones {
        let Some(zone) = zone(zone_id) else {
            let known: Vec<&str> = get().zones.iter().map(|zone| zone.id.as_str()).collect();
            errors.push(format!("Zone « {zone_id} » inconnue. Zones de la coquille : {}.", known.join(", ")));
            continue;
        };
        for id in elements {
            match element(id) {
                None => errors.push(format!(
                    "« {id} » n’est pas au catalogue de la coquille (PLACEMENT.md, section 2, « Le catalogue »). Un besoin qui n’y est pas se demande à l’utilisateur."
                )),
                Some(element) if !zone.permis.iter().any(|allowed| allowed == id) => {
                    let home = self::zone(&element.zone).map_or(element.zone.as_str(), |zone| zone.nom.as_str());
                    errors.push(format!(
                        "« {id} » ({}) ne va pas dans la zone {} : sa place est {home}. {} reçoit : {}. Jamais : {}.",
                        element.besoin,
                        zone.nom,
                        zone.nom,
                        zone.permis.join(", "),
                        zone.jamais.to_lowercase()
                    ));
                }
                Some(_) => {}
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// Ce que chaque zone déclarée reçoit, en clair, pour la composition rendue par `layout_plan`.
pub fn describe_zones(zones: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    get()
        .zones
        .iter()
        .filter_map(|zone| {
            let elements = zones.get(&zone.id)?;
            if elements.is_empty() {
                return Some(format!("{} : vide.", zone.nom));
            }
            let parts: Vec<String> = elements
                .iter()
                .filter_map(|id| element(id))
                .map(|element| format!("{} (avec {})", element.element, element.outil))
                .collect();
            Some(format!("{} : {}.", zone.nom, parts.join(" ; ")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chaque_element_a_une_zone_qui_le_permet() {
        let coquille = get();
        for element in &coquille.elements {
            let zone = zone(&element.zone).unwrap_or_else(|| panic!("{} : zone « {} » inconnue", element.id, element.zone));
            assert!(zone.permis.contains(&element.id), "{} : sa zone {} ne le permet pas", element.id, zone.id);
        }
        for zone in &coquille.zones {
            for id in &zone.permis {
                assert!(element(id).is_some(), "zone {} : « {id} » n’est pas au catalogue", zone.id);
            }
        }
    }

    #[test]
    fn les_usages_du_panneau_sont_ceux_de_place_page() {
        // `PanelRole` (space.rs) et la coquille disent les mêmes usages, dans le même ordre.
        use crate::space::PanelRole;
        let variants = [PanelRole::Detail, PanelRole::Assistant, PanelRole::Tools, PanelRole::Preview, PanelRole::Activity];
        let names: Vec<String> = variants.iter().map(|role| serde_json::to_value(role).unwrap().as_str().unwrap().to_string()).collect();
        assert_eq!(names, panel_roles());
        for role in panel_roles() {
            assert!(serde_json::from_value::<PanelRole>(json!(role)).is_ok(), "`{role}` refusé par PanelRole");
            assert!(get().elements.iter().any(|element| element.zone == "panneau" && element.element.contains(&format!("`{role}`"))), "aucun élément du catalogue pour le panneau `{role}`");
        }
    }

    #[test]
    fn un_element_hors_de_sa_zone_est_refuse_avec_sa_place() {
        let ok = BTreeMap::from([("centre".to_string(), vec!["liste".to_string()]), ("bandeau".to_string(), vec!["actions-contenu".to_string()])]);
        assert!(check_zones(&ok).is_ok());
        let wrong = BTreeMap::from([("barre-du-haut".to_string(), vec!["actions-contenu".to_string(), "inventé".to_string()]), ("nulle-part".to_string(), vec![])]);
        let error = check_zones(&wrong).unwrap_err();
        assert!(error.contains("« actions-contenu »") && error.contains("sa place est Bandeau gris"), "{error}");
        assert!(error.contains("« inventé » n’est pas au catalogue"), "{error}");
        assert!(error.contains("Zone « nulle-part » inconnue"), "{error}");
        let described = describe_zones(&ok);
        assert!(described.iter().any(|line| line.starts_with("Contenu : `ListPage`")), "{described:?}");
    }
}
