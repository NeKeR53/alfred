//! Joindre un service : clients, connexions, coffre, accords, dossiers du poste.
//!
//! Le contrat du domaine : ce que les autres peuvent lui demander, et les données échangées. Il ne cite que le noyau et
//! d’autres contrats. Un appelant passe par `state.port::<dyn accounts::api::…>()` (`docs/domaines.md`).

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::error::{AppError, AppResult};
use crate::space::types::Space;
use crate::state::AppState;

mod cli;

pub use cli::{check_variable, problems, Account, AccountDecl, OptionsFile};
#[allow(unused_imports)] // le type du champ `AccountDecl::file`
pub use cli::FileDecl;

// ---------------------------------------------------------------------------------------------------------------
// Services et leurs comptes
// ---------------------------------------------------------------------------------------------------------------

/// Un service de l’espace (`clients/<id>.json`), vu d’un autre domaine : ni son authentification, ni le coffre.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Service {
    pub id: String,
    pub label: String,
    pub base_url: String,
    /// Les comptes du service, le compte par défaut d’abord.
    pub accounts: Vec<ServiceAccount>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServiceAccount {
    pub id: String,
    /// Nom affiché.
    pub label: String,
}

/// Connexion préparée : le service, et l’adresse à ouvrir dans le navigateur.
#[derive(Debug, Clone)]
pub struct SignIn {
    pub label: String,
    pub url: String,
}

/// Trouver les services d’un espace et s’en servir.
pub trait Services: Send + Sync {
    /// Le service qui répond au besoin `need` du module (sa liaison, sinon le service de même nom).
    fn find(&self, space: &Space, module: &str, need: &str) -> AppResult<Service>;
    /// Le service `id` ; `None` s’il n’existe pas, une erreur si son fichier est illisible.
    fn get(&self, space: &Space, id: &str) -> AppResult<Option<Service>>;
    /// Les services lisibles de l’espace.
    fn all(&self, space: &Space) -> Vec<Service>;
    /// Les services dont un compte peut servir au besoin, le sien d’abord.
    fn compatible(&self, space: &Space, module: &str, need: &str) -> Vec<Service>;
    /// Service et compte que viserait le besoin : le compte `wanted`, sinon celui par défaut ; `None` sans service.
    fn account_of(&self, space: &Space, module: &str, need: &str, wanted: Option<&str>) -> Option<(String, String)>;
    /// Le fichier du service existe.
    fn exists(&self, space: &Space, id: &str) -> bool;
    /// Libellés des comptes qui utilisent cette entrée du coffre.
    fn using_secret(&self, space: &Space, secret: &str) -> Vec<String>;
    /// Services et demandes des modules, comme les montrent les Réglages.
    fn overview(&self, state: &Arc<AppState>) -> AppResult<Value>;
    /// Comptes qu’un besoin offre au demandeur : `[{ id, label, default }]`.
    fn accounts_for(&self, state: &Arc<AppState>, subject: &Subject, need: &str) -> AppResult<Value>;
    /// Compte confié à un outil en ligne de commande : mêmes contrôles qu’une requête, puis son propre accord.
    fn lend<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        subject: &'a Subject,
        need: &'a str,
        instance: &'a str,
        tool: &'a str,
    ) -> BoxFuture<'a, AppResult<Account>>;
}

/// Mettre en place et retirer des services.
pub trait ServiceSetup: Send + Sync {
    /// Valide le service tel que son fichier le décrit ; rend sa description.
    fn validate(&self, state: &Arc<AppState>, id: &str) -> AppResult<Value>;
    /// Teste chaque compte du service.
    fn test_all<'a>(&'a self, state: &'a Arc<AppState>, id: &'a str) -> BoxFuture<'a, AppResult<Vec<Value>>>;
    /// Lit `path` du service, pour en montrer la forme.
    fn sample<'a>(&'a self, state: &'a Arc<AppState>, id: &'a str, path: &'a str) -> BoxFuture<'a, AppResult<Value>>;
    /// Prépare la connexion OAuth 2 du compte.
    fn sign_in<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        id: &'a str,
        instance: Option<&'a str>,
    ) -> BoxFuture<'a, AppResult<SignIn>>;
    /// L’entrée du coffre a changé de propriétaire : les comptes ne la nomment plus.
    fn release_secret(&self, state: &Arc<AppState>, secret: &str) -> AppResult<()>;
    /// Retire les services qu’aucun module n’utilise plus ; rend leurs noms.
    fn forget_unused(&self, state: &AppState, space: &Space) -> AppResult<Vec<String>>;
}

