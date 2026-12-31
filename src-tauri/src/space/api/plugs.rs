//! Ce que l’espace demande aux autres domaines quand il lit ou écrit ses fichiers. Ces lectures n’ont pas d’état sous la
//! main (un `Space` se passe seul) : chaque domaine branche ici ce qu’il tient, au démarrage (`provide.rs`).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use crate::kernel::error::AppResult;
use crate::kernel::ports::Ports;
use crate::kernel::space::{ClientNeed, Origin, Publication, Space};
use crate::kernel::state::AppState;
use crate::space::api::{CliDecl, Diagnostic, ModuleAgent, ModuleManifest, PageCheck, Runtime};

static PLUGS: LazyLock<Ports> = LazyLock::new(Ports::default);

/// Où les domaines branchent ce qu’ils tiennent : le premier branchement ou le dernier, même effet au démarrage.
pub fn plugs() -> &'static Ports {
    &PLUGS
}

/// Ce qu’un domaine a branché. Rien : une faute d’assemblage.
pub fn held<T: ?Sized + Send + Sync + 'static>() -> Arc<T> {
    plug_for_tests();
    PLUGS.get::<T>()
}

/// Un service de l’espace, tel que le menu le lit.
#[derive(Debug, Clone, Default)]
pub struct SpaceService {
    pub id: String,
    pub label: String,
    /// Les comptes du service, le compte par défaut d’abord.
    pub accounts: Vec<SpaceAccount>,
}

#[derive(Debug, Clone, Default)]
pub struct SpaceAccount {
    pub id: String,
    /// Nom affiché.
    pub label: String,
}

/// Les services qui répondent aux besoins des modules.
pub trait ModuleServices: Send + Sync {
    /// Le service qui répond au besoin `need` du module.
    fn find(&self, space: &Space, module: &str, need: &str) -> AppResult<SpaceService>;
    /// Le service `id` ; `None` s’il n’existe pas, une erreur si son fichier est illisible.
    fn get(&self, space: &Space, id: &str) -> AppResult<Option<SpaceService>>;
    /// Les services dont un compte peut servir au besoin, le sien d’abord.
    fn compatible(&self, space: &Space, module: &str, need: &str) -> Vec<SpaceService>;
}

/// Ce que les agents disent de ce qu’un module déclare pour eux.
pub trait AgentDeclarations: Send + Sync {
    /// Ce qui ne va pas dans la déclaration d’une page agent. `exists` : la fonction d’un autre module existe.
    fn page_problems(&self, page: &PageCheck<'_>, exists: &dyn Fn(&str, &str) -> bool) -> Vec<String>;
    /// Ce que `check` dit de `agent` dans `module.json`.
    fn agent_problems(&self, agent: &ModuleAgent) -> Vec<String>;
}

/// Compiler le code d’un module avec ses librairies.
pub trait ModuleCode: Send + Sync {
    /// Les erreurs de compilation. `depth` : dossiers entre le fichier et la racine du module.
    fn errors(&self, source: &str, file_name: &str, depth: usize, libraries: &BTreeMap<String, String>) -> Vec<Diagnostic>;
    /// Nom importé → fichier d’entrée.
    fn libraries(&self, module_dir: &Path) -> BTreeMap<String, String>;
}

/// Les modèles d’IA qu’un module demande.
pub trait ModuleModels: Send + Sync {
    /// Les champs d’IA de `module.json` qui ne vont pas.
    fn manifest_problems(&self, manifest: &ModuleManifest) -> Vec<String>;
}

/// Les interpréteurs des scripts, et ce qu’un module déclare pour ses programmes.
pub trait ModulePrograms: Send + Sync {
    /// Ce que `check` dit d’un interpréteur absent.
    fn missing(&self, runtime: Runtime) -> Option<String>;
    /// Ce que `check` dit de `python` dans `module.json`.
    fn python_problems(&self, requirements: &[String], version: Option<&str>, unknown: &[String]) -> Vec<String>;
    /// Ce que `check` dit d’un programme de `cli` déclaré par `owner`.
    fn cli_problems(&self, owner: &str, name: &str, decl: &CliDecl, needs: &[ClientNeed]) -> Vec<String>;
}

/// Un index qui ne suit plus sa déclaration.
pub struct BrokenIndex {
    pub file: String,
    pub message: String,
}

/// Les index tenus sur les tables d’un module.
pub trait ModuleIndexes: Send + Sync {
    /// Recherche, recherche par le sens et historique suivent la structure des tables.
    fn sync(&self, space: &Space, module: &str) -> Vec<BrokenIndex>;
    fn forget(&self, space: &Space, module: &str) -> AppResult<()>;
}

/// Ce que les skills ajoutent aux modules.
pub trait ModuleAdditions: Send + Sync {
    /// Ajoute au manifeste, en mémoire, ce que son skill apporte.
    fn merge(&self, root: &Path, manifest: &mut ModuleManifest);
}

/// D’où vient chaque module de l’espace, et où il a été publié.
pub trait InstalledFrom: Send + Sync {
    /// Oublie les fichiers gardés en mémoire.
    fn forget(&self);
    /// Origine et publications tenues pour ce module.
    fn entry(&self, root: &Path, module: &str) -> Option<(Option<Origin>, Vec<Publication>)>;
    fn record(&self, root: &Path, module: &str, origin: Option<&Origin>, published: &[Publication]) -> AppResult<()>;
    /// Reprend les informations qu’un ancien `module.json` portait encore.
    fn migrate_module(&self, root: &Path, module: &str) -> AppResult<bool>;
}

/// Ce qui suit les pages et les modules que l’utilisateur déplace.
pub trait PageFollowers: Send + Sync {
    /// Les conversations d’une page renommée ou déplacée la suivent.
    fn carry_page_conversations(&self, state: &AppState, space: &Space, rename: &dyn Fn(&str) -> Option<String>) -> AppResult<()>;
    /// Le module `source` a fusionné dans `target` : ses pages agent et ses périmètres suivent. Prend la base d’Alfred.
    fn module_merged(&self, state: &AppState, space: &Space, source: &str, target: &str) -> AppResult<()>;
}

/// Ce qui suit les tâches planifiées que l’utilisateur déplace.
pub trait ScheduleFollowers: Send + Sync {
    /// Des tâches planifiées ont changé de nom (ancien, nouveau) : leur état suit. Prend la base d’Alfred.
    fn schedules_renamed(&self, state: &AppState, space: &Space, renames: &[(String, String)]) -> AppResult<()>;
}

#[cfg(not(test))]
fn plug_for_tests() {}

#[cfg(test)]
use for_tests::plug_for_tests;

/// Les essais lisent un espace sans démarrer Alfred : les domaines se branchent à la première lecture.
#[cfg(test)]
mod for_tests {
    pub(super) fn plug_for_tests() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let ports = crate::kernel::ports::Ports::default();
            crate::accounts::provide::register(&ports);
            crate::agents::provide::register(&ports);
            crate::ai::provide::register(&ports);
            crate::functions::provide::register(&ports);
            crate::marketplace::provide::register(&ports);
            crate::skills::provide::register(&ports);
            crate::studio::provide::register(&ports);
        });
    }
}
