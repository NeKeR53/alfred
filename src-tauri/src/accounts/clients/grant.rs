//! L’accord de répondre à une fonction : son compte et sa requête, une fois toutes les vérifications passées.

use std::sync::Arc;
use std::time::Instant;

use axum::http::Method;
use axum::http::header::AUTHORIZATION;
use serde_json::Value;
use url::Url;

use super::{
    canonical_url, chosen_account, credential, dependency_reference, ensure_trusted, fill_params, journal, method_of,
    object, outcome_of, payload_of, secret_of, AuthKind, Call, Client, ResponseType,
};
use crate::accounts::api::ExampleData;
use crate::accounts::permissions::{self, Subject};
use crate::accounts::vault;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;

/// Appel accordé : la fonction, son compte et sa requête, une fois toutes les vérifications passées.
pub(crate) struct Granted {
    pub space: Space,
    pub subject: Subject,
    pub client: Client,
    pub call: Call,
}

impl Granted {
    pub fn requester(&self) -> (&str, &str) {
        (self.subject.kind.as_str(), self.subject.reference.as_str())
    }
}

/// Compte `instance` du besoin `need`, résolu pour l’outil en ligne de commande `tool` (`module_cli`) : mêmes contrôles
/// qu’une requête (compte complet, validé, hors mode exemple). L’accord demandé est le sien, et pas celui des
/// requêtes : un programme qui reçoit un secret peut l’envoyer ailleurs qu’à l’adresse du compte.
pub(crate) async fn tool_account(
    state: &Arc<AppState>,
    subject: &Subject,
    need: &str,
    instance: &str,
    tool: &str,
) -> AppResult<crate::accounts::cli_account::Account> {
    if subject.examples || state.port::<dyn ExampleData>().on(state, &subject.module) {
        return Err(state.port::<dyn ExampleData>().refusal(need));
    }
    let space = state.space()?;
    let (def, instance, _) = chosen_account(&space, &subject.module, need, Some(instance.to_string()))?;
    let client = def.effective(instance.as_deref())?;
    client.validate()?;
    ensure_trusted(state, &client)?;
    let kind = client.auth.kind;
    if kind != AuthKind::None {
        let label = crate::kernel::i18n::tr(&format!(
            "l’usage des comptes du client {} (« {} ») par le programme « {tool} », qui en reçoit les secrets",
            def.label, client.id
        ));
        permissions::ensure(state, subject, &format!("cli-account:{tool}:{}", client.id), &label).await?;
    }
    let credential = credential(state, &client, None).await?;
    let mut account = crate::accounts::cli_account::Account {
        reference: format!("{}/{}", client.id, client.instance),
        url: credential.base.as_ref().map_or(client.base_url.as_str(), Url::as_str).trim_end_matches('/').to_string(),
        token: credential.renewable.unwrap_or_default(),
        known_params: def.methods.iter().flat_map(|method| &method.params).map(|param| param.id.clone()).collect(),
        insecure_tls: client.insecure_tls,
        secrets: credential.secrets,
        ..Default::default()
    };
    for (name, value) in credential.headers {
        // `HeaderName` est en minuscules : l’écriture usuelle, pour un outil qui la montre.
        let name = match &client.auth.header {
            Some(header) if kind == AuthKind::ApiKey => header.clone(),
            _ if name == AUTHORIZATION => "Authorization".to_string(),
            _ => name.to_string(),
        };
        account.secrets.push(value.clone());
        account.headers.push((name, value));
    }
    if matches!(kind, AuthKind::Bearer | AuthKind::ApiKey) {
        let (_, secret) = secret_of(state, &client).await?;
        account.token = vault::field(secret.as_ref(), "value").unwrap_or_default().to_string();
    }
    if matches!(kind, AuthKind::Basic | AuthKind::Session) {
        let (entry, secret) = secret_of(state, &client).await?;
        account.username = entry.meta_text("username").unwrap_or_default().to_string();
        account.password = vault::field(secret.as_ref(), "password").unwrap_or_default().to_string();
    }
    account.secrets.extend([account.token.clone(), account.password.clone()]);
    // Les plus longues d’abord : une valeur contenue dans une autre n’en laisse pas un morceau en clair.
    account.secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    account.secrets.dedup();
    account.params = client.params;
    Ok(account)
}

