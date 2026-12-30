//! La vue calculée de l’espace, telle que l’interface et les agents la lisent.

use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Vue calculée pour l’interface
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub path: String,
    pub name: String,
    pub accent: Option<String>,
    pub sections: Vec<ResolvedSection>,
    pub settings_pages: Vec<ResolvedPage>,
    /// Vues de conversation des modules (`placement: { kind: "conversation" }`), ouvertes par l’agent.
    pub conversation_views: Vec<ResolvedPage>,
    pub modules: Vec<ModuleSummary>,
    pub functions: Vec<ResolvedFunction>,
    pub bindings: BTreeMap<String, String>,
    pub problems: Vec<Problem>,
    /// Réorganisation enregistrée par l’utilisateur, que l’interface modifie puis renvoie en entier.
    pub layout: Layout,
    /// Modules affichés avec leurs données d’exemple (réglage du poste, dans la base d’Alfred) ; rempli par la
    /// commande qui envoie la vue à l’interface.
    pub examples: Vec<String>,
    /// Modèles de pages des modules, que l’utilisateur ajoute comme pages ou comme onglets.
    pub templates: Vec<crate::menu::PageTemplate>,
    /// Sections déclarées : l’apparence d’une page et ses onglets par défaut.
    pub section_templates: Vec<crate::menu::SectionTemplate>,
    /// Sections créées par les modules installés (`menu.addSection`), dans l’ordre de création.
    pub created_sections: Vec<crate::menu_sections::CreatedSection>,
    /// Onglets qui se servent de chaque compte (`client/instance` → références).
    pub account_usage: BTreeMap<String, Vec<String>>,
    /// Services dont les comptes peuvent servir à chaque besoin d’un modèle (`module/besoin` → clients), le sien
    /// d’abord : le choix d’un compte propose aussi ceux d’un autre service du même type.
    pub compatible_clients: BTreeMap<String, Vec<String>>,
    /// Menu calculé qui n’est pas encore sur le disque (espace d’avant, modèles nouveaux) : `persist_menu` l’écrit.
    #[serde(skip)]
    pub pending_menu: Option<crate::menu::PendingMenu>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSection {
    pub id: String,
    pub module: String,
    pub label: String,
    /// Nom d’icône Lucide, ou chemin d’une image du module (`icons/jira.svg`).
    pub icon: Option<String>,
    /// Adresse `data:` de l’icône quand c’est une image du module lisible ; `None` sinon (l’interface retombe
    /// alors sur l’icône Lucide, ou sur l’icône par défaut).
    pub icon_url: Option<String>,
    pub color: Option<String>,
    pub hidden: bool,
    pub pages: Vec<ResolvedPage>,
    /// Besoin client dont la section suit les instances (`perInstance` du module).
    pub per_instance: Option<String>,
    /// Affichage des comptes : une copie de la section par compte, ou un onglet par compte dans cette section.
    pub instances_as: InstancesAs,
    /// Instance que montre cette copie de la section ; son identifiant est alors `module/section@instance`.
    pub instance: Option<String>,
    /// Section déclarée dont celle-ci est la copie pour une instance.
    pub instance_of: Option<String>,
    /// Section par instance qui n’a encore aucune instance à montrer : ce qu’il faut faire.
    pub waiting: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPage {
    /// `module/page`.
    pub reference: String,
    pub module: String,
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub description: String,
    pub hidden: bool,
    pub read_only: bool,
    /// Le fichier de la page n’existe pas encore : l’agent est en train de l’écrire.
    pub missing: bool,
    pub errors: Vec<Diagnostic>,
    pub uses: Uses,
    /// Panneau de droite déclaré pour cette page.
    pub panel: Option<Box<ResolvedPage>>,
    /// Page placée en panneau : son usage. Seul le détail attend une sélection pour s’afficher.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_role: Option<PanelRole>,
    /// Instance du client que montre cette page, dans une section par instance ; sa référence est alors
    /// `module/page@instance`.
    pub instance: Option<String>,
    /// Besoin client dont la page suit les instances : le sien (`perInstance` de la page), sinon celui de sa section.
    pub per_instance: Option<String>,
    /// Modèle dont la page est la copie (`module/page`) ; sa référence est la sienne, ou porte un suffixe.
    pub template: String,
    /// Compte choisi pour chaque besoin (`jira` → `acme`).
    pub accounts: BTreeMap<String, String>,
    /// La page attend un compte : ce qu’il faut faire, montré à la place de la page.
    pub waiting: Option<String>,
    /// Page agent : sa déclaration ; la coquille la rend elle-même.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent_pages::AgentPageDecl>,
}

/// Page qui est pour chaque compte d’un client : ce que la fiche d’un compte propose d’ajouter.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountPage {
    /// `module/page` ; la page d’un compte est `module/page@instance`.
    pub reference: String,
    pub module: String,
    pub title: String,
    /// Nom de la section où elle se range.
    pub section: String,
    /// Besoin client qu’elle suit.
    pub need: String,
    /// Client de l’espace qui répond à ce besoin ; `None` s’il n’y en a pas encore.
    pub client: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub read_only: bool,
    pub origin: Option<Origin>,
    pub published: Vec<Publication>,
    /// Masqué par l’utilisateur (ou installé comme dépendance) : ses sections et ses pages quittent le menu.
    pub hidden: bool,
    pub requires: Vec<Requirement>,
    /// Modules de l’espace qui dépendent de celui-ci.
    pub required_by: Vec<String>,
    pub pages: usize,
    pub functions: usize,
    pub clients: Vec<ClientNeed>,
    /// Skills dont le module dépend (`skill`, puis `skills`) : sans eux, ses pages ne s’affichent pas.
    pub skills: Vec<String>,
    pub webhooks: Vec<WebhookDecl>,
    pub schedules: Vec<ScheduleDecl>,
    pub setup: Option<SetupDecl>,
    /// Tables partagées en équipe (`sync.tables`).
    pub sync: Vec<String>,
    /// Agent des pages imposé par le module (`agent` de `module.json`) ; absent : rien d’imposé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::module_agent::ModuleAgent>,
    /// Ce que le module envoie dans la mémoire ; absent : rien, et pas de réglage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryDecl>,
    /// Empreinte du code du module (chemins, tailles, dates de ses fichiers) : ses pages ne se rechargent que
    /// quand elle change, pas quand le menu ou un autre module change.
    pub code: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedFunction {
    /// `module/fonction`.
    pub reference: String,
    pub module: String,
    pub id: String,
    pub description: String,
    pub input: Value,
    pub output: Value,
    pub tool: bool,
    pub missing: bool,
    pub errors: Vec<Diagnostic>,
    pub uses: Uses,
    pub runtime: Runtime,
    pub effect: Option<Effect>,
    /// Écriture qui ne fait qu’un brouillon chez le service (`FunctionDecl::makes_draft`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    pub tests: Vec<FunctionTest>,
    /// Nombre de réponses d’exemple déclarées.
    pub examples: usize,
    /// Script gardé par l’agent (`kept_scripts.rs`) : `toValidate` ou `accepted`. Rempli pour l’interface.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// Skill qui apporte la fonction (`alfred.skill.json`, `skill_modules`) ; absent, elle vient du `module.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub module: String,
    pub message: String,
}
