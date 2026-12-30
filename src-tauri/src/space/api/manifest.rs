//! Ce que les fichiers de l’espace déclarent : `alfred.json` et `module.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::accounts::api::AccountDecl;
use crate::kernel::space::{parse_version, ClientNeed, Origin, Publication};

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
pub struct ModuleManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// Modules dont celui-ci utilise les fonctions et les clients.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<Requirement>,
    /// Skill de l’espace sur lequel le module s’appuie (`skills/<nom>/`) : ses fonctions et ses besoins s’ajoutent au
    /// module à la lecture (`skill_modules`). Un module ne s’appuie que sur un skill.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Autres skills de l’espace que l’agent des pages du module peut suivre (`skills/<nom>/SKILL.md`), sans leurs
    /// fonctions. L’agent d’une page ne voit que `skill` et ces skills-là (`skill_modules::agent_skills`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    /// Outils en ligne de commande dont le module dépend, que ses pages appellent (`module_cli`). Ceux du skill du
    /// module s’y ajoutent à la lecture.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub cli: std::collections::BTreeMap<String, CliDecl>,
    /// Ce que le skill a ajouté en mémoire ; jamais écrit.
    #[serde(skip)]
    pub skill_link: Option<SkillLink>,
    /// Présent quand le module vient d’un marketplace. Tenu dans `alfred.lock.json` (`module_lock`), jamais écrit
    /// dans `module.json` ; lu dans `module.json` seulement pour l’ancien format, migré à la lecture.
    #[serde(skip_serializing)]
    pub origin: Option<Origin>,
    /// Publications d’un module développé dans cet espace de travail : une par marketplace, la dernière version
    /// envoyée. Comme `origin`, elles décrivent ce poste, vivent dans `alfred.lock.json` et ne partent jamais dans le
    /// marketplace.
    #[serde(skip_serializing)]
    pub published: Vec<Publication>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionDecl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageDecl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FunctionDecl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clients: Vec<ClientNeed>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub webhooks: Vec<WebhookDecl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schedules: Vec<ScheduleDecl>,
    /// Parcours de configuration proposé après l’installation (texte d’accueil).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<SetupDecl>,
    /// Index de recherche plein texte, tenus à jour par Alfred.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub search: Vec<IndexDecl>,
    /// Index de recherche par le sens (vecteurs calculés par un modèle local).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub semantic: Vec<IndexDecl>,
    /// Tables dont Alfred garde l’historique des modifications (qui, quand, avant et après).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<String>,
    /// Événements que le module publie, et ceux d’autres modules auxquels ses fonctions s’abonnent.
    #[serde(skip_serializing_if = "EventsDecl::is_empty")]
    pub events: EventsDecl,
    /// Tables partagées entre les membres d’une équipe par un dépôt git (`team_sync`).
    #[serde(skip_serializing_if = "SyncDecl::is_empty")]
    pub sync: SyncDecl,
    /// Paquets Python du module et version de Python : Alfred leur crée un environnement isolé (`python::env`).
    #[serde(skip_serializing_if = "PythonDecl::is_empty")]
    pub python: PythonDecl,
    /// Types d’entité du service (un ticket, un mail) : chaque objet est rangé une seule fois dans le magasin des
    /// états, sous sa clé d’entité (`states.rs`). Contrat entre modules, versionné.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<EntityDecl>,
    /// États nommés du module (« mes-tickets », « boite-de-reception ») : les pages s’y abonnent (`useAlfredState`),
    /// ses fonctions de lecture les alimentent. Contrat entre modules.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<StateDecl>,
    /// Capacités d’IA dont le module a besoin (transcription, OCR…) : la configuration du module les propose
    /// (`ai_providers`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ai: Vec<AiNeed>,
    /// `secret` : les données du module ne passent que par des modèles d’IA estampillés secrets (`ai_secret`), quel
    /// que soit le poste qui l’installe. Vide ou `public` : aucune contrainte.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub confidentiality: String,
    /// Le module sait envoyer des fichiers dans la mémoire de l’utilisateur (`memory.addFile`) : ses réglages montrent
    /// alors « Envoyer dans la mémoire », éteint tant que l’utilisateur ne l’active pas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryDecl>,
    /// Agent des pages imposé par le créateur : autorisation, harnais, modèle, effort (`module_agent`). Il passe
    /// devant le choix de l’utilisateur ; une autorisation plus large attend son accord.
    #[serde(skip_serializing_if = "ModuleAgent::is_empty")]
    pub agent: ModuleAgent,
}