/// Vérifications communes à tout appel d’un compte (requête, téléchargement, flux, WebSocket) : seule une fonction
/// appelle, jamais en mode exemple ; le compte est celui de la page ou celui nommé ; il est validé et accordé. Un
/// refus est noté au journal.
pub(crate) async fn grant_call(state: &Arc<AppState>, args: &Value, method: Option<Method>) -> AppResult<Granted> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "client")?;
    // Cloisonnement : un service ne se joint que par une fonction de son connecteur. Une page ou un panneau appelle
    // la fonction (`functions.call`), jamais le client lui-même.
    if subject.kind != "function" {
        return Err(AppError::new(format!(
            "Une page n’appelle pas un client directement : « {name} » se joint par une fonction du connecteur du \
             module (`declare_function`), que la page appelle avec `functions.call(\"{}/<fonction>\", …)`.",
            dependency_reference(&name).map(|(module, _)| module.to_string()).unwrap_or_else(|| subject.module.clone())
        )));
    }
    // Données d’exemple : rien ne part vers un service, quoi que tente la fonction (indicateur fixé par la coquille,
    // ou module réglé en mode exemple).
    if subject.examples || state.port::<dyn ExampleData>().on(state, &subject.module) {
        return Err(state.port::<dyn ExampleData>().refusal(&name));
    }
    let space = state.space()?;
    // Une fonction appelée depuis une page appelle le compte que la page a choisi pour ce besoin, sauf si elle en
    // nomme un autre ; à défaut, l’instance de la page, puis celle par défaut.
    let instance = opt_arg::<String>(args, "instance")?
        .or_else(|| subject.accounts.get(&name).cloned())
        .or_else(|| subject.instance.clone());
    let (def, instance, borrowed) = chosen_account(&space, &subject.module, &name, instance)?;
    let client = def.effective(instance.as_deref())?;
    let call = Call {
        method: match method {
            Some(method) => method,
            None => method_of(opt_arg::<String>(args, "method")?.as_deref())?,
        },
        // `{realm}`, `{mount}`… : les paramètres du compte, encodés comme un segment.
        path: fill_params(&arg::<String>(args, "path")?, &client.params),
        query: object(args, "query")?.cloned(),
        headers: object(args, "headers")?.cloned(),
        payload: payload_of(state, &space, &subject.module, args)?,
        response_type: ResponseType::parse(opt_arg::<String>(args, "responseType")?.as_deref())?,
        handshake: None,
        sealed: crate::accounts::secret_refs::SealedUse {
            module: subject.module.clone(),
            substitute: opt_arg::<bool>(args, "sealed")?.unwrap_or(false),
        },
    };
    let requester = (subject.kind.as_str(), subject.reference.as_str());
    let started = Instant::now();
    // Un client à valider est refusé avant même de demander l’accord : on ne fait pas autoriser à l’utilisateur
    // un client dont il n’a pas vu l’adresse.
    if let Err(error) = ensure_trusted(state, &client) {
        journal(state, &space, &client, &call, requester, started, outcome_of(&Err(error.clone())));
        return Err(error);
    }
    // L’accord vaut pour le client et toutes ses instances : la question montre donc chacune de leurs adresses.
    let resource = format!("client:{}", client.id);
    let addresses: Vec<String> = def
        .instances
        .iter()
        .filter_map(|instance| def.resolve_instance(instance).ok())
        .map(|resolved| canonical_url(&resolved.base_url, true))
        .collect();
    // Le libellé n’est pas dans l’empreinte validée : la question montre aussi l’identifiant et l’adresse validés.
    let label = crate::kernel::i18n::tr(&format!("le client {} (« {} », {})", def.label, client.id, addresses.join(", ")));
    // Le client d’une dépendance a été annoncé à l’installation ou déclaré dans `requires` : pas de question.
    let through_dependency = dependency_reference(&name).is_some() && !borrowed;
    let allowed =
        if through_dependency { Ok(()) } else { permissions::ensure(state, &subject, &resource, &label).await };
    if let Err(error) = allowed {
        // Un refus est une tentative d’accès : elle doit se retrouver au journal comme une requête.
        journal(state, &space, &client, &call, requester, started, (None, crate::kernel::i18n::fr("accès refusé").to_string()));
        return Err(error);
    }
    Ok(Granted { space, subject, client, call })
}
