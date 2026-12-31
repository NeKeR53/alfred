//! Les données d’un module : entités, états, événements et index.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