// ---------------------------------------------------------------------------------------------------------------
// Coffre
// ---------------------------------------------------------------------------------------------------------------

/// Lire et garder des secrets. Une valeur lue ne part ni vers l’interface, ni dans un journal, ni dans une erreur.
pub trait Secrets: Send + Sync {
    /// Champs secrets d’une entrée ; `None` si rien n’est enregistré.
    fn read(&self, id: &str) -> AppResult<Option<Value>>;
    fn write(&self, id: &str, value: &Value) -> AppResult<()>;
    fn delete(&self, id: &str) -> AppResult<()>;
    /// `read` hors des fils asynchrones.
    fn read_async<'a>(&'a self, id: &'a str) -> BoxFuture<'a, AppResult<Option<Value>>>;
    /// `write` hors des fils asynchrones.
    fn write_async<'a>(&'a self, id: &'a str, value: Value) -> BoxFuture<'a, AppResult<()>>;
    /// L’entrée `id` de l’inventaire, sans sa valeur.
    fn entry(&self, state: &AppState, id: &str) -> AppResult<Option<SecretEntry>>;
    /// Crée ou change une entrée (`vault.save`) ; rend son état, sans valeur.
    fn save<'a>(&'a self, state: &'a Arc<AppState>, args: &'a Value) -> BoxFuture<'a, AppResult<Value>>;
}

// ---------------------------------------------------------------------------------------------------------------
// Dossiers du poste
// ---------------------------------------------------------------------------------------------------------------

/// Trouver et accorder les dossiers du poste d’un module.
pub trait Folders: Send + Sync {
    fn list(&self, state: &AppState, module: &str) -> AppResult<Vec<Folder>>;
    fn get(&self, state: &AppState, module: &str, id: &str) -> AppResult<Folder>;
    /// Chemin réel d’un sous-dossier existant du dossier accordé.
    fn resolve_dir(&self, state: &AppState, module: &str, id: &str, sub: Option<&str>) -> AppResult<PathBuf>;
    fn grant(&self, state: &AppState, module: &str, path: &Path, label: Option<&str>, by: &str) -> AppResult<Folder>;
    /// Retire tous les dossiers d’un module désinstallé.
    fn forget_module(&self, state: &AppState, module: &str) -> AppResult<()>;
    /// Refuse un dossier réservé (racine d’un disque, dossier personnel, données d’Alfred) ; `agent` : pour un agent.
    fn check_grantable(&self, state: &AppState, canonical: &Path, agent: bool) -> AppResult<()>;
}

// ---------------------------------------------------------------------------------------------------------------
// Accords
// ---------------------------------------------------------------------------------------------------------------

/// Accords d’accès donnés par l’utilisateur.
pub trait Consents: Send + Sync {
    /// Vérifie l’accord ; sinon pose la question et attend la réponse.
    fn ensure<'a>(
        &'a self,
        state: &'a Arc<AppState>,
        subject: &'a Subject,
        resource: &'a str,
        label: &'a str,
    ) -> BoxFuture<'a, AppResult<()>>;
    fn forget_function(&self, state: &AppState, reference: &str) -> AppResult<()>;
    fn forget_module(&self, state: &AppState, module: &str) -> AppResult<()>;
}

// ---------------------------------------------------------------------------------------------------------------
// Coffre : données et aides
// ---------------------------------------------------------------------------------------------------------------

