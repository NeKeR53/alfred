//! Ce qu’un module demande à l’extérieur : modèles d’IA et outils en ligne de commande.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;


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

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountDecl {
    /// Besoin du module (`clients[].id`) dont l’outil reçoit un compte.
    pub client: String,
    /// Variables d’environnement de l’outil, et leur modèle.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileDecl>,
}

/// Fichier d’options JSON passé à l’outil : `[arg, chemin]` s’ajoute à la fin de ses arguments.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FileDecl {
    pub arg: String,
    pub name: String,
    pub content: Value,
}
