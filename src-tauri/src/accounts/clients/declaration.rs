//! Ce qu’un client doit déclarer pour être accepté.

use std::collections::BTreeMap;

use axum::http::HeaderName;
use url::Url;

use super::{Auth, AuthKind, AuthMethod, Client, ClientDef, account_url, build_url, check_url, valid_headers, valid_redirect_host, validate_session};
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::valid_id;

impl Auth {
    pub(super) fn validate(&self) -> AppResult<()> {
        if let Some(secret) = &self.secret {
            if !valid_id(secret) {
                return Err(AppError::new(format!("Identifiant d’entrée du coffre invalide : « {secret} ».")));
            }
        }
        match self.kind {
            AuthKind::ApiKey => match (&self.header, &self.query_param) {
                (Some(header), None) => {
                    if HeaderName::from_bytes(header.as_bytes()).is_err() {
                        return Err(AppError::new(format!("L’en-tête « {header} » n’est pas valide.")));
                    }
                }
                (None, Some(_)) => {}
                _ => {
                    return Err(AppError::new(
                        "Indiquer où va la clé d’API : un en-tête ou un paramètre d’URL, mais pas les deux.",
                    ))
                }
            },
            AuthKind::Oauth2 => {
                let url = self
                    .authorization_url
                    .as_deref()
                    .ok_or_else(|| AppError::new("Saisir l’adresse d’autorisation."))?;
                check_url(url, crate::kernel::i18n::fr("L’adresse d’autorisation"), true)?;
            }
            AuthKind::Session => validate_session(self.login.as_ref(), self.apply.as_ref())?,
            _ => {}
        }
        if self.kind.uses_token_endpoint() {
            let url =
                self.token_url.as_deref().ok_or_else(|| AppError::new("Saisir l’adresse du serveur de jetons."))?;
            check_url(url, crate::kernel::i18n::fr("L’adresse du serveur de jetons"), true)?;
        }
        Ok(())
    }
}

impl Client {
    pub fn validate(&self) -> AppResult<()> {
        if !valid_id(&self.id) {
            return Err(AppError::new(format!(
                "Identifiant de client invalide : « {} ». Utiliser des minuscules, des chiffres et des tirets.",
                self.id
            )));
        }
        if self.label.trim().is_empty() {
            return Err(AppError::new("Le client doit avoir un libellé."));
        }
        if let Some(first) = self.missing_params.first() {
            return Err(AppError::new(format!("Saisir « {first} » pour ce compte.")));
        }
        // L’adresse d’un compte `secretUrl` est au trousseau : celle du fichier peut rester vide.
        if self.auth.kind == AuthKind::SecretUrl {
            if !self.base_url.trim().is_empty() {
                self.base()?;
            }
        } else {
            if self.base_url.trim().is_empty() {
                return Err(AppError::new(format!("Saisir l’adresse de « {} ».", self.label)));
            }
            self.base()?;
        }
        valid_headers(&self.headers)?;
        self.auth.validate()
    }
}

