//! Validation par l’utilisateur : un secret ne part que vers ce qu’il a approuvé.
//!
//! Le fichier d’un client vit dans l’espace : l’agent peut le réécrire. Sans garde-fou, changer l’adresse d’un client
//! déjà autorisé suffirait à faire partir son secret ailleurs. Alfred garde donc, hors de l’espace, l’empreinte de ce
//! que l’utilisateur a validé dans les Réglages, et n’injecte un secret que si le fichier lui correspond encore.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use url::Url;

use super::{AuthKind, Client, ClientDef, describe_session};
use crate::accounts::adapters::clients_store as store;
use crate::kernel::app_db;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Champs de l’empreinte : tout ce qui décide où part le secret et ce qu’il permet d’obtenir. Chaque valeur est un
/// texte ou `null`, pour pouvoir montrer l’avant et l’après à l’utilisateur.
pub(super) const TRUST_FIELDS: [(&str, &str); 15] = [
    ("authType", crate::kernel::i18n::fr("Authentification")),
    ("secret", crate::kernel::i18n::fr("Entrée du coffre")),
    ("baseUrl", crate::kernel::i18n::fr("Adresse de base")),
    ("authorizationUrl", crate::kernel::i18n::fr("Adresse d’autorisation")),
    ("tokenUrl", crate::kernel::i18n::fr("Adresse du serveur de jetons")),
    ("scopes", crate::kernel::i18n::fr("Portées")),
    ("header", crate::kernel::i18n::fr("En-tête de la clé")),
    ("queryParam", crate::kernel::i18n::fr("Paramètre de la clé")),
    ("prefix", crate::kernel::i18n::fr("Préfixe de la clé")),
    ("headers", crate::kernel::i18n::fr("En-têtes fixes")),
    ("insecureTls", crate::kernel::i18n::fr("Certificat accepté sans vérification")),
    ("params", crate::kernel::i18n::fr("Paramètres du compte")),
    ("login", crate::kernel::i18n::fr("Connexion")),
    ("sealed", crate::kernel::i18n::fr("Champs scellés")),
    ("redirectHosts", crate::kernel::i18n::fr("Redirections suivies vers")),
];

/// Forme canonique d’une adresse : deux écritures de la même adresse donnent la même empreinte. Pour l’adresse de
/// base, seuls l’origine et le préfixe de chemin comptent.
pub(super) fn canonical_url(text: &str, prefix_only: bool) -> String {
    match Url::parse(text.trim()) {
        Ok(url) if prefix_only => {
            // L’origine d’un schéma qui n’est pas du web (`mqtt://`) est opaque (« null ») : l’hôte et le port la
            // remplacent, pour qu’une autre adresse de broker change l’empreinte.
            let origin = if url.origin().is_tuple() {
                url.origin().ascii_serialization()
            } else {
                let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
                format!("{}://{}{port}", url.scheme(), url.host_str().unwrap_or_default())
            };
            format!("{origin}{}", url.path().trim_end_matches('/'))
        }
        Ok(url) => url.to_string(),
        Err(_) => text.trim().to_string(),
    }
}

pub fn fingerprint(client: &Client) -> Value {
    let auth = &client.auth;
    let api_key = auth.kind == AuthKind::ApiKey;
    let tokens = auth.kind.uses_token_endpoint();
    let headers: BTreeMap<String, &str> =
        client.headers.iter().map(|(name, value)| (name.to_ascii_lowercase(), value.as_str())).collect();
    let headers: Vec<String> = headers.iter().map(|(name, value)| format!("{name}: {value}")).collect();
    let text = |value: &Option<String>, relevant: bool| value.clone().filter(|_| relevant);
    let mut print = json!({
        "authType": auth.kind,
        "secret": auth.secret,
        "baseUrl": canonical_url(&client.base_url, true),
        "authorizationUrl": text(&auth.authorization_url, auth.kind == AuthKind::Oauth2).map(|url| canonical_url(&url, false)),
        "tokenUrl": text(&auth.token_url, tokens).map(|url| canonical_url(&url, false)),
        "scopes": Some(auth.scopes.join(" ")).filter(|scopes| tokens && !scopes.is_empty()),
        "header": text(&auth.header, api_key).map(|header| header.to_ascii_lowercase()),
        "queryParam": text(&auth.query_param, api_key),
        "prefix": text(&auth.prefix, api_key),
        "headers": Some(headers.join(", ")).filter(|headers| !headers.is_empty()),
    });
    // Absente tant qu’elle est désactivée : les validations déjà données restent valables.
    if client.insecure_tls {
        print["insecureTls"] = json!("oui");
    }
    // Ajoutés seulement quand ils servent, pour la même raison. Retirer une règle scellée change l’empreinte : la
    // fonction recevrait alors des valeurs en clair, ce que l’utilisateur doit approuver.
    if !client.params.is_empty() {
        let params: Vec<String> = client.params.iter().map(|(name, value)| format!("{name} = {value}")).collect();
        print["params"] = json!(params.join(", "));
    }
    if auth.kind == AuthKind::Session {
        print["login"] = json!(describe_session(auth.login.as_ref(), auth.apply.as_ref()));
    }
    if !client.sealed.is_empty() {
        print["sealed"] = json!(crate::accounts::secret_refs::describe_rules(&client.sealed));
    }
    if !client.redirect_hosts.is_empty() {
        print["redirectHosts"] = json!(client.redirect_hosts.join(", "));
    }
    print
}