/// Ce que le module envoie dans la mémoire (`memory` de `module.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryDecl {
    /// Ce qui est envoyé, en une phrase, montrée sous le réglage : « Le texte de chaque transcription. »
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
}

/// Une capacité d’IA dont un module a besoin (`ai` de `module.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AiNeed {
    /// `embeddings`, `transcription`, `speech`, `diarization`, `ocr`, `vision`, `llm`, `decisions`.
    pub capability: String,
    /// Le module ne fonctionne pas sans : sa configuration reste incomplète tant qu’elle n’est pas prête.
    pub required: bool,
    /// Nom montré dans la configuration ; défaut : celui de la capacité.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Pourquoi le module en a besoin.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// Modèle local conseillé, s’il y en a plusieurs (information).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_model: Option<String>,
    /// Service proposé par l’éditeur du module, utilisé en dernier recours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<AiDefault>,
    /// Modèle recommandé par l’éditeur (« je l’ai testé avec ») : il passe devant le réglage de l’utilisateur pour
    /// la fonctionnalité, mais l’utilisateur peut le remplacer pour ce module (`ai_providers::decide_for_module`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended: Option<AiRecommended>,
}

impl Default for AiNeed {
    fn default() -> Self {
        Self {
            capability: String::new(),
            required: true,
            label: String::new(),
            help: String::new(),
            local_model: None,
            default: None,
            recommended: None,
        }
    }
}

/// Modèle recommandé par l’éditeur d’un module : une API (`mode: "remote"`, adresse compatible OpenAI, modèle,
/// authentification comme `default`) ou le modèle de cet ordinateur (`mode: "local"`, niveau local conseillé).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AiRecommended {
    /// `remote` ou `local`.
    pub mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    /// Modèle de l’API ; en local, le niveau conseillé (facultatif).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// `none` (proxy sans clé, recommandé) ou `publisher-key` (clé dans `key`, lisible par tous).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub auth: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Service par défaut d’un module : adresse compatible OpenAI et modèle.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AiDefault {
    pub base_url: String,
    pub model: String,
    /// `none` (proxy sans clé, recommandé) ou `publisher-key` (clé dans `key`, lisible par tous).
    pub auth: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Type d’entité déclaré par le module qui détient le client : nom, champ identifiant, forme, version du contrat.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct EntityDecl {
    pub id: String,
    pub description: String,
    /// Champ identifiant de l’objet (`id`, `key`) ; par défaut `id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Schéma JSON d’un objet.
    pub schema: Value,
    /// Version du contrat : à monter quand la forme change de façon incompatible.
    pub version: u32,
    /// Besoin (`clients` du manifeste) dont le compte entre dans la portée ; omis : le seul besoin du module.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
}

impl EntityDecl {
    pub fn key_field(&self) -> &str {
        self.key.as_deref().filter(|key| !key.is_empty()).unwrap_or("id")
    }
}

/// État nommé : une valeur, ou une liste d’entités (`entity`) dont l’état garde seulement les identifiants.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct StateDecl {
    pub id: String,
    pub description: String,
    /// Schéma JSON de la valeur (pour une liste d’entités : la liste rendue, objets compris).
    pub schema: Value,
    /// Liste d’entités de ce type : l’état garde les identifiants, le magasin les objets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// Pour une liste d’entités rendue dans un objet par la fonction (`{ "issues": [...] }`) : le champ de la liste.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<String>,
    /// Besoin dont le compte entre dans la portée ; omis : le seul besoin du module.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// Paramètres de l’état (`jql` pour `jira/tickets-du-filtre`) : chaque jeu de valeurs est un état à part, et
    /// deux abonnés avec les mêmes paramètres normalisés partagent le même. Chacun est décrit (`description`,
    /// `example`) : c’est ainsi qu’un module consommateur sait quoi passer (`space_overview`, `states`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<StateParam>,
    /// Politique de rafraîchissement : le module fournisseur tient l’état à jour lui-même, dans le cœur (`states.rs`).
    /// Absente : l’état change seulement quand quelqu’un le lit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh: Option<RefreshDecl>,
    /// Âge maximal de la valeur, en secondes, choisi par le fournisseur selon le métier (des tickets changent peu, un
    /// job CI change vite). À l’abonnement, à l’ouverture et au retour sur une page, Alfred relit l’état seulement si
    /// sa valeur est plus vieille. Omis : `refresh.every`, sinon 10 minutes. L’utilisateur peut le changer dans
    /// la page Activité.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_age: Option<u64>,
    /// Version du contrat de l’état : à monter quand sa forme change. Une valeur gardée sur le disque d’une autre
    /// version est oubliée (et relue).
    #[serde(skip_serializing_if = "is_zero")]
    pub version: u32,
    /// `false` : la valeur n’est jamais gardée sur le disque (donnée sensible) ; elle vit le temps du lancement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persist: Option<bool>,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl StateDecl {
    /// Noms des paramètres, dans l’ordre déclaré.
    pub fn param_names(&self) -> Vec<&str> {
        self.params.iter().map(StateParam::id).collect()
    }
}

