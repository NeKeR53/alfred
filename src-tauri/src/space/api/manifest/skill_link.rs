//! Ce qu’un skill ajoute à un module, en mémoire.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};


use serde_json::Value;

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
