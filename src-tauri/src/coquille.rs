//! Les règles de placement de la coquille vivent dans le contrat de l’espace (`space/api/coquille.rs`).

pub use crate::space::api::coquille::*;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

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