/// Paramètre d’un état : un nom seul (`"jql"`), ou décrit (`{ "id": "jql", "description": "…", "example": "…" }`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum StateParam {
    Name(String),
    Described(ParamDecl),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ParamDecl {
    pub id: String,
    /// Ce que le paramètre choisit, en mots de l’utilisateur (« Filtre JQL des tickets »).
    pub description: String,
    /// Une valeur d’exemple, montrée aux modules qui s’abonnent (`assignee = currentUser()`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
}

impl StateParam {
    pub fn id(&self) -> &str {
        match self {
            Self::Name(id) => id,
            Self::Described(param) => &param.id,
        }
    }

    pub fn description(&self) -> &str {
        match self {
            Self::Name(_) => "",
            Self::Described(param) => &param.description,
        }
    }
}

impl From<&str> for StateParam {
    fn from(id: &str) -> Self {
        Self::Name(id.to_string())
    }
}

/// Comment le fournisseur tient un état à jour.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RefreshDecl {
    /// Fonction de lecture du module qui rafraîchit l’état ; elle reçoit les paramètres (et `instance`).
    pub function: String,
    /// Période, en secondes (10 au moins).
    pub every: u64,
    /// Lecture incrémentale : la fonction reçoit aussi `current` (la valeur courante) et `since` (fin de la dernière
    /// lecture réussie, ms, ou `null`), et rend les changements à fusionner (`{ changed, removed }` ou une liste).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub incremental: bool,
    /// `subscribed` (par défaut) : tant qu’il y a un abonné ; `always` : toujours, dès que le module est là.
    #[serde(skip_serializing_if = "RefreshMode::is_default")]
    pub mode: RefreshMode,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RefreshMode {
    #[default]
    Subscribed,
    Always,
}

impl RefreshMode {
    fn is_default(&self) -> bool {
        *self == Self::Subscribed
    }
}

/// Dépendances Python d’un module : `requirements` (spécifications pip, « pandas>=2.2 ») et `version` facultative
/// (« 3.12 »). Validées par `python::env::problems`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PythonDecl {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Champs inconnus (une faute de frappe, « requirement ») : signalés par `check` au lieu d’être ignorés.
    #[serde(flatten, skip_serializing_if = "serde_json::Map::is_empty")]
    pub unknown: serde_json::Map<String, Value>,
}

impl PythonDecl {
    pub fn is_empty(&self) -> bool {
        self.requirements.is_empty() && self.version.is_none() && self.unknown.is_empty()
    }

    /// Le module a-t-il besoin de son propre environnement ?
    pub fn needs_env(&self) -> bool {
        !self.requirements.is_empty() || self.version.is_some()
    }
}

/// Partage des données du module en équipe : les tables dont chaque ligne va dans le dépôt de l’équipe.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncDecl {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<String>,
}

impl SyncDecl {
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct EventsDecl {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub publishes: Vec<EventDecl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subscribes: Vec<SubscriptionDecl>,
}

impl EventsDecl {
    pub fn is_empty(&self) -> bool {
        self.publishes.is_empty() && self.subscribes.is_empty()
    }
}

/// Événement publié par le module (« ticket-cree »), avec la forme de ce qu’il transmet.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct EventDecl {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Schéma JSON du contenu, pour les modules qui s’y abonnent.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub schema: Value,
}

