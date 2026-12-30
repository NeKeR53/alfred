//! Ce que les autres modules peuvent citer sans prendre tout l’espace avec eux : son dossier et ses chemins, les noms
//! de ses fichiers, la règle des identifiants, l’ouverture de sa base. Rien ici ne cite le reste du cœur (`layering.rs`).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};

pub const SPACE_FILE: &str = "alfred.json";

pub const MODULE_FILE: &str = "module.json";

pub const MODULES_DIR: &str = "modules";

pub const CLIENTS_DIR: &str = "clients";

pub use crate::kernel::layout::LOCAL_DIR;

pub(crate) fn clients_dir(space: &Space) -> PathBuf {
    space.root.join(CLIENTS_DIR)
}

/// Le fichier d’un service de l’espace.
pub(crate) fn client_path(space: &Space, id: &str) -> PathBuf {
    clients_dir(space).join(format!("{id}.json"))
}

/// Sous le dossier local de l’espace : les fichiers déposés dans les modules.
pub const FILES_DIR: &str = "files";

mod database;
pub use database::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Origin {
    pub marketplace: String,
    pub version: String,
    pub commit: String,
    /// Détaché : devenu un module local modifiable, qui ne reçoit plus les mises à jour.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    /// Figé : les mises à jour sont signalées mais jamais proposées dans « Tout mettre à jour ».
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Modifié sur place, avec l’accord de l’utilisateur : le module reste lié à son marketplace et modifiable. Une
    /// mise à jour demande alors de remplacer ses changements (ou de garder sa version) ; elle remet ce drapeau à
    /// faux, comme une publication de ses changements sur le marketplace d’origine.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
    /// Empreinte du contenu installé (`module_lock::fingerprint`) : le dossier en diffère, le module est modifié sur
    /// place.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fingerprint: String,
}

/// Dernière publication d’un module développé ici sur un marketplace.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Publication {
    /// Adresse git du marketplace.
    pub marketplace: String,
    pub version: String,
    /// Commit du marketplace qui a reçu cette version.
    pub commit: String,
    /// Empreinte du contenu publié : le dossier en diffère, le module a changé depuis sa publication.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fingerprint: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientNeed {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Type d’authentification attendu : `bearer`, `apiKey`, `basic`, `oauth2`, `clientCredentials`, `none`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    /// Aide du parcours de configuration : où trouver la clé, quel compte utiliser.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// Le module fonctionne sans ce service : le parcours permet de passer l’étape.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// Modèle du service, de la forme de `clients/<id>.json` sans secret ni instance : le parcours de
    /// configuration le crée tel quel, l’utilisateur n’ajoute que son compte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<Value>,
    /// Durée (en secondes) pendant laquelle les lectures réussies de ce service sont gardées, par défaut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache: Option<u64>,
}

// ---------------------------------------------------------------------------------------------------------------
// Identifiants et chemins
// ---------------------------------------------------------------------------------------------------------------

/// Identifiant sûr pour un dossier et une URL : minuscules ASCII, chiffres et tirets.
/// Le cœur des trois `slug` (ici, `folders`, `automations`) : chaque caractère gardé passe par `keep`, chaque suite
/// d’autres caractères devient un seul tiret, jamais en tête. Le tiret final, la longueur et le repli restent à chacun.
///
/// Les trois ne sont pas fusionnés : leurs noms sont enregistrés sur le disque (dossiers de modules, de l’espace,
/// automatisations) et ils diffèrent déjà. `slug` connaît plus d’accents (á, ã, í, ó, ú et les majuscules),
/// `folders::slug` ne garde que 40 caractères, ne connaît que À, Â, É, È en majuscules et vérifie `valid_id` ;
/// `automations::slug` met tout le texte en minuscules d’abord (« İ » devient « i » suivi d’un tiret) et garde 48
/// caractères. Les replis diffèrent aussi : « element », « dossier », « automatisation ».
pub(crate) fn dashed(characters: impl Iterator<Item = char>, keep: impl Fn(char) -> Option<char>) -> String {
    let mut slug = String::new();
    for character in characters {
        match keep(character) {
            Some(character) => slug.push(character),
            None if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            None => {}
        }
    }
    slug
}