/// Nom de service sous lequel Alfred range ses secrets dans le trousseau.
pub const SERVICE: &str = "app.alfred.desktop";

pub const KIND_TOKEN: &str = "token";

pub const KIND_BASIC: &str = "basic";

pub const KIND_OAUTH2: &str = "oauth2";

pub const KIND_CLIENT_CREDENTIALS: &str = "clientCredentials";

/// Entrée du coffre telle que l’inventaire la connaît : aucun secret.
#[derive(Debug, Clone)]
pub struct SecretEntry {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub meta: Value,
    pub updated_at: String,
}

impl SecretEntry {
    pub fn meta_text(&self, name: &str) -> Option<&str> {
        self.meta.get(name)?.as_str().filter(|value| !value.is_empty())
    }
}

/// Le trousseau peut bloquer (le système demande parfois l’accord de l’utilisateur) : ses appels sortent des fils
/// asynchrones pour ne pas figer le reste d’Alfred pendant ce temps.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(AppError::new("Le coffre n’a pas répondu.")))
}

/// Champ texte non vide d’un secret.
pub fn field<'a>(secret: Option<&'a Value>, name: &str) -> Option<&'a str> {
    secret?.get(name)?.as_str().filter(|value| !value.is_empty())
}

// ---------------------------------------------------------------------------------------------------------------
// Masquer les valeurs secrètes
// ---------------------------------------------------------------------------------------------------------------

pub const MASK: &str = "[secret masqué]";

/// Retire d’un texte toute valeur secrète qui s’y trouverait. Les valeurs très courtes sont laissées : les
/// remplacer abîmerait le texte sans rien protéger.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_string();
    for secret in secrets.iter().filter(|secret| secret.len() >= 4) {
        for form in written_forms(secret) {
            if text.contains(form.as_str()) {
                text = text.replace(form.as_str(), MASK);
            }
        }
    }
    text
}

/// Écritures sous lesquelles un service renvoie couramment une valeur : telle quelle, encodée dans une adresse,
/// échappée dans du JSON, en base64. Les plus longues d’abord, pour qu’une forme n’en coupe pas une autre.
pub fn written_forms(secret: &str) -> Vec<String> {
    let engine = &base64::engine::general_purpose::STANDARD;
    let form = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect::<String>();
    let json = serde_json::to_string(secret).unwrap_or_default();
    let json = json.trim_matches('"').to_string();
    let mut forms = vec![
        secret.to_string(),
        form.replace('+', "%20"),
        form,
        json.replace('/', "\\/"),
        json,
        engine.encode(secret),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret),
    ];
    forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
    forms.dedup();
    forms
}

/// Morceaux d’une adresse secrète à masquer partout : l’adresse entière, ses valeurs de paramètres et ses longs
/// segments de chemin (un jeton s’y loge souvent : `…/private-<jeton>/basic.ics`).
pub fn url_secrets(url: &Url) -> Vec<String> {
    let mut secrets = vec![url.as_str().to_string()];
    let mut bare = url.clone();
    bare.set_query(None);
    secrets.push(bare.as_str().to_string());
    secrets.extend(url.query_pairs().map(|(_, value)| value.into_owned()).filter(|value| value.len() >= 4));
    secrets.extend(
        url.path_segments().into_iter().flatten().filter(|segment| segment.len() >= 12).map(str::to_string),
    );
    secrets
}

pub const PREFIX: &str = "alfred-secret-ref:v1:";

pub fn contains_reference(text: &str) -> bool {
    text.contains(PREFIX)
}

// ---------------------------------------------------------------------------------------------------------------
// Chemins confinés
// ---------------------------------------------------------------------------------------------------------------

/// Un dossier accordé à un module.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// Identifiant stable dans le module (`alpha-api`), celui que les appels nomment.
    pub id: String,
    /// Chemin absolu, tel que le poste l’écrit (sans le préfixe `\\?\` de Windows).
    pub path: String,
    /// Nom montré à l’utilisateur (le nom du dossier par défaut).
    pub label: String,
    pub granted_at: String,
    /// `user` (choisi dans le sélecteur) ou `agent` (`grant_access`).
    pub granted_by: String,
}