/// Abonnement : la fonction du module appelée à chaque publication de l’événement.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SubscriptionDecl {
    /// « module/événement », ou « événement » pour un événement du module lui-même.
    pub event: String,
    /// Fonction du module, sans préfixe.
    pub function: String,
}

/// Index déclaré sur une table du module : Alfred le crée, le tient à jour à chaque écriture et le reconstruit
/// quand la déclaration ou la table change.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct IndexDecl {
    pub id: String,
    pub table: String,
    /// Colonne qui identifie la ligne, rendue avec chaque résultat (`id` par défaut).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Colonnes de texte indexées.
    pub columns: Vec<String>,
    /// Colonnes qui portent l’identifiant d’un fichier du module (ou une liste JSON d’identifiants) : le texte du
    /// fichier (OCR compris) compte avec la ligne (`file_text.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

impl IndexDecl {
    pub fn key(&self) -> &str {
        if self.key.is_empty() { "id" } else { &self.key }
    }
}

/// Ce que le module dit à l’utilisateur au début du parcours de configuration. Les étapes suivent l’ordre de
/// `clients`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupDecl {
    /// Texte d’accueil, en mots simples : ce que fait le module et ce qu’il faudra avoir sous la main.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub welcome: String,
}

impl ModuleManifest {
    pub fn read_only(&self) -> bool {
        self.origin.as_ref().is_some_and(|origin| !origin.detached && !origin.edited)
    }

    /// Importé d’un marketplace et toujours lié à lui (modifié sur place ou non).
    pub fn imported(&self) -> bool {
        self.origin.as_ref().is_some_and(|origin| !origin.detached)
    }

    /// Le module déclare-t-il dépendre de `module` ?
    pub fn requires_module(&self, module: &str) -> bool {
        self.requires.iter().any(|requirement| requirement.module == module)
    }
}

/// Refus d’écrire dans un module importé encore en lecture seule, et la façon d’obtenir l’accord.
pub fn imported_refusal(manifest: &ModuleManifest) -> String {
    let name = if manifest.name.is_empty() { &manifest.id } else { &manifest.name };
    format!(
        "Le module « {name} » est importé d’un marketplace et en lecture seule. Pour le modifier, demander d’abord l’accord de l’utilisateur avec `alfred edit_module --module {}` (lui le fait depuis Réglages › Modules, page du module, « Modifier sur place… »).",
        manifest.id
    )
}

/// Dépendance d’un module : il appelle les fonctions de `module` et se sert de ses clients sans demander d’accord,
/// et ne fonctionne pas sans lui.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Requirement {
    pub module: String,
    /// Version minimale, « majeur.mineur.correctif ».
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_version: Option<String>,
}

impl Requirement {
    /// La version `version` convient-elle ? Il faut au moins `min_version`, dans la même version majeure : une
    /// nouvelle majeure change ce dont le module dépend (fonctions, clients, tables), elle ne le remplace pas. Une
    /// version illisible ne convient qu’à une dépendance sans minimum.
    pub fn accepts(&self, version: &str) -> bool {
        match self.min_version.as_deref().map(str::trim).filter(|min| !min.is_empty()) {
            None => true,
            Some(min) => match (parse_version(version), parse_version(min)) {
                (Some(version), Some(min)) => version >= min && version[0] == min[0],
                _ => false,
            },
        }
    }

    pub fn describe(&self) -> String {
        match self.min_version.as_deref().map(str::trim).filter(|min| !min.is_empty()) {
            Some(min) => {
                let major = parse_version(min).map(|parts| parts[0].to_string()).unwrap_or_else(|| min.to_string());
                format!("« {} » v{min} ou plus (v{major}.x)", self.module)
            }
            None => format!("« {} »", self.module),
        }
    }
}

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

/// Ce dont une page ou une fonction déclare avoir besoin. L’accès n’est accordé que par l’utilisateur.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Uses {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clients: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<String>,
}

