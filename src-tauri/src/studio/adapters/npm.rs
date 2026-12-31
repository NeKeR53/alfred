//! Les requêtes vers npm et esm.sh.

/// Le client qui porte les requêtes d’une installation.
pub struct Registry(reqwest::Client);

impl From<reqwest::Client> for Registry {
    fn from(client: reqwest::Client) -> Self {
        Self(client)
    }
}

/// Pourquoi une adresse n’a pas rendu son texte.
pub(in crate::studio) enum Failure {
    Unreachable(String),
    Refused { status: String, body: String },
    Unreadable(String),
}

pub(in crate::studio) async fn get(registry: &Registry, url: &str) -> Result<String, Failure> {
    let response = registry.0.get(url).send().await.map_err(|error| Failure::Unreachable(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(Failure::Refused { status: status.to_string(), body });
    }
    response.text().await.map_err(|error| Failure::Unreadable(error.to_string()))
}