pub(super) fn trusted_fingerprint(state: &AppState, space: &Space, id: &str) -> AppResult<Option<Value>> {
    let db = store::trust_db(state)?;
    let text = store::trusted(&db, &space.key(), id)?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

pub(super) fn record_trust(state: &AppState, space: &Space, client: &Client) -> AppResult<()> {
    let db = store::trust_db(state)?;
    store::save_trust(&db, &space.key(), &client.trust_key(), &fingerprint(client).to_string(), &app_db::now())
}

/// Le message est gardé en français et traduit à la lecture ; la raison en un mot (`refused`, `unreachable`…) dit
/// à l’écran quoi faire, quelle que soit la langue.
pub(super) fn record_test(state: &AppState, space: &Space, client: &Client, outcome: &Value) -> AppResult<()> {
    let ok = outcome["ok"] == json!(true);
    let message = outcome["message"].as_str().unwrap_or_default();
    let reason = outcome["reason"].as_str();
    let db = store::tests_db(state)?;
    store::save_test(&db, &space.key(), &client.trust_key(), &fingerprint(client).to_string(), ok, message, &app_db::now(), reason)?;
    Ok(())
}

/// Dernier test de l’instance dans son état actuel : `{ ok, message, testedAt }`, ou `null`.
pub(super) fn last_test(state: &AppState, space: &Space, client: &Client) -> Value {
    let Ok(db) = store::tests_db(state) else { return Value::Null };
    let row = store::last_test(&db, &space.key(), &client.trust_key()).ok().flatten();
    match row {
        Some((stored, ok, message, at, reason)) if serde_json::from_str::<Value>(&stored).ok() == Some(fingerprint(client)) => {
            json!({ "ok": ok, "message": crate::kernel::i18n::translate(&message), "reason": reason, "testedAt": at })
        }
        _ => Value::Null,
    }
}

pub(super) fn forget_tests(state: &AppState, space: &Space, id: &str) -> AppResult<()> {
    let db = store::tests_db(state)?;
    store::forget_tests(&db, &space.key(), id)
}

pub(super) fn forget_trust(state: &AppState, space: &Space, key: &str) -> AppResult<()> {
    let db = store::trust_db(state)?;
    store::forget_trust(&db, &space.key(), key)
}

/// Refuse d’utiliser le secret d’un client que l’utilisateur n’a pas validé dans son état actuel. À appeler avant
/// tout envoi : requête d’une page, test, demande ou rafraîchissement de jeton, départ d’une connexion.
pub fn ensure_trusted(state: &AppState, client: &Client) -> AppResult<()> {
    // Sans secret à injecter, il n’y a rien à détourner.
    if client.auth.kind == AuthKind::None {
        return Ok(());
    }
    let space = state.space()?;
    if trusted_fingerprint(state, &space, &client.trust_key())?.as_ref() == Some(&fingerprint(client)) {
        return Ok(());
    }
    Err(AppError::new(format!(
        "Le client « {} » n’est pas validé dans son état actuel : l’agent le valide avec `validate_client`, ou l’utilisateur l’approuve dans Réglages › Comptes.",
        client.label
    )))
}

/// Écarts entre l’empreinte validée et le fichier actuel ; sans validation antérieure, toutes les valeurs actuelles.
pub(super) fn trust_changes(stored: Option<&Value>, current: &Value) -> Vec<Value> {
    TRUST_FIELDS
        .iter()
        .filter_map(|(field, label)| {
            let before = stored.and_then(|stored| stored.get(field)).filter(|value| !value.is_null());
            let after = current.get(field).filter(|value| !value.is_null());
            (before != after).then(|| json!({ "field": field, "label": crate::kernel::i18n::tr(label), "before": before, "after": after }))
        })
        .collect()
}

/// Instances dont l’empreinte actuelle est celle que l’utilisateur a validée.
pub(super) fn trusted_instances(state: &AppState, space: &Space, def: &ClientDef) -> Vec<String> {
    def.instances
        .iter()
        .filter(|instance| {
            def.resolve_instance(instance).is_ok_and(|client| {
                trusted_fingerprint(state, space, &client.trust_key()).ok().flatten() == Some(fingerprint(&client))
            })
        })
        .map(|instance| instance.id.clone())
        .collect()
}