impl Uses {
    fn is_empty(&self) -> bool {
        self.clients.is_empty() && self.functions.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FunctionDecl {
    pub id: String,
    pub description: String,
    /// Schémas JSON de l’entrée et de la sortie.
    pub input: Value,
    pub output: Value,
    /// Proposée aux agents comme outil.
    pub tool: bool,
    #[serde(skip_serializing_if = "Uses::is_empty")]
    pub uses: Uses,
    /// Langage : TypeScript (par défaut, exécuté dans l’interface) ou un script (bash, pwsh, python) lancé par Rust.
    #[serde(skip_serializing_if = "Runtime::is_ts")]
    pub runtime: Runtime,
    /// Python seulement : la fonction tourne dans le noyau Python du module (`def main(input)` de son fichier, état
    /// gardé entre deux appels) au lieu d’un processus neuf par appel (stdin et stdout JSON).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub kernel: bool,
    /// Ce que fait la fonction chez le service : lire (`read`) ou modifier (`write`). Absent, elle compte comme
    /// une écriture : ses tests ne se lancent jamais d’office.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    /// Écriture qui ne fait que créer ou modifier un brouillon chez le service, sans rien envoyer (AP-31) : un agent dont
    /// la fiche permet `brouillon` la lance sans carte d’accord. Va avec `effect: write` (`makes_draft`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// État nommé du module que la sortie de cette lecture alimente (`states`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Type d’entité du module que la sortie (un objet, ou une liste d’objets) met à jour (`entities`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// Champ de l’entrée qui porte la sous-clé de l’état (`job` pour `jenkins/ci/<job>`), ou l’identifiant de
    /// l’entité lue seule : Alfred s’en sert pour ranger la sortie et pour relancer la lecture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    /// Écriture : les états du module qu’elle change (`["mes-tickets"]`) ; eux seuls se relisent après elle. `[]` :
    /// elle ne change aucun état. Omis (et sans `entity`) : tous les états suivis du module se relisent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touches: Option<Vec<String>>,
    /// Cas de test : une entrée d’exemple et ce que la sortie doit montrer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<FunctionTest>,
    /// Données d’exemple : des réponses rendues à la place du service quand le module est en mode « données
    /// d’exemple » (aucune requête ne part alors vers le service).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<FunctionExample>,
}

/// Réponse d’exemple d’une fonction de connecteur : pour une entrée, la sortie au format exact du service.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FunctionExample {
    /// Ce que montre l’exemple, en mots simples (« Trois tickets ouverts »).
    pub name: String,
    /// Entrée à laquelle l’exemple répond ; l’appel choisit l’exemple dont les champs fournis correspondent.
    pub input: Value,
    /// Sortie rendue, conforme au schéma `output` de la fonction.
    pub output: Value,
}

impl FunctionDecl {
    /// Fonction de connecteur : elle joint un service (`uses.clients`).
    pub fn is_connector(&self) -> bool {
        !self.uses.clients.is_empty()
    }

    /// Écriture déclarée « brouillon » (AP-31). Sans `effect: write`, la déclaration ne compte pas : `check` la signale,
    /// et l’écriture compte comme toute autre.
    pub fn makes_draft(&self) -> bool {
        self.draft && self.effect == Some(Effect::Write)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Effect {
    Read,
    Write,
}

/// Cas de test d’une fonction. Ceux d’une fonction de lecture se lancent d’office (bouton « Tout vérifier »,
/// outil `check`) ; ceux d’une écriture attendent l’accord de l’utilisateur, sur la cible qu’il choisit.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FunctionTest {
    /// Ce que vérifie le test, en mots simples ; identifie le test dans la fonction.
    pub name: String,
    pub input: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<TestTarget>,
    pub expect: Expect,
}

/// Cible d’un test d’écriture : l’utilisateur la saisit (un ticket de test…) et elle remplace `input[field]`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TestTarget {
    /// Chemin dans l’entrée (`issue`, `filter.project`).
    pub field: String,
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

/// Ce que la sortie doit montrer. Les chemins s’écrivent `issues.0.key` ; `""` désigne la sortie elle-même.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Expect {
    /// Conforme au schéma `output` de la fonction (vrai par défaut).
    pub schema: bool,
    /// Chemins présents et non nuls.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub has: Vec<String>,
    /// Chemins vers une liste, un texte ou un objet non vide.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub non_empty: Vec<String>,
    /// Valeurs attendues, chemin par chemin.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub equals: BTreeMap<String, Value>,
}

impl Default for Expect {
    fn default() -> Self {
        Expect { schema: true, has: Vec::new(), non_empty: Vec::new(), equals: BTreeMap::new() }
    }
}

impl FunctionDecl {
    /// Fichier de la fonction dans `functions/` : `<id>.ts`, `.sh`, `.ps1` ou `.py` selon son langage.
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.id, self.runtime.extension())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookDecl {
    pub id: String,
    pub description: String,
    pub function: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ScheduleDecl {
    pub id: String,
    pub description: String,
    pub function: String,
    /// Intervalle en minutes ; exclusif avec `at` et `every_seconds`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every_minutes: Option<u32>,
    /// Intervalle en secondes (au moins 5), pour un relevé rapproché ; exclusif avec `at` et `every_minutes`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every_seconds: Option<u32>,
    /// Heure locale « HH:MM », une fois par jour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub input: Value,
}

/// Langage d’une fonction. `ts` (par défaut) s’exécute dans l’interface, les autres sont des scripts.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    #[default]
    Ts,
    Bash,
    Pwsh,
    Python,
}

impl Runtime {
    pub fn extension(self) -> &'static str {
        match self {
            Runtime::Ts => "ts",
            Runtime::Bash => "sh",
            Runtime::Pwsh => "ps1",
            Runtime::Python => "py",
        }
    }

