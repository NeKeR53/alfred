//! Ce que la grande vue sait montrer (AP-124). Une seule réponse, donnée d’avance : la carte d’une notification la lit
//! pour proposer « Voir ici » ou non, la grande vue pour choisir son affichage. Un format absent n’a jamais d’aperçu raté.

// La carte des notifications et la visionneuse le liront ; d’ici là, seul son essai l’appelle.
#![cfg_attr(not(test), allow(dead_code))]

use serde::Serialize;

/// L’affichage d’un fichier dans la grande vue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
}

/// Comment la grande vue montre ce fichier ; `None` : elle ne le montre pas, « Voir ici » ne se propose pas. Le nom
/// suffit : rien ne se lit sur le disque, un partage réseau absent n’attend personne.
pub fn shown_as(path: &str) -> Option<Kind> {
    let path = path.trim();
    // Un texte à montrer n’est pas un chemin, même s’il finit par « .png ».
    if path.contains('\n') {
        return None;
    }
    let name = path.rsplit(['/', '\\']).next()?;
    let (_, extension) = name.rsplit_once('.')?;
    match extension.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" => Some(Kind::Image),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_alone_says_what_can_be_shown() {
        for path in ["/tmp/plan.png", r"C:\Photos\Été.JPG", " /tmp/a.b.webp ", "logo.svg"] {
            assert_eq!(shown_as(path), Some(Kind::Image), "{path}");
        }
        for path in ["/tmp/projet.dwg", "/tmp/sans-extension", "/tmp/dossier.png/lisez-moi", "", "Voici\nplan.png"] {
            assert_eq!(shown_as(path), None, "{path}");
        }
    }
}
