//! L’action préparée d’une question : ce qu’Alfred lance à l’accord.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value};






/// Une action prête à partir.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    /// Programme et arguments, sans shell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
    /// Script gardé, « <agent>/scripts/<nom>.ts ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub input: Value,
    /// Le script tel qu’il était à la proposition : c’est lui que l’accord lance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Les actions préparées d’une question, par réponse, et l’agent qui les a préparées.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// La conversation où elle a été posée : ses droits, tant que sa session est ouverte.
    pub conversation: String,
    pub agent: String,
    pub runs: BTreeMap<String, Prepared>,
}
