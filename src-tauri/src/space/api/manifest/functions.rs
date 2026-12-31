//! Les fonctions d’un module, leurs tests et ce qui les déclenche.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    pub(super) fn is_empty(&self) -> bool {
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
