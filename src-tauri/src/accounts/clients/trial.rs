//! Essai d’un compte : le bouton Tester, l’adresse qui répond, l’extrait lu pour un agent.

use std::sync::Arc;
use std::time::Instant;

use axum::http::Method;
use serde_json::{json, Map, Value};

use super::{AuthKind, Call, Client, Payload, Profile, ResponseType, account_url, ensure_trusted, fill_params, journal, network_error, outcome_of, perform, record_test, require, require_instance, secret_of};
use crate::accounts::adapters::http as adapter;
use crate::accounts::vault;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::state::AppState;

/// Vérifie qu’une adresse saisie dans le parcours de configuration répond, sans rien envoyer d’autre qu’une lecture
/// anonyme : `{ ok, status, reason, message }`. Toute réponse HTTP prouve que l’adresse est joignable.
pub(super) async fn probe(args: &Value) -> AppResult<Value> {
    let text = arg::<String>(args, "url")?;
    let insecure = opt_arg::<bool>(args, "insecureTls")?.unwrap_or(false);
    let schemes: Vec<String> = opt_arg(args, "schemes")?.unwrap_or_default();
    let url = account_url(&text, "L’adresse", &schemes)?;
    if !matches!(url.scheme(), "http" | "https") {
        let mut outcome = crate::accounts::tool_accounts::reachable(&url, insecure).await;
        outcome["message"] = json!(crate::kernel::i18n::translate(outcome["message"].as_str().unwrap_or_default()));
        return Ok(outcome);
    }
    match adapter::shared(insecure, Profile::Request)?.draft(Method::GET, url).send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            Ok(json!({ "ok": true, "status": status, "reason": null, "message": crate::kernel::i18n::tr(&format!("L’adresse répond ({status}).")) }))
        }
        Err(error) => {
            let error = network_error(error, &[]);
            let reason = error.detail.as_ref().and_then(|detail| detail["reason"].as_str()).unwrap_or("error");
            Ok(json!({ "ok": false, "status": null, "reason": reason, "message": crate::kernel::i18n::translate(&error.message) }))
        }
    }
}

/// Test d’un compte d’outil : connexion au service avec les identifiants du coffre (voir `tool_accounts`).
pub(super) async fn test_tool_account(state: &Arc<AppState>, client: &Client) -> AppResult<Value> {
    client.validate()?;
    // Comme une requête : l’identifiant ne part vers une adresse qu’après l’accord de l’utilisateur sur le compte.
    ensure_trusted(state, client)?;
    let url = client.base()?;
    let login = match client.auth.kind {
        AuthKind::None => None,
        AuthKind::Basic => {
            let (entry, secret) = secret_of(state, client).await?;
            Some(crate::accounts::tool_accounts::Login {
                username: entry.meta_text("username").unwrap_or_default().to_string(),
                password: vault::field(secret.as_ref(), "password").unwrap_or_default().to_string(),
            })
        }
        _ => {
            return Err(AppError::new(format!(
                "Le compte « {} » se teste avec un identifiant et un mot de passe, ou sans identifiant.",
                client.label
            )))
        }
    };
    let started = Instant::now();
    let mut outcome = crate::accounts::tool_accounts::test(&url, login.as_ref(), client.insecure_tls).await;
    outcome["durationMs"] = json!(started.elapsed().as_millis() as u64);
    Ok(outcome)
}

pub(super) async fn test_client(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let client = require_instance(&space, args)?;
    if client.is_tool_account() {
        let started = Instant::now();
        let mut outcome = match test_tool_account(state, &client).await {
            Ok(outcome) => outcome,
            Err(error) => test_outcome(Err(error), "", started.elapsed().as_millis() as u64),
        };
        record_test(state, &space, &client, &outcome)?;
        state.emit("clients:changed", json!({ "client": client.id }));
        let message = crate::kernel::i18n::translate(outcome["message"].as_str().unwrap_or_default());
        outcome["message"] = json!(message);
        return Ok(outcome);
    }
    let path = opt_arg::<String>(args, "path")?.or_else(|| client.test_path.clone()).unwrap_or_default();
    let call = Call {
        method: Method::GET,
        // `{realm}`, `{mount}`… : les paramètres du compte, comme dans le chemin d’une requête.
        path: fill_params(&path, &client.params),
        query: None,
        headers: None,
        payload: Payload::None,
        response_type: ResponseType::Auto,
        handshake: None,
        sealed: Default::default(),
    };
    let started = Instant::now();
    let result = perform(state, &client, &call).await;
    journal(state, &space, &client, &call, ("settings", "Réglages"), started, outcome_of(&result));
    let duration = started.elapsed().as_millis() as u64;
    let mut outcome = test_outcome(result, &path, duration);
    // Le parcours de configuration d’un module ne le dit prêt qu’après un test réussi de l’instance.
    record_test(state, &space, &client, &outcome)?;
    state.emit("clients:changed", json!({ "client": client.id }));
    let message = crate::kernel::i18n::translate(outcome["message"].as_str().unwrap_or_default());
    outcome["message"] = json!(message);
    Ok(outcome)
}