pub fn slug(text: &str) -> String {
    let slug = dashed(text.chars(), |character| match character {
        'a'..='z' | '0'..='9' => Some(character),
        'A'..='Z' => Some(character.to_ascii_lowercase()),
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'À' | 'Â' | 'Ä' => Some('a'),
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => Some('e'),
        'î' | 'ï' | 'í' | 'Î' | 'Ï' => Some('i'),
        'ô' | 'ö' | 'ó' | 'Ô' | 'Ö' => Some('o'),
        'ù' | 'û' | 'ü' | 'ú' | 'Ù' | 'Û' | 'Ü' => Some('u'),
        'ç' | 'Ç' => Some('c'),
        _ => None,
    });
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "element".to_string()
    } else {
        slug
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !id.starts_with('-')
        && !windows_reserved(id)
}

/// Noms que Windows réserve à des périphériques (`con`, `nul`, `com1`…), avec ou sans extension : un dossier ou un
/// fichier de ce nom ne peut pas y être créé. Refusés partout, pour qu’un espace reste ouvrable sur tout poste.
pub fn windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ').to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit())
}

pub(crate) fn check_id(kind: &str, id: &str) -> AppResult<()> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(AppError::new(format!(
            "Identifiant de {kind} invalide : « {id} ». Utiliser des minuscules, des chiffres et des tirets."
        )))
    }
}

#[derive(Debug, Clone)]
pub struct Space {
    pub root: PathBuf,
}

impl Space {
    /// Sous ce nom, la base d’Alfred range ce qui appartient à cet espace.
    pub fn key(&self) -> String {
        self.root.to_string_lossy().to_string()
    }

    pub fn modules_dir(&self) -> PathBuf {
        self.root.join(MODULES_DIR)
    }

    pub fn module_dir(&self, module: &str) -> PathBuf {
        self.modules_dir().join(module)
    }

    pub fn local_dir(&self) -> PathBuf {
        self.root.join(LOCAL_DIR)
    }

    pub fn files_root(&self) -> PathBuf {
        self.local_dir().join(FILES_DIR)
    }

    pub fn page_file(&self, module: &str, page: &str) -> PathBuf {
        self.module_dir(module).join("pages").join(format!("{page}.tsx"))
    }

    pub fn module_ids(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.modules_dir()) else { return Vec::new() };
        let mut ids: Vec<String> = entries
            .flatten()
            .filter(|entry| entry.path().join(MODULE_FILE).is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|id| valid_id(id))
            .collect();
        ids.sort();
        ids
    }
}

/// « fonction » ou « module/fonction » du module lui-même : ce qu’un déclencheur d’un module peut lancer. `foreign` : le
/// refus d’une fonction d’un autre module.
pub fn local_function(module: &str, function: &str, foreign: &str) -> AppResult<String> {
    let local = match function.split_once('/') {
        Some((owner, local)) if owner == module => local,
        Some(_) => return Err(AppError::new(foreign)),
        None => function,
    };
    if !valid_id(local) {
        return Err(AppError::new(format!("Fonction invalide : « {function} ».")));
    }
    Ok(local.to_string())
}

/// Clé du réglage d’affichage d’un module dans `layout.overrides`.
pub fn module_key(module: &str) -> String {
    format!("module:{module}")
}

/// Version « majeur.mineur.correctif » ; les composantes absentes valent zéro.
pub fn parse_version(text: &str) -> Option<[u64; 3]> {
    let text = text.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = [0u64; 3];
    for (index, piece) in text.split('.').enumerate() {
        if index == 3 || piece.is_empty() || !piece.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        parts[index] = piece.parse().ok()?;
    }
    Some(parts)
}
