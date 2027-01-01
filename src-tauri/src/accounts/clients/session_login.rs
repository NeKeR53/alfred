//! Ce qu’une méthode `session` déclare : sa connexion, où poser le jeton, et le résumé à valider.

use axum::http::header::HeaderName;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::error::{AppError, AppResult};

/// Requête de connexion d’une méthode `session`. Dans `path` et dans les textes de `body`, `{username}`,
/// `{password}` et les paramètres du compte (`{realm}`…) sont remplacés au moment de la connexion, jamais ailleurs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionLogin {
    /// `POST` par défaut.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub method: String,
    /// Chemin sous l’adresse du compte (`/api/auth`, `/v1/auth/userpass/login/{username}`).
    pub path: String,
    /// Corps envoyé en JSON (ou en formulaire avec `form`), modèle des champs à remplir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub form: bool,
    /// Où lire le jeton : chemin pointé dans la réponse JSON (`jwt`, `auth.client_token`), ou `header:<nom>`.
    pub token: String,
    /// Chemin pointé de la durée de vie du jeton, en secondes (`auth.lease_duration`) ; 0 ou absent : sans échéance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionApply {
    pub header: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

impl SessionLogin {
    pub(super) fn normalize(&mut self) {
        self.method = self.method.trim().to_ascii_uppercase();
        if self.method.is_empty() {
            self.method = "POST".to_string();
        }
        self.path = self.path.trim().to_string();
        self.token = self.token.trim().to_string();
        self.expires_in = self.expires_in.take().map(|path| path.trim().to_string()).filter(|path| !path.is_empty());
        if self.body.as_ref().is_some_and(Value::is_null) {
            self.body = None;
        }
    }
}

impl SessionApply {
    pub(super) fn normalize(&mut self) {
        self.header = self.header.trim().to_string();
        self.prefix = self.prefix.take().filter(|prefix| !prefix.is_empty());
    }
}

/// En-tête et préfixe du jeton : `Authorization: Bearer` à défaut.
pub(in crate::accounts) fn applied(apply: Option<&SessionApply>) -> (String, String) {
    match apply {
        Some(SessionApply { header, prefix }) if !header.is_empty() => {
            (header.clone(), prefix.clone().unwrap_or_default())
        }
        _ => ("Authorization".to_string(), "Bearer ".to_string()),
    }
}

pub(super) fn validate_session(login: Option<&SessionLogin>, apply: Option<&SessionApply>) -> AppResult<()> {
    let login = login.ok_or_else(|| {
        AppError::new("Une méthode `session` décrit sa connexion dans `login` (`path`, `body`, `token`).")
    })?;
    if !login.path.starts_with('/') {
        return Err(AppError::new(format!(
            "Chemin de connexion invalide : « {} ». Il commence par « / », sous l’adresse du compte.",
            login.path
        )));
    }
    if !matches!(login.method.as_str(), "POST" | "PUT" | "GET") {
        return Err(AppError::new(format!("Méthode de connexion non prise en charge : {}.", login.method)));
    }
    let token_header = login.token.strip_prefix("header:").map(str::trim);
    if login.token.is_empty() || token_header.is_some_and(|name| HeaderName::from_bytes(name.as_bytes()).is_err()) {
        return Err(AppError::new(
            "Indiquer où lire le jeton dans `login.token` : un chemin pointé de la réponse (`jwt`, `auth.client_token`) ou `header:<nom>`.",
        ));
    }
    let (header, _) = applied(apply);
    let lower = header.to_ascii_lowercase();
    if HeaderName::from_bytes(header.as_bytes()).is_err()
        || (lower != "authorization" && matches!(lower.as_str(), "cookie" | "host" | "content-length" | "transfer-encoding"))
    {
        return Err(AppError::new(format!("En-tête du jeton invalide : « {header} ».")));
    }
    Ok(())
}

/// Résumé pour l’empreinte validée : où part le mot de passe, où va le jeton.
pub(super) fn describe_session(login: Option<&SessionLogin>, apply: Option<&SessionApply>) -> String {
    let Some(login) = login else { return String::new() };
    let (header, prefix) = applied(apply);
    let body = login.body.as_ref().map(Value::to_string).unwrap_or_default();
    format!(
        "{} {}{} {body} → {} ; {header}: {}",
        login.method,
        login.path,
        if login.form { " (formulaire)" } else { "" },
        login.token,
        prefix.trim()
    )
}