    /// Le code ne contient que des commentaires et des lignes vides : il réussit sans rien faire.
    pub fn does_nothing(self, code: &str) -> bool {
        let (line, blocks): (&str, &[(&str, &str)]) = match self {
            Runtime::Ts => ("//", &[("/*", "*/")]),
            Runtime::Bash => ("#", &[]),
            Runtime::Pwsh => ("#", &[("<#", "#>")]),
            // Un texte seul en tête d’un fichier Python est sa description.
            Runtime::Python => ("#", &[("\"\"\"", "\"\"\""), ("'''", "'''")]),
        };
        let mut rest = code.trim_start_matches('\u{feff}').trim_start();
        while !rest.is_empty() {
            rest = if let Some((open, close)) = blocks.iter().find(|(open, _)| rest.starts_with(open)) {
                rest[open.len()..].split_once(close).map_or("", |(_, after)| after)
            } else if rest.starts_with(line) {
                rest.split_once('\n').map_or("", |(_, after)| after)
            } else {
                return false;
            }
            .trim_start();
        }
        true
    }

    pub fn is_script(self) -> bool {
        self != Runtime::Ts
    }

    pub fn is_ts(&self) -> bool {
        *self == Runtime::Ts
    }

    /// Nom de l’interpréteur et façon de l’installer, pour le message d’un interpréteur introuvable.
    pub(crate) fn missing_message(self) -> String {
        match self {
            Runtime::Ts => String::new(),
            Runtime::Bash => if cfg!(windows) {
                "Interpréteur bash introuvable : installer Git for Windows (Git Bash). Le bash de WSL n’est pas utilisé."
            } else {
                "Interpréteur bash introuvable dans le PATH."
            }
            .to_string(),
            Runtime::Pwsh => if cfg!(windows) {
                "Interpréteur PowerShell introuvable (ni pwsh ni powershell.exe)."
            } else {
                "Interpréteur PowerShell introuvable : installer PowerShell 7 (`brew install --cask powershell`), qui fournit `pwsh`."
            }
            .to_string(),
            Runtime::Python => if cfg!(windows) {
                "Interpréteur Python introuvable : installer Python 3 depuis python.org (l’alias du Microsoft Store ne suffit pas)."
            } else {
                "Interpréteur Python introuvable : installer Python 3 (`python3`)."
            }
            .to_string(),
        }
    }
}

/// Un outil en ligne de commande déclaré par un module.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CliDecl {
    /// Nom du programme, cherché dans le PATH (`gws`). Par défaut, le nom de l’outil.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Version attendue : `>=0.4`, `^1.2`, `1.2.3` (au moins celle-ci).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Commande d’installation par système : `mac`, `windows`, `linux`. Alfred la montre, ne la lance jamais ; sous
    /// Windows, l’onboarding propose à la place `scoop install` (voir `scoop_package`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub install: BTreeMap<String, String>,
    /// Premiers arguments permis (`["gmail", "drive"]`). Vide : tous.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
    /// Comment l’outil reçoit un compte du module, quand l’appel en nomme un.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountDecl>,
}

