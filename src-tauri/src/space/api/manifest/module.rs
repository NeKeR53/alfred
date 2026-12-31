//! `module.json` : ce qu’un module est, ce dont il dépend et ce qu’il demande à l’installation.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::space::{parse_version, ClientNeed, Origin, Publication};
use super::{AiNeed, CliDecl, EntityDecl, EventsDecl, FunctionDecl, IndexDecl, PageDecl, ScheduleDecl, SectionDecl, SkillLink, StateDecl, WebhookDecl};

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
