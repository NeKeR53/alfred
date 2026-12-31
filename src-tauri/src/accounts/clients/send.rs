//! L’appel d’un compte : la seule sortie vers un service, sa réponse masquée et sa trace au journal.

use super::*;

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

/// Taille maximale d’une réponse : au-delà, la page recevrait plus qu’elle ne peut raisonnablement traiter.
pub(super) const MAX_BODY: usize = 20 * 1024 * 1024;

/// Un compte d’outil (`mqtt://`…) ne reçoit jamais de requête web : seul l’outil du module le joint.
pub(super) fn refuse_tool_account(client: &Client) -> AppResult<()> {
    if client.is_tool_account() {
        return Err(AppError::new(format!(
            "Le compte « {} » se joint par l’outil en ligne de commande du module, pas par une requête web.",
            client.label
        )));
    }
    Ok(())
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

impl Payload {
    /// Les en-têtes que ce corps impose à la requête.
    pub(super) fn set_headers(&self, headers: &mut HeaderMap) {
        match self {
            Payload::None => {}
            Payload::Bytes(_, kind) => {
                if let Some(kind) = kind {
                    headers.entry(CONTENT_TYPE).or_insert(HeaderValue::from_static(kind));
                }
            }
            Payload::Form(_) => {
                headers.entry(CONTENT_TYPE).or_insert(HeaderValue::from_static("application/x-www-form-urlencoded"));
            }
            Payload::File(file) => {
                if !headers.contains_key(CONTENT_TYPE) {
                    if let Ok(mime) = HeaderValue::from_str(&file.mime) {
                        headers.insert(CONTENT_TYPE, mime);
                    }
                }
                // Longueur annoncée : certains dépôts (Artifactory, Nexus) refusent un envoi par morceaux.
                headers.insert(CONTENT_LENGTH, HeaderValue::from(file.size));
            }
            // La frontière du formulaire est choisie par Alfred : un type posé par la fonction la contredirait.
            Payload::Multipart(_) => {
                headers.remove(CONTENT_TYPE);
            }
        }
    }
}

pub(super) fn body_error(error: BodyError) -> AppError {
    match error {
        BodyError::Unreadable(file, error) => AppError::new(format!("Le fichier « {} » n’a pas pu être lu : {error}", file.name)),
        BodyError::Mime(file) => AppError::new(format!("Type « {} » invalide pour « {} ».", file.mime, file.name)),
    }
}

pub(crate) async fn read_limited(response: &mut Reply, secrets: &[String], limit: usize) -> AppResult<Vec<u8>> {
    let too_large = || {
        AppError::new(format!(
            "Réponse trop volumineuse : plus de {} Mo. Pour un fichier, `client(id).download(...)` le range dans les fichiers du module.",
            limit / 1024 / 1024
        ))
    };
    if response.content_length().is_some_and(|length| length > limit as u64) {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| network_error(error, secrets))? {
        if bytes.len() + chunk.as_ref().len() > limit {
            return Err(too_large());
        }
        bytes.extend_from_slice(chunk.as_ref());
    }
    Ok(bytes)
}

/// Retire d’un contenu brut les secrets qui s’y trouvent tels quels (un binaire qui renverrait la requête en écho).
pub(crate) fn redact_bytes(bytes: &mut Vec<u8>, secrets: &[String]) {
    *bytes = crate::accounts::transport::Redactor::all(secrets, bytes);
}

/// En-têtes d’une réponse pour la fonction : secrets masqués, cookies retirés.
pub(crate) fn response_headers(response: &Reply, secrets: &[String]) -> Map<String, Value> {
    let mut received = Map::new();
    for (name, value) in response.headers() {
        // Alfred ne gère pas de session par cookie : une page n’a pas à en récolter.
        if name == SET_COOKIE {
            continue;
        }
        let text = redact(&String::from_utf8_lossy(value.as_bytes()), secrets);
        match received.get_mut(name.as_str()) {
            Some(Value::String(existing)) => {
                existing.push_str(", ");
                existing.push_str(&text);
            }
            _ => {
                received.insert(name.as_str().to_string(), Value::String(text));
            }
        }
    }
    received
}

/// Réponse reçue d’un compte, et les valeurs à masquer dans tout ce qui en sera lu.
pub(crate) struct Sent {
    pub response: Reply,
    pub secrets: Vec<String>,
}

/// Envoie la requête d’un compte et rend la réponse, corps non lu. C’est le **seul point de sortie** vers un
/// service : l’adresse est bornée à celle du compte (`build_url`), les en-têtes de la fonction sont filtrés,
/// l’authentification est posée en dernier, en natif, à chaque essai (un jeton refusé est redemandé une fois).
///
/// Point d’extension : un remplacement de références de secret dans les en-têtes, l’adresse ou le corps sortants
/// se ferait ici, entre `credential` et l’envoi, en ajoutant les valeurs remplacées à `secrets` pour qu’elles
/// soient masquées dans la réponse.
pub(crate) async fn send(state: &Arc<AppState>, client: &Client, call: &Call, profile: Profile) -> AppResult<Sent> {
    client.validate()?;
    refuse_tool_account(client)?;
    ensure_trusted(state, client)?;
    // Références de secret : jamais dans l’adresse ni les en-têtes ; un chemin scellé ne se lit que par une requête
    // ordinaire, dont `perform` scelle la réponse (un téléchargement, un flux, un WebSocket ou une réponse en base64
    // livreraient les valeurs en clair).
    crate::accounts::secret_refs::refuse_outside_body(&call.path, call.query.as_ref(), call.headers.as_ref())?;
    let sealed_rule = crate::accounts::secret_refs::matching_rule(client, &call.method, &call.path);
    if sealed_rule.is_some()
        && (profile != Profile::Request || call.handshake.is_some() || call.response_type == ResponseType::Base64)
    {
        return Err(AppError::new(format!(
            "« {} » est un chemin scellé du service « {} » : il se lit par une requête ordinaire (`client(id).get`), dont Alfred remplace les valeurs secrètes par des références.",
            call.path.split('?').next().unwrap_or_default(),
            client.label
        )));
    }
    let (substituted, placed) = substituted_payload(&call.payload, &call.sealed, sealed_rule, client)?;
    let payload = substituted.as_ref().unwrap_or(&call.payload);
    let reserved_param = client.auth.query_param.as_deref().filter(|_| client.auth.kind == AuthKind::ApiKey);
    // Sans adresse déclarée (`secretUrl`), l’adresse vient du trousseau à chaque essai.
    let url = match client.base() {
        Ok(base) => Ok(build_url(&base, &call.path, call.query.as_ref(), reserved_param)?),
        Err(error) => Err(error),
    };

    let invalid_header = |name: &str| AppError::new(format!("L’en-tête « {name} » n’est pas valide."));
    let mut headers = HeaderMap::new();
    for (name, value) in &client.headers {
        let header = HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid_header(name))?;
        headers.insert(header, HeaderValue::from_str(value).map_err(|_| invalid_header(name))?);
    }
    let api_header = client.auth.header.as_deref().filter(|_| client.auth.kind == AuthKind::ApiKey);
    for (name, value) in call.headers.iter().flatten() {
        let lower = name.to_ascii_lowercase();
        if RESERVED_HEADERS.contains(&lower.as_str())
            || lower.starts_with("sec-websocket-") && lower != "sec-websocket-protocol"
            || api_header.is_some_and(|header| header.eq_ignore_ascii_case(name))
        {
            return Err(AppError::new(format!(
                "L’en-tête « {name} » est fixé par Alfred : une page ne peut pas le définir."
            )));
        }
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(_) | Value::Bool(_) => value.to_string(),
            _ => return Err(invalid_header(name)),
        };
        let header = HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid_header(name))?;
        headers.insert(header, HeaderValue::from_str(&text).map_err(|_| invalid_header(name))?);
    }
    if let Some(key) = &call.handshake {
        use axum::http::header::{CONNECTION, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE};
        headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
        headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
        headers.insert(SEC_WEBSOCKET_VERSION, HeaderValue::from_static("13"));
        headers.insert(SEC_WEBSOCKET_KEY, HeaderValue::from_str(key).map_err(|_| invalid_header("Sec-WebSocket-Key"))?);
    }

    let http = adapter::shared(client.insecure_tls, profile)?;
    let mut stale: Option<String> = None;
    loop {
        let credential = credential(state, client, stale.as_deref()).await?;
        // `secretUrl` : l’adresse complète vient du trousseau ; le chemin y reste borné de la même façon.
        let mut target = match &credential.base {
            // La query de l’adresse secrète (souvent le jeton) est gardée devant celle de la requête.
            Some(base) => crate::accounts::sessions::secret_target(base, &call.path, call.query.as_ref())?,
            None => url.clone()?,
        };
        for (name, value) in &credential.query {
            target.query_pairs_mut().append_pair(name, value);
        }
        let mut sent = headers.clone();
        let mut request = http.draft(call.method.clone(), target);
        if call.handshake.is_some() {
            request = request.http11();
        }
        payload.set_headers(&mut sent);
        request = request.payload(payload).await.map_err(body_error)?;
        for (name, value) in &credential.headers {
            let mut value = HeaderValue::from_str(value).map_err(|_| {
                AppError::new(format!(
                    "Le secret du client « {} » contient des caractères qu’un en-tête HTTP n’accepte pas.",
                    client.label
                ))
            })?;
            value.set_sensitive(true);
            // Posé en dernier : rien de ce qui précède ne peut remplacer l’authentification.
            sent.insert(name.clone(), value);
        }
        let response = request.headers(sent).send().await.map_err(|error| network_error(error, &credential.secrets))?;
        // OpenBao refuse un jeton de session révoqué ou perdu par 403 (« permission denied »), pas par 401.
        let refused = response.status() == StatusCode::UNAUTHORIZED
            || (response.status() == StatusCode::FORBIDDEN && client.auth.kind == AuthKind::Session);
        if refused && stale.is_none() && credential.renewable.is_some() {
            // Jeton refusé avant l’heure (révoqué, horloge décalée) : on en redemande un, une seule fois.
            stale = credential.renewable;
            continue;
        }
        let mut secrets = credential.secrets;
        secrets.extend(placed.iter().cloned());
        let response = follow_redirects(&http, client, &call.method, response, &secrets).await?;
        return Ok(Sent { response, secrets });
    }
}