/// Retire le préfixe `\\?\` qu’ajoute `canonicalize` sous Windows : git, un éditeur ou `cmd.exe` ne le lisent pas.
pub fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        if rest.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Composants d’un chemin relatif donné par un module ; refuse tout ce qui sortirait du dossier.
pub fn components(relative: &str) -> AppResult<Vec<String>> {
    if relative.len() > 4096 || relative.contains('\0') {
        return Err(AppError::new("Chemin invalide."));
    }
    let normalized = relative.replace('\\', "/");
    if normalized.starts_with('/') || normalized.as_bytes().get(1) == Some(&b':') {
        return Err(AppError::new(format!(
            "Chemin invalide : « {relative} ». Donne un chemin relatif au dossier (« docs/index.md »)."
        )));
    }
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(AppError::new(format!("Chemin invalide : « {relative} » sort du dossier."))),
            // `:` désigne un lecteur ou un flux de données alternatif sous Windows.
            part if part.contains(':') => return Err(AppError::new(format!("Chemin invalide : « {relative} »."))),
            part => parts.push(part.to_string()),
        }
    }
    // Sous Windows, « fichier. » ou « fichier  » désignent « fichier » : on refuse ces noms ambigus partout.
    if parts.iter().any(|part| part.ends_with(['.', ' '])) {
        return Err(AppError::new(format!("Chemin invalide : « {relative} » (nom terminé par un point ou une espace).")));
    }
    Ok(parts)
}

/// Chemin réel de `relative` dans `root` (racine déjà résolue). Le chemin peut ne pas exister encore ; ce qui en
/// existe déjà, liens symboliques résolus, doit rester dans `root`.
pub fn resolve(root: &Path, relative: &str) -> AppResult<PathBuf> {
    let mut path = root.to_path_buf();
    for part in components(relative)? {
        path.push(part);
    }
    // Le plus long préfixe existant, liens résolus, doit rester dans le dossier.
    let mut existing = path.as_path();
    loop {
        if std::fs::symlink_metadata(existing).is_ok() {
            break;
        }
        match existing.parent() {
            Some(parent) => existing = parent,
            None => break,
        }
    }
    let real = existing.canonicalize().unwrap_or_else(|_| existing.to_path_buf());
    if !real.starts_with(root) {
        return Err(AppError::new(format!("Chemin invalide : « {relative} » mène hors du dossier.")));
    }
    Ok(path)
}

// ---------------------------------------------------------------------------------------------------------------
// Demandeur d’un accès
// ---------------------------------------------------------------------------------------------------------------

/// Demandeur d’un accès, tel que la coquille l’identifie : `{ kind, module, reference }`.
#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize)]
pub struct Subject {
    /// `page`, `panel`, `function`.
    pub kind: String,
    pub module: String,
    /// `module/page` ou `module/fonction`.
    pub reference: String,
    /// Instance d’un client que montre la page (section par instance). Les accords ne dépendent pas d’elle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Comptes de la page qui a appelé la fonction, par besoin (`jira` → `acme`) : `client("jira")` vise d’office le
    /// sien. Les accords ne dépendent pas d’eux.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub accounts: std::collections::BTreeMap<String, String>,
    /// Le demandeur montre des données d’exemple (page ou fonction appelée depuis une page en mode exemple) : la
    /// coquille le fixe, jamais le cadre. Aucune requête ne part alors vers un service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub examples: bool,
}

impl Subject {
    /// Clé de mémorisation : un panneau partage les accords de sa page, une fonction a les siens.
    pub fn key(&self) -> String {
        let kind = if self.kind == "function" { "function" } else { "page" };
        format!("{kind}:{}", self.reference)
    }
}

/// Événement émis quand un accord est donné ou retiré : Réglages › Accès se relit seul.
pub const GRANTS_CHANGED: &str = "grants:changed";
