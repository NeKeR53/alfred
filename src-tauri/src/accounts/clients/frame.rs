//! Les commandes d’un cadre (page ou fonction) sur un client.

use std::sync::Arc;
use std::time::Instant;

use axum::http::Method;
use serde_json::{json, Value};

use super::{Granted, ResponseType, chosen_account, grant_call, journal, outcome_of, perform, resolve};
use crate::accounts::api::PageFeeds;
use crate::accounts::permissions::Subject;
use crate::kernel::error::{arg, opt_arg, AppResult};
use crate::kernel::state::AppState;

pub(super) async fn frame_request(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let granted = grant_call(state, args, None).await?;
    let Granted { space, subject, client, call } = &granted;
    let name: String = arg(args, "client")?;
    // Cache demandé par la requête (`cache`, en secondes) ou par le besoin du module : lectures seulement.
    let ttl = match opt_arg::<u64>(args, "cache")? {
        Some(ttl) => ttl,
        None => space
            .module(&subject.module)
            .ok()
            .and_then(|manifest| manifest.clients.iter().find(|need| need.id == name).and_then(|need| need.cache))
            .unwrap_or(0),
    }
    .min(crate::accounts::client_cache::MAX_TTL);
    // Une réponse scellée ne se garde pas : ses références expirent en cinq minutes.
    let sealed = crate::accounts::secret_refs::matching_rule(client, &call.method, &call.path).is_some();
    let cache_key = (ttl > 0 && !sealed && matches!(call.method, Method::GET | Method::HEAD)).then(|| {
        let fingerprint = format!("{}#{}", serde_json::to_string(&client).unwrap_or_default(), client.instance);
        // Un contenu rendu en base64 n’est pas la même réponse que son texte.
        let path = match call.response_type {
            ResponseType::Auto => call.path.clone(),
            kind => format!("{}#{kind:?}", call.path),
        };
        crate::accounts::client_cache::key(
            &subject.module,
            &fingerprint,
            call.method.as_str(),
            &path,
            call.query.as_ref(),
            call.headers.as_ref(),
        )
    });
    let requester = granted.requester();
    let started = Instant::now();
    if let Some(key) = &cache_key {
        // Un cache illisible ne prive pas de la donnée : la lecture part vers le service.
        let kept = crate::accounts::client_cache::get(space, key).unwrap_or_else(|error| {
            log::error!("cache du client {} : {}", client.id, error.message);
            None
        });
        if let Some(cached) = kept {
            let status = cached.get("status").and_then(Value::as_u64);
            journal(state, space, client, call, requester, started, (status, crate::kernel::i18n::fr("réponse en cache").to_string()));
            return Ok(cached);
        }
    }
    // Lectures du cœur : une lecture rejoint la même lecture en vol ; une écriture prévient les coquilles
    // (`clients:changed`), qui font relire les états affichés du module.
    let account = crate::accounts::client_reads::Account {
        space: space.root.to_string_lossy().to_string(),
        client: client.id.clone(),
        instance: client.instance.clone(),
    };
    let result = if crate::accounts::client_reads::is_read(&call.method) && !sealed {
        let path = match call.response_type {
            ResponseType::Auto => call.path.clone(),
            kind => format!("{}#{kind:?}", call.path),
        };
        let fingerprint = serde_json::to_string(&client).unwrap_or_default();
        let shared_key = crate::accounts::client_reads::key(
            &account,
            &fingerprint,
            call.method.as_str(),
            &path,
            call.query.as_ref(),
            call.headers.as_ref(),
        );
        let (result, source) = crate::accounts::client_reads::read(&shared_key, || perform(state, client, call)).await;
        let outcome = match source {
            crate::accounts::client_reads::Source::Fetched => outcome_of(&result),
            crate::accounts::client_reads::Source::Joined => {
                (outcome_of(&result).0, crate::kernel::i18n::fr("réponse partagée (même lecture en cours)").to_string())
            }
        };
        journal(state, space, client, call, requester, started, outcome);
        result
    } else {
        let result = perform(state, client, call).await;
        journal(state, space, client, call, requester, started, outcome_of(&result));
        if !crate::accounts::client_reads::is_read(&call.method) {
            state.port::<dyn PageFeeds>().client_changed(state, space, &subject.module, &subject.reference, &account.client, &account.instance);
        }
        result
    };
    if let (Some(key), Ok(response)) = (&cache_key, &result) {
        if let Err(error) = crate::accounts::client_cache::put(space, key, &subject.module, &client.id, ttl, response) {
            log::error!("cache du client {} : {}", client.id, error.message);
        }
    }
    result
}

/// Oublie les réponses gardées d’un client pour le module qui le demande.
pub(super) fn frame_clear_cache(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "client")?;
    let space = state.space()?;
    let def = resolve(&space, &subject.module, &name)?;
    let cleared = crate::accounts::client_cache::clear(&space, &subject.module, &def.id)?;
    Ok(json!({ "cleared": cleared }))
}

/// Instances d’un client, pour qu’une page propose de choisir : identifiant et nom seulement, jamais l’adresse ni
/// l’entrée du coffre.
pub(crate) fn frame_instances(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "client")?;
    let def = resolve(&state.space()?, &subject.module, &name)?;
    Ok(Value::Array(
        def.instances
            .iter()
            .enumerate()
            .map(|(index, instance)| {
                json!({ "id": instance.id, "label": instance.display_label(), "default": index == 0 })
            })
            .collect(),
    ))
}

/// Paramètres non secrets du compte que viserait une requête (`client(id, { instance }).params()`) : même choix du
/// compte que pour une requête, sans accord à demander puisque rien ne part vers le service ni ne sort du coffre.
pub(super) fn frame_params(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "client")?;
    let space = state.space()?;
    let instance = opt_arg::<String>(args, "instance")?
        .or_else(|| subject.accounts.get(&name).cloned())
        .or_else(|| subject.instance.clone());
    let (def, instance, _) = chosen_account(&space, &subject.module, &name, instance)?;
    let client = def.effective(instance.as_deref())?;
    Ok(json!({ "instance": client.instance, "params": client.params }))
}
