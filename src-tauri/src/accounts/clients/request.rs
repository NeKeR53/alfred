//! Ce qu’une fonction demande à un compte : la requête lue de ses arguments, et l’accord d’y répondre.

use super::*;

/// Requête d’une fonction vers un compte, lue de ses arguments. Le transport (`transport.rs`) s’en sert aussi pour
/// les téléchargements, les flux et les WebSocket.
pub(crate) struct Call {
    pub method: Method,
    pub path: String,
    pub query: Option<Map<String, Value>>,
    pub headers: Option<Map<String, Value>>,
    pub payload: Payload,
    pub response_type: ResponseType,
    /// Clé de la poignée de main d’un WebSocket (`Sec-WebSocket-Key`) : la requête demande alors le passage au
    /// protocole WebSocket, en HTTP/1.1.
    pub handshake: Option<String>,
    /// Module de la fonction et accord explicite (`sealed: true`) pour que les références de secret du corps soient
    /// remplacées par leurs valeurs (voir `secret_refs`). Par défaut : aucune référence acceptée.
    pub sealed: crate::accounts::secret_refs::SealedUse,
}

/// Forme sous laquelle la réponse est rendue à la fonction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ResponseType {
    /// JSON décodé si la réponse en est, sinon le texte.
    Auto,
    /// Le texte, même si c’est du JSON.
    Text,
    /// Le contenu brut en base64, pour un petit binaire (`MAX_BASE64` au plus).
    Base64,
}

impl ResponseType {
    pub(super) fn parse(name: Option<&str>) -> AppResult<Self> {
        match name.unwrap_or("auto") {
            "auto" | "json" => Ok(Self::Auto),
            "text" => Ok(Self::Text),
            "base64" => Ok(Self::Base64),
            other => Err(AppError::new(format!(
                "`responseType` « {other} » inconnu : « auto », « text » ou « base64 » (pour un gros fichier, `download`)."
            ))),
        }
    }
}

/// Plus gros contenu rendu en base64 (`responseType: "base64"`) : au-delà, `download` le range dans les fichiers.
pub(crate) const MAX_BASE64: usize = 5 * 1024 * 1024;

/// Plus gros fichier envoyé (`file`, partie d’un `multipart`) ou téléchargé (`download`).
pub(crate) const MAX_TRANSFER: u64 = 2 * 1024 * 1024 * 1024;

/// Corps d’une requête. Un fichier est désigné par l’identifiant d’un fichier du module : la fonction ne nomme jamais
/// un chemin du disque, et un module n’envoie que ses propres fichiers.
pub(crate) enum Payload {
    None,
    /// JSON (`body` objet) ou texte (`body` chaîne), avec le type posé à défaut d’en-tête.
    Bytes(Vec<u8>, Option<&'static str>),
    /// `form` : formulaire `application/x-www-form-urlencoded`.
    Form(Vec<(String, String)>),
    /// `file` : un fichier du module, envoyé tel quel (dépôt d’un artefact par `PUT`).
    File(FilePart),
    /// `multipart` : formulaire `multipart/form-data` (pièces jointes).
    Multipart(Vec<(String, MultipartValue)>),
}

pub(crate) struct FilePart {
    pub path: PathBuf,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

pub(crate) enum MultipartValue {
    Text(String),
    File(FilePart),
}

pub(super) fn module_file(data: &dyn ModuleFiles, space: &Space, module: &str, id: &str, filename: Option<String>, mime: Option<String>) -> AppResult<FilePart> {
    let info = data.file(space, module, id)?;
    if info.size > MAX_TRANSFER {
        return Err(AppError::new("Fichier trop gros pour être envoyé : 2 Go au plus."));
    }
    Ok(FilePart {
        path: data.file_path(space, module, id)?,
        name: filename.filter(|name| !name.trim().is_empty()).unwrap_or(info.name),
        mime: mime.filter(|mime| !mime.trim().is_empty()).unwrap_or(info.mime),
        size: info.size,
    })
}

pub(super) fn scalar_text(value: &Value, what: &str) -> AppResult<String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(_) | Value::Bool(_) => Ok(value.to_string()),
        _ => Err(AppError::new(format!("{what} : texte, nombre ou booléen attendu."))),
    }
}