/// Plus longue chaîne de redirections vers d’autres hôtes suivie pour une requête.
pub(super) const MAX_FOREIGN_REDIRECTS: usize = 5;

/// Suit une redirection vers un hôte de `redirectHosts` (lecture seulement). Chaque saut part nu : ni
/// authentification, ni en-têtes du client ou de la fonction, ni corps. Une adresse qui contient un secret du compte
/// n’est pas suivie ; la redirection est alors rendue telle quelle, comme une redirection vers un hôte non déclaré.
pub(super) async fn follow_redirects(
    http: &Http,
    client: &Client,
    method: &Method,
    mut response: Reply,
    secrets: &[String],
) -> AppResult<Reply> {
    if client.redirect_hosts.is_empty() || !(method == Method::GET || method == Method::HEAD) {
        return Ok(response);
    }
    for _ in 0..MAX_FOREIGN_REDIRECTS {
        if !response.status().is_redirection() {
            break;
        }
        let Some(next) = response
            .headers()
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|location| response.url().join(location).ok())
        else {
            break;
        };
        let leaks = secrets.iter().any(|secret| !secret.is_empty() && next.as_str().contains(secret.as_str()));
        if leaks || !redirect_allowed(&client.redirect_hosts, response.url(), &next) {
            break;
        }
        response = http.draft(method.clone(), next).send().await.map_err(|error| network_error(error, secrets))?;
    }
    Ok(response)
}

