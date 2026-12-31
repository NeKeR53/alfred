//! Les sections et les pages d’un module.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Uses};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SectionDecl {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Besoin client du module (`jira`, ou `dépendance/besoin`) : la section est répétée pour chaque instance du
    /// client qui y répond, et ses pages appellent cette instance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_instance: Option<String>,
    /// Comment les comptes d’une section par instance s’affichent : une entrée de menu par compte (par défaut), ou
    /// une seule entrée avec un onglet par compte (`"tabs"`).
    #[serde(skip_serializing_if = "InstancesAs::is_sections")]
    pub instances_as: InstancesAs,
    /// La section n’entre pas d’office au menu : elle s’ouvre par Ctrl+K, un lien ou la fiche du module, et
    /// l’utilisateur l’affiche s’il la veut. Ne vaut qu’à l’arrivée de la section dans l’espace (`effective_menu`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden_by_default: bool,
}

/// Affichage des comptes d’une section dont les pages sont pour chaque compte.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum InstancesAs {
    /// Une copie de la section par compte, chacune avec ses pages en onglets.
    #[default]
    Sections,
    /// Une seule section, avec un onglet par page de chaque compte.
    Tabs,
}

impl InstancesAs {
    fn is_sections(&self) -> bool {
        *self == InstancesAs::Sections
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Placement {
    /// Onglet d’une section ; `section` vaut `module/section`, ou `section` seul pour une section du même module.
    Tab { section: String },
    /// Panneau de droite d’une page (`module/page`), avec son usage (`role`, détail par défaut).
    Panel {
        page: String,
        #[serde(default, skip_serializing_if = "PanelRole::is_detail")]
        role: PanelRole,
    },
    /// Onglet des Réglages.
    Settings,
    /// Vue de conversation : un panneau que l’agent ouvre à droite d’une conversation Alfred (`alfred view open`),
    /// jamais placé dans le menu (`conversation_views.rs`).
    Conversation,
}

/// Usage du panneau de droite d’une page (guides/page.md, « Le panneau de droite »). Seul le détail attend une
/// sélection publiée par la page ; les autres usages s’affichent dès que la page est ouverte.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PanelRole {
    /// Les propriétés de l’élément choisi dans la page (`shell.publish`).
    #[default]
    Detail,
    /// Une conversation d’agent sur ce que la page montre.
    Assistant,
    /// Les outils ou réglages de l’objet affiché : inspecteur, calques, options d’affichage.
    Tools,
    /// L’aperçu de ce que la page produit ou édite : rendu, document, fichier lié.
    Preview,
    /// L’activité de ce que la page montre : historique, commentaires, journal.
    Activity,
}

impl PanelRole {
    pub fn is_detail(&self) -> bool {
        *self == PanelRole::Detail
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PageDecl {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub placement: Placement,
    #[serde(default, skip_serializing_if = "Uses::is_empty")]
    pub uses: Uses,
    /// Besoin client du module (`jira`, ou `dépendance/besoin`) dont la page montre un compte : sans compte, elle
    /// attend. L’utilisateur choisit ce compte pour chaque copie de la page (`layout.menu`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_instance: Option<String>,
    /// Page agent : rendue par la coquille, sans fichier TSX (`agent_pages.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentPageDecl>,
}

/// Dossier de travail : un dossier accordé au module (`folders`) et un sous-dossier facultatif.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentFolder {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Champ `agent` d’une page. Les valeurs fausses (harnais inconnu, mode inconnu) se lisent quand même : `check` et la
/// page les signalent, sans rendre tout le module illisible.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentPageDecl {
    pub instruction: String,
    /// Seules fonctions que l’agent peut appeler : un nom, ou `{ name, input }` (entrées imposées).
    pub functions: Vec<OfferedFunction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<AgentFolder>,
    /// Choix initial ; celui de l’utilisateur l’emporte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Autonomie initiale : `accord` (par défaut) ou `espace-de-travail`. L’autonomie totale reste un geste de
    /// l’utilisateur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<String>,
}

/// Fonction offerte à un agent lancé par une page : son nom, et les entrées que le modèle ne peut pas changer.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum OfferedFunction {
    Name(String),
    Fixed { name: String, input: serde_json::Map<String, Value> },
}

impl OfferedFunction {
    /// Nom tel qu’il est écrit.
    pub fn name(&self) -> &str {
        match self {
            OfferedFunction::Name(name) | OfferedFunction::Fixed { name, .. } => name,
        }
    }

    pub fn name_mut(&mut self) -> &mut String {
        match self {
            OfferedFunction::Name(name) | OfferedFunction::Fixed { name, .. } => name,
        }
    }

    /// `module/fonction`.
    pub fn reference(&self, module: &str) -> String {
        let name = self.name();
        if name.contains('/') { name.to_string() } else { format!("{module}/{name}") }
    }

    pub fn input(&self) -> Option<&Map<String, Value>> {
        match self {
            OfferedFunction::Name(_) => None,
            OfferedFunction::Fixed { input, .. } => Some(input),
        }
    }
}

/// Ce que la vérification d’une page agent lit de son module et d’elle.
pub struct PageCheck<'a> {
    pub module: &'a str,
    /// Fonctions que le module déclare.
    pub functions: Vec<&'a str>,
    /// La page est dans une section du menu.
    pub in_tab: bool,
    /// La page suit les comptes d’un service.
    pub per_instance: bool,
    pub agent: &'a AgentPageDecl,
}