/// Extrait d’une vraie réponse du service (GET `path`, compte par défaut) : l’agent y lit la forme des données au lieu de
/// la deviner. Une panne est dite, jamais rendue comme une réponse vide.
pub async fn sample(state: &Arc<AppState>, id: &str, path: &str) -> AppResult<Value> {
    let space = state.space()?;
    let client = require_instance(&space, &json!({ "id": id }))?;
    let call = Call {
        method: Method::GET,
        path: fill_params(path, &client.params),
        query: None,
        headers: None,
        payload: Payload::None,
        response_type: ResponseType::Auto,
        handshake: None,
        sealed: Default::default(),
    };
    let started = Instant::now();
    let result = perform(state, &client, &call).await;
    journal(state, &space, &client, &call, ("agent", "validate_client"), started, outcome_of(&result));
    Ok(match result {
        Ok(reply) => json!({ "path": path, "status": reply["status"], "body": shortened(&reply["body"], 0) }),
        Err(error) => json!({ "path": path, "problem": error.message }),
    })
}

/// La forme d’une réponse, en peu de texte : deux éléments par liste, le début des longs textes, six niveaux.
pub(super) fn shortened(value: &Value, depth: usize) -> Value {
    match value {
        Value::Array(items) => {
            let mut short: Vec<Value> = items.iter().take(2).map(|item| shortened(item, depth + 1)).collect();
            if items.len() > 2 {
                short.push(json!(format!("… {} éléments en tout", items.len())));
            }
            Value::Array(short)
        }
        Value::Object(_) if depth >= 6 => json!("…"),
        Value::Object(fields) => {
            let mut short: Map<String, Value> =
                fields.iter().take(40).map(|(key, field)| (key.clone(), shortened(field, depth + 1))).collect();
            if fields.len() > 40 {
                short.insert("…".to_string(), json!(format!("{} champs en tout", fields.len())));
            }
            Value::Object(short)
        }
        Value::String(text) if text.chars().count() > 160 => json!(format!("{}…", text.chars().take(160).collect::<String>())),
        other => other.clone(),
    }
}

/// Teste une instance et garde le résultat (voir `test_client`).
pub async fn test_instance(state: &Arc<AppState>, id: &str, instance: &str) -> AppResult<Value> {
    test_client(state, &json!({ "id": id, "instance": instance })).await
}

/// Teste chaque instance du client `id` telle que son fichier la décrit, et garde le résultat (voir `test_client`).
pub async fn test_instances(state: &Arc<AppState>, id: &str) -> AppResult<Vec<Value>> {
    let space = state.space()?;
    let def = require(&space, id)?;
    let mut results = Vec::new();
    for instance in &def.instances {
        let args = json!({ "id": id, "instance": instance.id });
        let mut outcome = test_client(state, &args).await?;
        outcome["instance"] = json!(instance.id);
        results.push(outcome);
    }
    Ok(results)
}

/// Résultat d’un test en mots simples. Un test raté est un résultat, pas une erreur de commande : l’écran
/// l’affiche à côté du client.
pub(super) fn test_outcome(result: AppResult<Value>, path: &str, duration: u64) -> Value {
    match result {
        Ok(response) => {
            let status = response["status"].as_u64().unwrap_or_default();
            let reason = match status {
                200..=399 => Value::Null,
                401 => json!("refused"),
                403 => json!("forbidden"),
                404 | 405 => json!("notFound"),
                _ => json!("error"),
            };
            let message = match status {
                200..=399 => crate::kernel::i18n::fr(format!("Le service répond ({status}).")),
                401 | 403 => crate::kernel::i18n::fr(format!("Le service refuse l’authentification ({status}).")),
                // La racine d’une API est souvent vide : le service est joignable, mais rien n’a été vérifié.
                404 | 405 if path.is_empty() => crate::kernel::i18n::fr(format!(
                    "Le service est joignable mais n’a rien à la racine ({status}). Indiquer un chemin de test, \
                     par exemple /me, pour vérifier aussi l’authentification."
                )),
                _ => crate::kernel::i18n::fr(format!("Le service répond par une erreur ({status}).")),
            };
            json!({ "ok": status < 400, "status": status, "durationMs": duration, "message": message, "reason": reason })
        }
        Err(error) => {
            let reason = error.detail.as_ref().and_then(|detail| detail["reason"].as_str()).unwrap_or("error");
            json!({ "ok": false, "status": null, "durationMs": duration, "message": error.message, "reason": reason })
        }
    }
}
