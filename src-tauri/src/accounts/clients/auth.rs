//! Authentification : ce qu’Alfred ajoute à la requête, lu au coffre ou obtenu d’un serveur de jetons.

use super::*;

/// Entrée du coffre d’un client et ses champs secrets. Les erreurs disent quoi faire, jamais ce que vaut le secret.
pub async fn secret_of(state: &Arc<AppState>, client: &Client) -> AppResult<(vault::Entry, Option<Value>)> {
    let id = client.auth.secret.as_deref().ok_or_else(|| {
        AppError::new(format!(
            "Le service « {} » n’a pas de mot de passe ou de clé. Le choisir dans Réglages › Comptes.",
            client.label
        ))
    })?;
    let entry = vault::entry(state, id)?.ok_or_else(|| {
        AppError::new(format!(
            "Le client « {} » attend l’entrée « {id} » du coffre, qui n’existe pas sur ce poste. La créer dans Réglages › Comptes.",
            client.label
        ))
    })?;
    if Some(entry.kind.as_str()) != client.auth.kind.vault_kind() {
        return Err(AppError::new(format!(
            "L’entrée « {} » du coffre n’est pas du type attendu par le client « {} ».",
            entry.label, client.label
        )));
    }
    state.port::<dyn ReservedKeys>().refuse_account(state, id)?;
    let secret = vault::read_secret_async(id).await?;
    Ok((entry, secret))
}

/// Ce qu’Alfred ajoute à la requête pour l’authentifier.
#[derive(Default)]
pub(super) struct Credential {
    pub(super) headers: Vec<(HeaderName, String)>,
    pub(super) query: Vec<(String, String)>,
    /// Valeurs qui ne doivent ressortir nulle part : réponse qui renvoie la requête en écho, message d’erreur.
    pub(super) secrets: Vec<String>,
    /// Jeton renouvelable utilisé pour cette requête : s’il est refusé (401), il est redemandé une fois.
    pub(super) renewable: Option<String>,
    /// `secretUrl` : adresse complète du compte, lue au trousseau (paramètres compris).
    pub(super) base: Option<Url>,
}

pub(super) fn missing_secret(client: &Client) -> AppError {
    AppError::new(format!(
        "Le mot de passe ou la clé du service « {} » n’est pas renseigné. Le saisir dans Réglages › Comptes.",
        client.label
    ))
}

pub(super) async fn credential(state: &Arc<AppState>, client: &Client, stale: Option<&str>) -> AppResult<Credential> {
    let auth = &client.auth;
    if auth.kind == AuthKind::None {
        return Ok(Credential::default());
    }
    if auth.kind == AuthKind::Session {
        let session = crate::accounts::sessions::token(state, client, stale).await?;
        return Ok(Credential {
            headers: vec![(session.header, session.value)],
            secrets: session.secrets,
            renewable: Some(session.token),
            ..Credential::default()
        });
    }
    if auth.kind.uses_token_endpoint() {
        let token = oauth::access_token(state, client, stale).await?;
        return Ok(Credential {
            headers: vec![(AUTHORIZATION, format!("Bearer {token}"))],
            secrets: vec![token.clone()],
            renewable: Some(token),
            ..Credential::default()
        });
    }
    let (entry, secret) = secret_of(state, client).await?;
    let secret = secret.as_ref();
    match auth.kind {
        AuthKind::Bearer => {
            let value = vault::field(secret, "value").ok_or_else(|| missing_secret(client))?;
            Ok(Credential {
                headers: vec![(AUTHORIZATION, format!("Bearer {value}"))],
                secrets: vec![value.to_string()],
                ..Credential::default()
            })
        }
        AuthKind::ApiKey => {
            let value = vault::field(secret, "value").ok_or_else(|| missing_secret(client))?;
            let sent = format!("{}{value}", auth.prefix.as_deref().unwrap_or_default());
            let mut credential = Credential { secrets: vec![value.to_string()], ..Credential::default() };
            match (&auth.header, &auth.query_param) {
                (Some(header), _) => {
                    let name = HeaderName::from_bytes(header.as_bytes())
                        .map_err(|_| AppError::new(format!("L’en-tête « {header} » n’est pas valide.")))?;
                    credential.headers.push((name, sent));
                }
                (None, Some(param)) => credential.query.push((param.clone(), sent)),
                (None, None) => {
                    return Err(AppError::new(format!(
                        "Le client « {} » n’indique pas où placer la clé d’API.",
                        client.label
                    )))
                }
            }
            Ok(credential)
        }
        AuthKind::SecretUrl => {
            let value = vault::field(secret, "value").ok_or_else(|| missing_secret(client))?;
            let url = check_url(value, crate::kernel::i18n::fr("L’adresse secrète du compte"), true)?;
            Ok(Credential { secrets: crate::accounts::sessions::url_secrets(&url), base: Some(url), ..Credential::default() })
        }
        _ => {
            let username = entry.meta_text("username").ok_or_else(|| missing_secret(client))?;
            let password = vault::field(secret, "password").ok_or_else(|| missing_secret(client))?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
            Ok(Credential {
                headers: vec![(AUTHORIZATION, format!("Basic {encoded}"))],
                secrets: vec![password.to_string(), encoded],
                ..Credential::default()
            })
        }
    }
}