/// Corps dont les références de secret ont été remplacées (requête `sealed: true` vers un chemin scellé du même
/// service), et les valeurs placées ; `None` quand le corps n’en porte pas. Refusé partout ailleurs.
pub(super) fn substituted_payload(
    payload: &Payload,
    sealed: &crate::accounts::secret_refs::SealedUse,
    rule: Option<&SealedRule>,
    client: &Client,
) -> AppResult<(Option<Payload>, Vec<String>)> {
    use crate::accounts::secret_refs::{refuse_in_text, substitute_body, substitute_pairs};
    Ok(match payload {
        Payload::Bytes(bytes, kind) => match substitute_body(bytes, kind.is_some(), sealed, rule, client)? {
            Some((bytes, placed)) => (Some(Payload::Bytes(bytes, *kind)), placed),
            None => (None, Vec::new()),
        },
        Payload::Form(pairs) => match substitute_pairs(pairs, sealed, rule, client)? {
            Some((pairs, placed)) => (Some(Payload::Form(pairs)), placed),
            None => (None, Vec::new()),
        },
        Payload::Multipart(parts) => {
            for (name, value) in parts {
                refuse_in_text(name)?;
                if let MultipartValue::Text(text) = value {
                    refuse_in_text(text)?;
                }
            }
            (None, Vec::new())
        }
        Payload::None | Payload::File(_) => (None, Vec::new()),
    })
}

