//! Construire un module : recettes, relecture, maquettes, essais, librairies, droit de créer.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn studio::api::…>()` (`docs/domaines.md`).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Préférence du profil choisi (`user` ou `creator`), écrite par l’interface.
pub const PROFILE_SETTING: &str = "shell.profile";

pub use crate::skills::api::CHECK_CALLER as CALLER;

/// Dossier des librairies d’un module.
pub const DIR: &str = "vendor";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}

/// Une réponse d’exemple déclarée par une fonction.
pub struct Example<'a> {
    pub name: &'a str,
    pub input: &'a Value,
    pub output: &'a Value,
}

/// Erreur rendue à une fonction qui tente de joindre un service en mode exemple.
pub fn blocked(client: &str) -> AppError {
    AppError::new(format!(
        "Données d’exemple : aucune requête ne part vers le service « {client} ». Une fonction de connecteur déclare \
         ce service dans `uses.clients` et rend alors ses `examples` à la place."
    ))
}

/// Le droit de créer des modules.
pub trait Creation: Send + Sync {
    /// Refuse si la personne n’a pas le droit de créer.
    fn require<'a>(&'a self, state: &'a Arc<AppState>) -> BoxFuture<'a, AppResult<()>>;
    /// Ce qu’on dit à l’agent quand la création est bloquée ; `None` sinon.
    fn blocked_notice(&self, state: &AppState) -> Option<String>;
    /// Une commande des marketplaces est passée : le droit suit, en arrière-plan.
    fn marketplaces_changed(&self, state: &Arc<AppState>, command: &str, args: &Value);
}

/// Essayer les fonctions d’un module : données d’exemple et tests.
pub trait Trials: Send + Sync {
    /// Le module est réglé en mode « données d’exemple ».
    fn examples_on(&self, state: &AppState, module: &str) -> bool;
    /// Répond à l’appel par un exemple, et le note au journal.
    fn answer_from_examples(&self, state: &AppState, reference: &str, examples: &[Example<'_>], input: &Value, caller: &str) -> AppResult<Value>;
    /// Lance un test sans accord ni cible : un test d’écriture est passé.
    fn run_test<'a>(&'a self, state: &'a Arc<AppState>, reference: &'a str, test: &'a str) -> BoxFuture<'a, AppResult<Value>>;
}

/// Compiler le code d’un module avec ses librairies.
pub trait Code: Send + Sync {
    /// TypeScript vers JavaScript. `depth` : dossiers entre le fichier et la racine du module.
    fn compile(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Result<String, Vec<Diagnostic>>;
    /// Les erreurs de `compile`, gardées par contenu.
    fn errors(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Vec<Diagnostic>;
    /// Nom importé → fichier d’entrée dans `DIR`.
    fn libraries(&self, module_dir: &Path) -> BTreeMap<String, String>;
    /// Fichiers de `DIR` qui ne correspondent plus à ce qui a été installé.
    fn altered_libraries(&self, module_dir: &Path) -> Vec<String>;
}

/// Les maquettes montrées à l’utilisateur et son avis.
pub trait Mockups: Send + Sync {
    /// Le titre de la maquette que cette image montre.
    fn title_of_image(&self, state: &AppState, image: &Path) -> AppResult<Option<String>>;
    /// L’utilisateur a accepté ou refusé cette image.
    fn judged_by_image(&self, state: &AppState, image: &Path, accepted: bool) -> AppResult<()>;
    /// La conversation part avec ses maquettes. L’appelant ne tient pas le verrou de la base.
    fn forget(&self, state: &AppState, conversation: &str) -> AppResult<()>;
}

/// Les sources de modules branchées, pour le droit de créer et le tableau du créateur. Le marketplace le tient.
pub trait PublishedSources: Send + Sync {
    /// Adresses des sources : (nom, adresse git).
    fn addresses(&self, state: &AppState) -> AppResult<Vec<(String, String)>>;
    /// Fichiers du module qui diffèrent de la source `url` au commit `commit` ; `None` : contenu illisible.
    fn changed_files_since(&self, state: &AppState, space: &Space, module: &str, url: &str, commit: &str) -> Option<Vec<String>>;
}

/// Qui a confié le travail d’une conversation. Les agents le tiennent.
pub trait Handover: Send + Sync {
    /// La conversation de celui qui a confié la page : c’est là que l’utilisateur juge sa maquette. `None` : personne.
    fn handed_by(&self, state: &AppState, conversation: &str) -> Option<String>;
}