impl ClientDef {
    /// Ce que le client décrit, indépendamment de ses instances : identifiant, en-têtes, méthodes.
    pub fn validate_definition(&self) -> AppResult<()> {
        if !valid_id(&self.id) {
            return Err(AppError::new(format!(
                "Identifiant de client invalide : « {} ». Utiliser des minuscules, des chiffres et des tirets.",
                self.id
            )));
        }
        if self.label.trim().is_empty() {
            return Err(AppError::new("Le client doit avoir un libellé."));
        }
        for scheme in &self.schemes {
            if !crate::accounts::tool_accounts::valid_scheme(scheme) {
                return Err(AppError::new(format!(
                    "Schéma invalide : « {scheme} ». Un schéma d’outil en minuscules (`mqtt`, `mqtts`, `ws`, `wss`), jamais http ni https."
                )));
            }
        }
        if !self.base_url.is_empty() {
            account_url(&self.base_url, crate::kernel::i18n::fr("L’adresse de base du client"), &self.schemes)?;
        }
        if let Some(path) = &self.test_path {
            // Vérifié contre une adresse d’exemple : chaque instance a la sienne, et le chemin reste sous chacune.
            let example = Url::parse("https://instance.exemple/base").map_err(|_| AppError::new("Adresse d’exemple."))?;
            if !path.starts_with('/') || build_url(&example, path, None, None).is_err() {
                return Err(AppError::new(format!(
                    "Chemin de test invalide : « {path} ». Il commence par « / » et reste sous l’adresse de base."
                )));
            }
        }
        valid_headers(&self.headers)?;
        for host in &self.redirect_hosts {
            if !valid_redirect_host(host) {
                return Err(AppError::new(format!(
                    "Hôte de redirection invalide : « {host} ». Un nom d’hôte seul (`media.exemple.com`), ou `*.exemple.com` pour ses sous-domaines ; ni schéma, ni port, ni chemin."
                )));
            }
        }
        if self.methods.is_empty() {
            return Err(AppError::new("Le client doit proposer au moins une méthode d’authentification."));
        }
        let mut seen = std::collections::HashSet::new();
        for method in &self.methods {
            if !valid_id(&method.id) || !seen.insert(method.id.as_str()) {
                return Err(AppError::new(format!(
                    "Identifiant de méthode invalide ou répété : « {} ».",
                    method.id
                )));
            }
            let mut names = std::collections::HashSet::new();
            for param in &method.params {
                if !valid_param(&param.id) || !names.insert(param.id.as_str()) {
                    return Err(AppError::new(format!(
                        "Méthode « {} » : identifiant de paramètre invalide ou répété : « {} » (lettres, chiffres et _).",
                        method_label(method),
                        param.id
                    )));
                }
                if matches!(param.id.as_str(), "url" | "username" | "password") {
                    return Err(AppError::new(format!(
                        "Méthode « {} » : le paramètre « {} » est réservé par Alfred.",
                        method_label(method),
                        param.id
                    )));
                }
            }
            // Les adresses relatives à l’instance sont vérifiées avec une adresse d’exemple.
            let mut auth = method.auth.for_instance("https://instance.exemple", &BTreeMap::new());
            auth.secret = None;
            auth.validate().map_err(|error| {
                AppError::new(format!("Méthode « {} » : {}", method_label(method), error.message))
            })?;
            if let Some(page) = &method.token_page {
                check_url(&page.replace("{url}", "https://instance.exemple"), crate::kernel::i18n::fr("La page du jeton"), true).map_err(
                    |error| AppError::new(format!("Méthode « {} » : {}", method_label(method), error.message)),
                )?;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for instance in &self.instances {
            if !valid_id(&instance.id) || !seen.insert(instance.id.as_str()) {
                return Err(AppError::new(format!(
                    "Identifiant d’instance invalide ou répété : « {} ».",
                    instance.id
                )));
            }
        }
        crate::accounts::secret_refs::validate_rules(&self.sealed)?;
        Ok(())
    }
}

pub(super) fn method_label(method: &AuthMethod) -> String {
    if method.label.is_empty() {
        crate::accounts::clients::auth_label(method.auth.kind).to_string()
    } else {
        method.label.clone()
    }
}

/// Nom d’une authentification pour l’utilisateur.
pub fn auth_label(kind: AuthKind) -> &'static str {
    match kind {
        AuthKind::None => crate::kernel::i18n::fr("Aucune"),
        AuthKind::Bearer => crate::kernel::i18n::fr("Jeton porteur"),
        AuthKind::ApiKey => crate::kernel::i18n::fr("Clé d’API"),
        AuthKind::Basic => crate::kernel::i18n::fr("Identifiant et mot de passe"),
        AuthKind::Oauth2 => crate::kernel::i18n::fr("OAuth 2"),
        AuthKind::ClientCredentials => crate::kernel::i18n::fr("Identifiants d’application"),
        AuthKind::Session => crate::kernel::i18n::fr("Identifiant et mot de passe (session)"),
        AuthKind::SecretUrl => crate::kernel::i18n::fr("Adresse secrète"),
    }
}

/// Identifiant d’un paramètre de compte : lettres, chiffres et `_`, sans commencer par un chiffre.
pub(super) fn valid_param(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}
