//! Où une requête peut aller : adresses permises, chemins confinés, en-têtes réservés, redirections.

use std::collections::BTreeMap;

use axum::http::{HeaderName, HeaderValue};
use serde_json::{Map, Value};
use url::Url;

use crate::kernel::error::{AppError, AppResult};

/// En-têtes que ni le fichier d’un client ni une page ne fixent : l’authentification vient du coffre, et le reste
/// est calculé par Alfred à partir de l’adresse et du corps.
///
/// `range` et `if-range` en font partie : sur un service qui renvoie la requête en écho, une page lirait le secret
/// morceau par morceau, et aucun morceau ne serait reconnu pour être masqué.
pub(super) const RESERVED_HEADERS: [&str; 10] = [
    "authorization",
    "cookie",
    "host",
    "proxy-authorization",
    "content-length",
    "transfer-encoding",
    "connection",
    "upgrade",
    "range",
    "if-range",
];

pub(super) fn is_loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// Une adresse qui recevra un secret doit être chiffrée ; `http` n’est admis que vers le poste lui-même.
pub fn check_url(text: &str, what: &str, allow_query: bool) -> AppResult<Url> {
    let url = Url::parse(text.trim()).map_err(|_| AppError::new(format!("{what} n’est pas une adresse valide.")))?;
    let allowed = match url.scheme() {
        "https" => url.host_str().is_some(),
        "http" => is_loopback(&url),
        _ => false,
    };
    if !allowed {
        return Err(AppError::new(format!(
            "{what} doit commencer par https:// (http n’est accepté que pour localhost et 127.0.0.1)."
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::new(format!("{what} ne doit pas contenir d’identifiants : ils vont dans le coffre.")));
    }
    if url.fragment().is_some() || (!allow_query && url.query().is_some()) {
        return Err(AppError::new(format!("{what} ne doit contenir ni paramètres ni ancre.")));
    }
    Ok(url)
}

/// Adresse d’un compte : pour un client qui déclare des schémas d’outil (`mqtt`…), une adresse de l’un d’eux
/// seulement ; sinon une adresse web (`check_url`).
pub fn account_url(text: &str, what: &str, schemes: &[String]) -> AppResult<Url> {
    if schemes.is_empty() {
        return check_url(text, what, false);
    }
    crate::accounts::tool_accounts::check_tool_url(text, what, schemes)
}

pub(super) fn valid_headers(headers: &BTreeMap<String, String>) -> AppResult<()> {
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if RESERVED_HEADERS.contains(&lower.as_str()) {
            return Err(AppError::new(format!(
                "L’en-tête « {name} » ne se fixe pas dans un client : l’authentification vient du coffre."
            )));
        }
        if HeaderName::from_bytes(name.as_bytes()).is_err() || HeaderValue::from_str(value).is_err() {
            return Err(AppError::new(format!("L’en-tête « {name} » n’est pas valide.")));
        }
    }
    Ok(())
}

pub(super) fn clean_headers(headers: &mut BTreeMap<String, String>) {
    *headers = std::mem::take(headers)
        .into_iter()
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .filter(|(name, _)| !name.is_empty())
        .collect();
}

pub(super) fn decode_percent(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = (bytes[index] == b'%').then(|| bytes.get(index + 1..index + 3)).flatten();
        match hex.and_then(|hex| std::str::from_utf8(hex).ok()).and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).to_string()
}

pub(super) fn outside() -> AppError {
    AppError::new(
        "Chemin refusé : il doit commencer par « / » et rester sous l’adresse de base du client (pas d’adresse complète, de « // », de « .. » ni de « @ »).",
    )
}