/// Exécute la requête d’un client et renvoie `{status, ok, headers, body}`.
pub(super) async fn perform(state: &Arc<AppState>, client: &Client, call: &Call) -> AppResult<Value> {
    let Sent { mut response, secrets } = send(state, client, call, Profile::Request).await?;
    let status = response.status();
    let received = response_headers(&response, &secrets);
    let body = match call.response_type {
        ResponseType::Base64 => {
            let mut bytes = read_limited(&mut response, &secrets, MAX_BASE64).await?;
            redact_bytes(&mut bytes, &secrets);
            Value::String(base64::engine::general_purpose::STANDARD.encode(bytes))
        }
        kind => {
            let is_json = kind == ResponseType::Auto
                && received.get("content-type").and_then(Value::as_str).is_some_and(|kind| kind.contains("json"));
            let bytes = read_limited(&mut response, &secrets, MAX_BODY).await?;
            // Un service qui renvoie la requête en écho ne doit pas livrer le secret à la page.
            let text = redact(&String::from_utf8_lossy(&bytes), &secrets);
            match serde_json::from_str::<Value>(&text) {
                Ok(value) if is_json => value,
                _ => Value::String(text),
            }
        }
    };
    // Chemin scellé : les champs déclarés ne repartent que sous forme de références, et leurs valeurs sont masquées
    // dans le reste de la réponse (un champ non déclaré, un en-tête qui les répéterait).
    let (body, received) = match crate::accounts::secret_refs::matching_rule(client, &call.method, &call.path) {
        Some(rule) => {
            let (body, values) = crate::accounts::secret_refs::seal_body(body, rule, &call.sealed.module, client);
            let text = redact(&body.to_string(), &values);
            let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
            let received: Map<String, Value> = received
                .into_iter()
                .map(|(name, value)| (name, Value::String(redact(&crate::accounts::secret_refs::value_text(&value), &values))))
                .collect();
            (body, received)
        }
        None => (body, received),
    };
    Ok(json!({ "status": status.as_u16(), "ok": status.is_success(), "headers": received, "body": body }))
}

/// Issue d’une requête pour le journal : le statut HTTP s’il y en a un, et le texte du résumé.
pub(crate) fn outcome_of(result: &AppResult<Value>) -> (Option<u64>, String) {
    match result {
        Ok(value) => match value.get("status").and_then(Value::as_u64) {
            Some(status) => (Some(status), status.to_string()),
            None => (None, crate::kernel::i18n::fr("échec").to_string()),
        },
        Err(error) => (None, crate::kernel::i18n::fr(format!("échec : {}", error.message))),
    }
}

/// Trace d’une requête au journal : qui, quoi, combien de temps. Ni paramètres, ni en-têtes, ni corps.
pub(crate) fn journal(
    state: &AppState,
    space: &Space,
    client: &Client,
    call: &Call,
    requester: (&str, &str),
    started: Instant,
    (status, outcome): (Option<u64>, String),
) {
    let duration = started.elapsed().as_millis() as u64;
    let path: String = call.path.split('?').next().unwrap_or_default().chars().take(200).collect();
    let path = if path.is_empty() { "/".to_string() } else { path };
    let verb = if call.handshake.is_some() { "WS" } else { call.method.as_str() };
    // À la lecture, chaque côté de « → » se traduit (`i18n`) : la requête reste telle quelle, son résultat change.
    let summary = format!("{verb} {path} → {outcome}");
    let detail =
        json!({ "requester": requester.1, "requesterKind": requester.0, "durationMs": duration, "status": status });
    let root = space.root.to_string_lossy();
    let entry = JournalEntry {
        space: &root,
        kind: "client",
        subject: &client.id,
        status: if status.is_some_and(|status| status < 400) { "ok" } else { "error" },
        duration_ms: Some(duration),
        summary: &summary,
        detail: Some(&detail),
    };
    if crate::kernel::listening_pass::hold(&entry) {
        return;
    }
    // Un journal indisponible ne fait pas échouer la requête qui, elle, a eu lieu.
    let recorded =
        state.app_db.lock().map_err(|_| ()).and_then(|db| app_db::record_journal(&db, &entry).map_err(|_| ()));
    if recorded.is_err() {
        log::warn!("journal indisponible pour la requête du client {}", client.id);
    }
}
