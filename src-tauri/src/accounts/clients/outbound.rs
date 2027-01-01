//! La sortie réseau des comptes : les délais de chaque usage, le client HTTP et ce que dit un échec.

use std::time::Duration;

use serde_json::json;

use super::Client;
use crate::accounts::adapters::http::{self as adapter, Failure, Http};
use crate::accounts::api::redact;
use crate::kernel::error::{AppError, AppResult};

pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// Usage d’un client HTTP : chacun a ses délais.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Profile {
    /// Requête ordinaire : 60 s en tout.
    Request,
    /// Téléchargement : pas de limite totale, mais un service muet plus de deux minutes est abandonné.
    Download,
    /// Flux et WebSocket : connexion longue, qui peut rester silencieuse (journal suivi, console au repos).
    Stream,
}

/// Délai d’établissement de la connexion, pour les connexions longues.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Silence au-delà duquel un téléchargement est abandonné.
pub(crate) const DOWNLOAD_STALL: Duration = Duration::from_secs(120);

/// Client HTTP partagé. Une redirection n’est suivie que vers la même origine : l’authentification ajoutée par
/// Alfred ne doit jamais partir vers un autre hôte que celui que l’utilisateur a déclaré.
pub use crate::accounts::adapters::http::shared_default as http;

impl From<adapter::BuildError> for AppError {
    fn from(adapter::BuildError(error): adapter::BuildError) -> Self {
        AppError::new(format!("Le client HTTP d’Alfred n’a pas pu démarrer : {error}"))
    }
}

/// Client HTTP d’un compte : celui qui accepte un certificat non vérifié si le compte le demande.
pub(in crate::accounts) fn http_for(client: &Client) -> AppResult<Http> {
    Ok(adapter::shared(client.insecure_tls, Profile::Request)?)
}

/// Message d’un échec réseau, sans l’adresse complète : elle peut porter une clé d’API en paramètre.
pub(crate) fn network_error(error: Failure, secrets: &[String]) -> AppError {
    if error.timeout {
        return AppError::with_detail(
            format!("Délai dépassé : le service n’a pas répondu en {} s.", REQUEST_TIMEOUT.as_secs()),
            json!({ "reason": "unreachable" }),
        );
    }
    let certificate = error.chain.iter().map(|text| text.to_lowercase()).any(|text| text.contains("certificate") || text.contains("certificat"));
    // La cause la plus profonde est la plus parlante (certificat refusé, nom introuvable, connexion refusée).
    let reason = redact(error.chain.last().map(String::as_str).unwrap_or_default(), secrets);
    // Raison en un mot, pour que le parcours de configuration dise quoi faire : certificat d’entreprise non reconnu,
    // adresse injoignable, ou autre échec.
    let kind = if certificate {
        "certificate"
    } else if error.connect {
        "unreachable"
    } else {
        "error"
    };
    AppError::with_detail(
        if error.connect {
            format!("Connexion au service impossible : {reason}.")
        } else {
            format!("La requête n’a pas abouti : {reason}.")
        },
        json!({ "reason": kind }),
    )
}
