//! `alfred.json` : le nom, les comptes et le menu rangé par l’utilisateur.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Placement};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpaceManifest {
    pub name: String,
    /// Couleur d’accent choisie par l’utilisateur ; `None` garde celle d’Alfred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    pub layout: Layout,
    /// Client demandé par un module (`module/client`) → client déclaré dans l’espace.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, String>,
    /// Pages que l’utilisateur a ajoutées à chaque compte (`client/instance` → `module/page`), parmi celles qui sont
    /// pour ses comptes (`perInstance`). Un compte absent n’en a aucune. `None` : espace d’avant ce choix, où chaque
    /// compte montre toutes ses pages jusqu’à `migrate_account_pages`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_pages: Option<BTreeMap<String, Vec<String>>>,
    /// Sections du menu créées pendant l’usage par les modules (`menu.addSection`), dans l’ordre de création.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub created_sections: Vec<CreatedSection>,
    /// Skills de l’espace (`skills/<nom>/`) que les agents reçoivent dans leurs consignes. Un skill absent est inactif.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub active_skills: Vec<String>,
    /// Skills du poste (`~/.claude/skills/…`, dossiers lus par les harnais) actifs pour l’espace, par leur dossier
    /// absolu : activés sans être importés.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub active_local_skills: Vec<String>,
}

/// Clé d’un compte dans `account_pages`.
pub fn account_key(client: &str, instance: &str) -> String {
    format!("{client}/{instance}")
}

/// Réorganisation faite par l’utilisateur. Elle ne touche jamais aux modules, donc s’applique aussi à ceux qui
/// sont installés en lecture seule.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Layout {
    pub sections: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tabs: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<String>,
    /// Clés `module:<module>`, `section:<id>` et `page:<module>/<page>`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, Override>,
    /// Pages de l’utilisateur (entrées du menu), créées à partir des modèles des modules. `None` : espace d’avant,
    /// dont le menu est repris des règles d’alors à l’ouverture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu: Option<Vec<MenuPage>>,
    /// Modèles déjà proposés à l’utilisateur : un modèle nouveau est ajouté une fois au menu, un modèle retiré n’y
    /// revient pas.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub menu_templates: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Override {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CreatedSection {
    /// Module qui l’a créée ; elle part avec lui.
    pub module: String,
    /// Identifiant donné par le module (`atlas`), propre au module.
    pub id: String,
    pub title: String,
    /// Page du module ouverte par une entrée qui ne nomme pas la sienne (identifiant de page, `projet`).
    pub page: String,
}

/// Page de l’utilisateur : une entrée du menu, avec ses onglets.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MenuPage {
    /// `module/section`, ou `module/section@suffixe` pour une copie.
    pub id: String,
    /// Section déclarée qui donne son apparence par défaut (nom, icône, couleur).
    pub section: String,
    /// Nom choisi à la création ; un nom donné ensuite dans le menu (`layout.overrides`) passe devant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub tabs: Vec<MenuTab>,
}

/// Onglet d’une page de l’utilisateur : un modèle de page avec ses comptes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MenuTab {
    /// Référence de l’onglet : `module/page`, ou `module/page@suffixe`.
    pub id: String,
    /// Modèle : la page déclarée, `module/page`.
    pub page: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Compte choisi pour chaque besoin du modèle (`jira` → `acme`). Un besoin absent prend le compte par défaut.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, String>,
}