/// Adresse appelée = adresse de base + chemin. Le chemin vient d’une page : il ne doit pouvoir atteindre ni un
/// autre hôte ni une autre partie du service que celle déclarée par l’utilisateur.
pub(crate) fn build_url(
    base: &Url,
    path: &str,
    query: Option<&Map<String, Value>>,
    reserved_param: Option<&str>,
) -> AppResult<Url> {
    let (path, raw_query) = match path.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (path, None),
    };
    let forbidden = |character: char| character.is_control() || matches!(character, '\\' | '@' | '#');
    if !(path.is_empty() || path.starts_with('/')) || path.contains("//") || path.contains(forbidden) {
        return Err(outside());
    }
    if raw_query.is_some_and(|query| query.contains(|character: char| character.is_control() || character == '#')) {
        return Err(outside());
    }
    // Un segment encodé (« %2e%2e », « %2f ») est jugé une fois décodé, comme le fera le serveur.
    for segment in path.split('/') {
        let decoded = decode_percent(segment);
        if decoded == ".." || decoded == "." || decoded.contains(['/', '\\']) {
            return Err(outside());
        }
    }
    let prefix = base.path().trim_end_matches('/').to_string();
    let mut url = base.clone();
    url.set_path(&format!("{prefix}{path}"));
    url.set_query(raw_query.filter(|query| !query.is_empty()));
    url.set_fragment(None);
    if let Some(query) = query {
        let mut pairs = url.query_pairs_mut();
        for (name, value) in query {
            let text = match value {
                Value::Null => continue,
                Value::String(text) => text.clone(),
                Value::Number(_) | Value::Bool(_) => value.to_string(),
                _ => {
                    return Err(AppError::new(format!(
                        "Paramètre « {name} » invalide : texte, nombre ou booléen attendu."
                    )))
                }
            };
            pairs.append_pair(name, &text);
        }
    }
    if let Some(reserved) = reserved_param {
        if url.query_pairs().any(|(name, _)| name == reserved) {
            return Err(AppError::new(format!("Le paramètre « {reserved} » est fixé par Alfred pour ce client.")));
        }
    }
    // Dernier filet : quoi qu’ait laissé passer l’analyse ci-dessus, l’adresse finale reste sous l’adresse de base.
    let inside = url.path() == prefix || url.path().starts_with(&format!("{prefix}/"));
    if url.origin() != base.origin() || !inside {
        return Err(outside());
    }
    Ok(url)
}

/// Nom d’hôte de `redirectHosts` : des étiquettes DNS, ou `*.` suivi d’au moins deux étiquettes.
pub(super) fn valid_redirect_host(host: &str) -> bool {
    let name = host.strip_prefix("*.").unwrap_or(host);
    let labels: Vec<&str> = name.split('.').collect();
    let minimum = if host.starts_with("*.") { 2 } else { 1 };
    labels.len() >= minimum
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

/// L’adresse vise-t-elle l’un des hôtes déclarés, sans descendre de HTTPS à HTTP ?
pub(crate) fn redirect_allowed(hosts: &[String], from: &Url, target: &Url) -> bool {
    let Some(host) = target.host_str().map(str::to_ascii_lowercase) else { return false };
    let scheme = target.scheme() == "https" || (target.scheme() == "http" && from.scheme() == "http");
    scheme
        && target.username().is_empty()
        && target.password().is_none()
        && hosts.iter().any(|allowed| match allowed.strip_prefix("*.") {
            Some(domain) => host.len() > domain.len() + 1 && host.ends_with(&format!(".{domain}")),
            None => host == *allowed,
        })
}

/// Une redirection ne se suit d’elle-même que vers la même origine que la première adresse, dix fois au plus : au-delà,
/// l’authentification posée par Alfred pourrait partir ailleurs.
pub(crate) fn follows_redirect(previous: &[Url], next: &Url) -> bool {
    previous.first().is_some_and(|first| first.origin() == next.origin()) && previous.len() < 10
}

/// Les adresses jointes sans le proxy d’un fichier PAC : ce poste, puis `ProxyOverride` (« a;b;<local> », que le client
/// HTTP attend « a,b »).
pub(crate) fn proxy_exemptions(bypass: Option<&str>) -> String {
    let listed = bypass.unwrap_or_default().split(';').map(str::trim).filter(|entry| !entry.is_empty() && *entry != "<local>");
    ["localhost", "127.0.0.1", "::1"].into_iter().chain(listed).collect::<Vec<_>>().join(",")
}