/// Corps décrit par les arguments : `body`, `form`, `multipart` ou `file`, un seul à la fois.
pub(crate) fn payload_of(state: &AppState, space: &Space, module: &str, args: &Value) -> AppResult<Payload> {
    let given: Vec<&str> = ["body", "form", "multipart", "file"]
        .into_iter()
        .filter(|name| args.get(*name).is_some_and(|value| !value.is_null()))
        .collect();
    if given.len() > 1 {
        return Err(AppError::new(format!(
            "Un seul corps par requête : `{}` sont donnés ensemble.",
            given.join("` et `")
        )));
    }
    let data = state.port::<dyn ModuleFiles>();
    Ok(match given.first().copied() {
        None => Payload::None,
        Some("body") => match &args["body"] {
            Value::String(text) => Payload::Bytes(text.clone().into_bytes(), None),
            value => Payload::Bytes(serde_json::to_vec(value)?, Some("application/json")),
        },
        Some("form") => {
            let fields = object(args, "form")?.into_iter().flatten();
            let pairs = fields
                .filter(|(_, value)| !value.is_null())
                .map(|(name, value)| Ok((name.clone(), scalar_text(value, &crate::kernel::i18n::fr(format!("Champ « {name} » du formulaire")))?)))
                .collect::<AppResult<Vec<_>>>()?;
            Payload::Form(pairs)
        }
        Some("file") => Payload::File(module_file(data.as_ref(), space, module, &arg::<String>(args, "file")?, None, None)?),
        _ => {
            let Some(parts) = args["multipart"].as_array() else {
                return Err(AppError::new("`multipart` : une liste de parties `{ name, value }` ou `{ name, file }` est attendue."));
            };
            let mut values = Vec::new();
            let mut total = 0u64;
            for part in parts {
                let name = part.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).ok_or_else(|| {
                    AppError::new("Chaque partie de `multipart` a un `name`.")
                })?;
                let value = match (part.get("file").and_then(Value::as_str), part.get("value")) {
                    (Some(id), _) => {
                        let filename = part.get("filename").and_then(Value::as_str).map(str::to_string);
                        let mime = part.get("mime").and_then(Value::as_str).map(str::to_string);
                        let file = module_file(data.as_ref(), space, module, id, filename, mime)?;
                        total += file.size;
                        MultipartValue::File(file)
                    }
                    (None, Some(value)) if !value.is_null() => {
                        MultipartValue::Text(scalar_text(value, &format!("Partie « {name} »"))?)
                    }
                    _ => {
                        return Err(AppError::new(format!(
                            "La partie « {name} » de `multipart` porte `value` (texte) ou `file` (identifiant d’un fichier du module)."
                        )))
                    }
                };
                values.push((name.to_string(), value));
            }
            if total > MAX_TRANSFER {
                return Err(AppError::new("Envoi trop gros : 2 Go au plus pour tous les fichiers."));
            }
            Payload::Multipart(values)
        }
    })
}

pub(super) fn method_of(name: Option<&str>) -> AppResult<Method> {
    match name.unwrap_or("GET").to_ascii_uppercase().as_str() {
        "GET" => Ok(Method::GET),
        "POST" => Ok(Method::POST),
        "PUT" => Ok(Method::PUT),
        "PATCH" => Ok(Method::PATCH),
        "DELETE" => Ok(Method::DELETE),
        "HEAD" => Ok(Method::HEAD),
        other => Err(AppError::new(format!("Méthode HTTP non prise en charge : {other}."))),
    }
}

pub(super) fn object<'a>(args: &'a Value, name: &str) -> AppResult<Option<&'a Map<String, Value>>> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(fields)) => Ok(Some(fields)),
        Some(_) => Err(AppError::new(format!("Argument « {name} » invalide : un objet est attendu."))),
    }
}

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