impl CliDecl {
    pub fn program(&self, name: &str) -> String {
        if self.command.trim().is_empty() { name.to_string() } else { self.command.trim().to_string() }
    }
}

/// `agent` de `module.json`. Vide : rien d’imposé.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModuleAgent {
    /// `strict` (toujours demander), `workspace` (seulement son dossier) ou `ask` (demander hors de ses dossiers).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl ModuleAgent {
    pub fn is_empty(&self) -> bool {
        self.autonomy.is_none() && self.provider.is_none() && self.model.is_none() && self.effort.is_none()
    }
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

/// Ce que le skill apporte au module, gardé en mémoire avec le manifeste (jamais écrit).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkillLink {
    /// Dossier du skill : dossier courant de ses fonctions.
    pub dir: PathBuf,
    /// Fonction ajoutée → fichier de son script.
    pub files: BTreeMap<String, PathBuf>,
    /// Besoins ajoutés comme clients du module.
    pub clients: Vec<String>,
    /// L’environnement Python vient du skill.
    pub python: bool,
    /// Problèmes à signaler (`check`) : skill absent, fichier illisible, fonction refusée.
    pub problems: Vec<String>,
    /// Avertissements (`check`, sans bloquer) : script `kernel` qui ne se lance pas seul hors d’Alfred.
    pub warnings: Vec<String>,
    /// Fonctions décrites par le skill mais refusées → la raison (la même phrase que dans `problems`).
    pub refused: BTreeMap<String, String>,
    /// Le skill a un `alfred.skill.json` lisible.
    pub described: bool,
    /// Fonctions qu’Alfred a déduites des scripts du skill, sans description écrite : elles reçoivent `args` comme
    /// arguments de la ligne de commande et `stdin` comme entrée standard, comme on lance le script à la main.
    pub inferred: std::collections::BTreeSet<String>,
    /// Outils en ligne de commande ajoutés au module (`cli` de `alfred.skill.json`).
    pub cli: Vec<String>,
}

impl SkillLink {
    /// Une fonction du skill refusée : signalée par `check`, et gardée avec sa raison pour la vue Création.
    pub(crate) fn refuse(&mut self, id: &str, reason: String) {
        self.problems.push(reason.clone());
        self.refused.insert(id.to_string(), reason);
    }

    /// Fichier d’une fonction apportée par le skill.
    pub fn function_file(&self, function: &str) -> Option<PathBuf> {
        self.files.get(function).cloned()
    }

    /// Une fonction déduite d’un script : appelée avec ses arguments de ligne de commande.
    pub fn takes_args(&self, function: &str) -> bool {
        self.inferred.contains(function)
    }

    /// Dossier courant d’une fonction du skill ; `None` : celui du module.
    pub fn function_dir(&self, function: &str) -> Option<&Path> {
        self.files.contains_key(function).then_some(self.dir.as_path())
    }

    /// Les fonctions que le skill expose, pour la vue Création : reçues (`exposed`) et refusées (`refused`).
    pub fn functions(&self) -> Vec<Value> {
        if self.dir.as_os_str().is_empty() {
            return Vec::new();
        }
        let relative = |path: &Path| path.strip_prefix(&self.dir).unwrap_or(path).to_string_lossy().replace('\\', "/");
        let mut found: Vec<Value> = self
            .files
            .iter()
            .map(|(id, file)| {
                serde_json::json!({ "id": id, "file": relative(file), "state": "exposed", "inferred": self.inferred.contains(id) })
            })
            .collect();
        found.extend(self.refused.iter().map(|(id, reason)| serde_json::json!({ "id": id, "state": "refused", "reason": reason })));
        found
    }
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

impl ModuleManifest {
    /// Le manifeste tel qu’il s’écrit : sans ce qu’un skill y ajoute en mémoire.
    pub fn as_written(&self) -> std::borrow::Cow<'_, Self> {
        let Some(link) = &self.skill_link else { return std::borrow::Cow::Borrowed(self) };
        let mut written = self.clone();
        written.functions.retain(|function| !link.files.contains_key(&function.id));
        written.clients.retain(|client| !link.clients.contains(&client.id));
        written.cli.retain(|tool, _| !link.cli.contains(tool));
        if link.python {
            written.python = PythonDecl::default();
        }
        written.skill_link = None;
        std::borrow::Cow::Owned(written)
    }
}
