//! Les commandes de Réglages › Modèles : l’état de chaque capacité, l’enregistrement d’un choix, l’essai d’un service.

use super::*;
use crate::ai::adapters::service_http::Body;

/// État local d’une capacité : le modèle téléchargé par Alfred, s’il en a un.
pub(super) fn local_status(state: &AppState, capability: Capability) -> Value {
    let model = match capability {
        Capability::Embeddings => Some(state.port::<dyn Embeddings>().status(state)),
        Capability::Ocr => Some(state.port::<dyn Documents>().ocr_status(state)),
        Capability::Decisions => Some(crate::ai::decisions::model_status(state)),
        _ => None,
    };
    json!({
        "available": capability.has_local(),
        "ready": local_ready(state, capability),
        "status": model.as_ref().map(|model| model["status"].clone()).unwrap_or(Value::Null),
        "sizeMb": model.as_ref().map(|model| model["sizeMb"].clone()).unwrap_or(Value::Null),
        "model": model.as_ref().map(|model| model["model"].clone()).unwrap_or(Value::Null),
    })
}

/// Le mode d’un choix tel que l’écran le nomme : `default` pour « suit le niveau au-dessus ».
pub(super) fn shown_mode(stored: &Stored) -> &str {
    match stored.mode() {
        "auto" => "default",
        mode => mode,
    }
}

/// Ce que donne le réglage de la fonctionnalité, tel que l’écran le montre. Réglage par défaut jamais touché (`auto`)
/// et pas de service d’Alfred pour cette fonctionnalité, ou places reprises (`here`) : le défaut est cet ordinateur,
/// comme l’écran le dit ; la fonctionnalité qui le suit n’est pas « à configurer ».
pub(super) fn decide_shown(state: &AppState, capability: Capability) -> (Option<Provider>, &'static str) {
    let (decided, via) = decide_global(state, capability).unwrap_or((None, "none"));
    let is = |scope: &Scope, mode: &str| read_stored(state, scope).is_ok_and(|stored| stored.mode() == mode);
    let nobody_chose = || is(&Scope::Global(capability), "auto") && (is(&Scope::Default, "here") || (via == "service" && is(&Scope::Default, "auto")));
    if decided.is_none() && capability.has_local() && nobody_chose() {
        return (Some(Provider::Local), "default");
    }
    (decided, via)
}

/// Le nom du modèle local d’une fonctionnalité (celui choisi, même s’il manque encore), pour le dire à l’écran.
pub fn local_model_label(state: &AppState, capability: Capability) -> Option<String> {
    match capability {
        Capability::Transcription => {
            let dictation = state.port::<dyn Dictation>();
            let wanted = crate::ai::ai_local::read_wanted(state, capability)
                .and_then(|id| dictation.model(&id).map(|level| level.label.to_string()));
            wanted.or_else(|| dictation.choice(state).ok().map(|choice| choice.label))
        }
        _ => local_status(state, capability)["model"].as_str().map(str::to_string),
    }
}

pub(super) fn status_of(state: &AppState, capability: Capability, stored: &Stored, has_key: bool) -> Value {
    let remote = stored.remote.clone().unwrap_or_default();
    let (decided, via) = decide_shown(state, capability);
    let effective = decided.clone().unwrap_or(Provider::Local);
    let offered = service(state).and_then(|config| config.model(capability).map(|model| (config.display_name(), model.to_string())));
    json!({
        "capability": capability.id(),
        "label": capability.label(),
        "mode": shown_mode(stored),
        "baseUrl": remote.base_url,
        "model": remote.model,
        "voice": remote.voice,
        "defaultModel": stored.default_model,
        "format": "openai",
        "hasKey": has_key,
        // La clé est commune aux fonctionnalités chez ce fournisseur : la changer ici la change pour toutes.
        "sharedKey": stored.remote.as_ref().is_some_and(|remote| remote.shared_key),
        "effective": effective.kind(),
        // Ce qui décide (`capability`, `default`, `service`) ; `complete` faux : l’API choisie n’est pas complète.
        "via": via,
        "complete": decided.is_some(),
        "effectiveHost": effective.remote().map(RemoteProvider::host),
        "effectiveModel": effective.remote().map(|remote| remote.model.clone()),
        "service": offered.as_ref().map(|(name, model)| json!({ "name": name, "model": model, "ready": matches!(effective, Provider::Managed(_)) })),
        "local": local_status(state, capability),
    })
}

/// Le réglage par défaut : son mode et son fournisseur d’API (jamais la clé).
pub(super) fn default_status(state: &AppState) -> AppResult<Value> {
    let stored = read_stored(state, &Scope::Default)?;
    let remote = stored.remote.clone().unwrap_or_default();
    let has_key = key_for(state, &Scope::Default, &remote.base_url)?.is_some();
    let service = service(state).map(|config| config.display_name());
    // `auto` : le service d’Alfred s’il existe (montré comme une API), sinon cet ordinateur.
    let effective = match stored.mode() {
        "auto" if service.is_some() => "managed",
        "auto" | "here" => "local",
        mode => mode,
    };
    Ok(json!({
        "mode": if stored.mode() == "here" { "local" } else { stored.mode() },
        "effective": effective,
        "baseUrl": remote.base_url,
        "host": (!remote.base_url.is_empty()).then(|| crate::ai::model_files::host(&remote.base_url)),
        "hasKey": has_key,
    }))
}

/// État de toutes les capacités, pour Réglages : jamais la valeur d’une clé, seulement sa présence. Le trousseau
/// est lu en une fois, hors du fil asynchrone.
pub(super) async fn providers(state: &Arc<AppState>) -> AppResult<Value> {
    let state = state.clone();
    blocking(move || {
        let list = Capability::ALL
            .into_iter()
            .map(|capability| {
                let scope = Scope::Global(capability);
                let stored = read_stored(&state, &scope)?;
                let url = stored.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default();
                Ok(status_of(&state, capability, &stored, choice_key(&state, &scope, stored.remote.as_ref(), &url)?.is_some()))
            })
            .collect::<AppResult<Vec<Value>>>()?;
        let service = service(&state).map(|config| json!({ "name": config.display_name(), "host": crate::ai::model_files::host(&config.base_url) }));
        Ok(json!({ "providers": list, "service": service, "default": default_status(&state)? }))
    })
    .await
}

/// Enregistre le choix d’une fonctionnalité (`capability`), ou le réglage par défaut (`capability: "default"`) :
/// `default` (suivre le niveau au-dessus), `local`, `remote` (`remote: { baseUrl, model, voice }`) ou `managed`.
pub(super) async fn set_provider(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let id: String = arg(args, "capability")?;
    let capability = if id == "default" { None } else { Some(Capability::parse(&id)?) };
    let (worker, args) = (state.clone(), args.clone());
    let status = blocking(move || match capability {
        None => {
            save_choice(&worker, &Scope::Default, &args)?;
            default_status(&worker)
        }
        Some(capability) => {
            let scope = Scope::Global(capability);
            save_choice(&worker, &scope, &args)?;
            let stored = read_stored(&worker, &scope)?;
            let url = stored.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default();
            Ok(status_of(&worker, capability, &stored, choice_key(&worker, &scope, stored.remote.as_ref(), &url)?.is_some()))
        }
    })
    .await?;
    match capability {
        Some(capability) => changed(state, capability).await,
        // Le réglage par défaut touche toutes les fonctionnalités qui le suivent.
        None => {
            for capability in Capability::ALL {
                changed(state, capability).await;
            }
        }
    }
    Ok(status)
}

/// Enregistre le choix d’un module pour une capacité : `auto` (sa proposition, puis la fonctionnalité),
/// `capability` (la fonctionnalité), `local`, `remote` ou `publisher` (le service par défaut du module). Rend ses
/// étapes de configuration à jour. La mémoire d’Alfred (`_memoire`) se règle de même.
pub(super) async fn set_module_provider(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let capability = Capability::parse(&arg::<String>(args, "capability")?)?;
    let module: String = arg(args, "module")?;
    if module != MEMORY_SCOPE && !crate::kernel::space::valid_id(&module) {
        return Err(AppError::new(format!("Module « {module} » invalide.")));
    }
    let (worker, args) = (state.clone(), args.clone());
    let steps = blocking(move || {
        save_choice(&worker, &Scope::Module(module.clone(), capability), &args)?;
        if module == MEMORY_SCOPE {
            worker.port::<dyn Choices>().allow_online(&worker)?;
        }
        if args["mode"] == "auto" {
            agree(&worker, &module, capability)?;
        }
        let manifest = if module == MEMORY_SCOPE { memory_manifest() } else { worker.space()?.module(&module)? };
        Ok(module_steps(&worker, &manifest))
    })
    .await?;
    changed(state, capability).await;
    Ok(json!({ "steps": steps }))
}

/// Ce qui suit un changement : la voix se refait avec le nouveau fournisseur, la recherche par le sens recalcule son
/// index si le modèle a changé.
pub(super) async fn changed(state: &Arc<AppState>, capability: Capability) {
    match capability {
        Capability::Transcription | Capability::Speech => state.port::<dyn Dictation>().reload(state).await,
        Capability::Embeddings => state.port::<dyn Embeddings>().provider_changed(),
        _ => {}
    }
    state.emit("ai:providers", json!({ "capability": capability.id() }));
}

/// Les valeurs d’un essai ou d’une liste de modèles, lues dans les arguments puis dans les réglages.
pub(super) struct Probe {
    pub(super) scope: Scope,
    pub(super) capability: Capability,
    pub(super) mode: Option<String>,
    pub(super) base_url: Option<String>,
    pub(super) model: Option<String>,
    pub(super) typed_key: Option<String>,
}

impl Probe {
    pub(super) fn read(args: &Value) -> AppResult<Self> {
        let id: String = arg(args, "capability")?;
        let module: Option<String> = opt_arg(args, "module")?;
        let (scope, capability) = match (id.as_str(), module) {
            ("default", _) => (Scope::Default, Capability::Llm),
            (_, Some(module)) => {
                let capability = Capability::parse(&id)?;
                (Scope::Module(module, capability), capability)
            }
            _ => {
                let capability = Capability::parse(&id)?;
                (Scope::Global(capability), capability)
            }
        };
        let text = |name: &str| -> AppResult<Option<String>> {
            Ok(opt_arg::<String>(args, name)?.map(|value| value.trim().to_string()).filter(|value| !value.is_empty()))
        };
        Ok(Self { scope, capability, mode: text("mode")?, base_url: text("baseUrl")?, model: text("model")?, typed_key: text("key")? })
    }

    /// Le service à appeler pour ces valeurs ; `Ok(None)` : rien à appeler (cet ordinateur, pas de service).
    pub(super) fn remote(&self, state: &AppState) -> AppResult<Option<RemoteProvider>> {
        let stored = read_stored(state, &self.scope)?;
        let mode = match self.mode.as_deref() {
            Some("default") => "auto".to_string(),
            Some(mode) => mode.to_string(),
            // Une adresse saisie sans mode : on essaie cette adresse.
            None if self.base_url.is_some() => "remote".to_string(),
            None => stored.mode().to_string(),
        };
        let with = |scope: &Scope, saved: Option<&StoredRemote>, model: Option<String>| -> AppResult<Option<RemoteProvider>> {
            let base = self.base_url.clone().or_else(|| saved.map(|remote| remote.base_url.clone())).unwrap_or_default();
            if base.trim().is_empty() {
                return Ok(None);
            }
            let base_url = normalize_base_url(&base).map_err(AppError::new)?;
            let api_key = match self.typed_key.clone() {
                Some(key) => Some(key),
                None if saved.is_some_and(|remote| remote.shared_key) => host_key(state, &base_url)?,
                None => key_for(state, scope, &base_url)?.or(key_for(state, &Scope::Default, &base_url)?),
            };
            let voice = saved.map(|remote| remote.voice.clone()).unwrap_or_default();
            Ok(Some(RemoteProvider { base_url, model: model.unwrap_or_default(), api_key, voice }))
        };
        match (&self.scope, mode.as_str()) {
            (_, "local" | "here") => Ok(None),
            (_, "managed") => managed(state, self.capability),
            (_, "remote") => {
                let model = self.model.clone().or_else(|| stored.remote.as_ref().map(|remote| remote.model.clone()));
                with(&self.scope, stored.remote.as_ref(), model)
            }
            (Scope::Default, _) => managed(state, self.capability),
            (Scope::Global(capability), _) => {
                let default = read_stored(state, &Scope::Default)?;
                match default.mode() {
                    "remote" => {
                        let model = self.model.clone().or_else(|| Some(stored.default_model.clone()));
                        with(&Scope::Default, default.remote.as_ref(), model)
                    }
                    "local" | "here" => Ok(None),
                    _ => managed(state, *capability),
                }
            }
            (Scope::Module(module, capability), "publisher") => Ok(need_of(state, module, *capability).as_ref().and_then(publisher)),
            (Scope::Module(module, capability), _) => {
                Ok(decide_for_module(state, module, *capability)?.0.and_then(|provider| provider.remote().cloned()))
            }
        }
    }
}

/// Essaie un service : la liste des modèles (`GET /models`), sinon un petit appel de la capacité. Les valeurs de
/// l’écran sont essayées telles quelles (avant même d’être enregistrées) ; sans clé saisie, la clé enregistrée
/// (celle du choix, sinon celle de l’hôte) sert.
pub(super) async fn test_provider(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let probe = Probe::read(args)?;
    let capability = probe.capability;
    let worker = state.clone();
    let remote = blocking(move || probe.remote(&worker)).await?;
    let Some(remote) = remote else {
        return Ok(json!({ "ok": false, "message": crate::kernel::i18n::tr(&format!("Rien à essayer en ligne pour « {} » : il tourne sur cet ordinateur, ou aucune API n’est indiquée.", capability.label())) }));
    };
    Ok(match test(&remote, capability).await {
        Ok(message) => json!({ "ok": true, "message": crate::kernel::i18n::translate(&message) }),
        Err(error) => json!({ "ok": false, "message": crate::kernel::i18n::translate(&error.message) }),
    })
}

/// Mots qui désignent, dans le nom d’un modèle, ce qu’il sait faire.
pub(super) fn model_matches(capability: Capability, id: &str) -> bool {
    let id = id.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|word| id.contains(word));
    let not_chat = ["embed", "whisper", "transcri", "tts", "speech", "moderation", "dall-e", "image-gen", "rerank"];
    match capability {
        Capability::Embeddings => any(&["embed", "bge", "e5-", "gte-", "nomic"]),
        Capability::Transcription => any(&["whisper", "transcri", "stt", "asr", "voxtral"]),
        Capability::Diarization => any(&["diari", "pyannote", "transcri"]),
        Capability::Speech => any(&["tts", "speech", "voice"]),
        Capability::Vision | Capability::Ocr => any(&["vision", "-vl", "vl-", "ocr", "pixtral", "llava", "gpt-4o", "gpt-4.1", "gpt-5", "gemini", "claude"]),
        Capability::Llm | Capability::Decisions => !any(&not_chat),
    }
}

/// Les modèles d’un service, triés, ceux de la fonctionnalité d’abord retenus. `filtered` faux : le nom ne permet
/// pas de les distinguer, tous sont rendus.
pub(super) fn filter_models(capability: Option<Capability>, mut ids: Vec<String>) -> (Vec<String>, bool) {
    ids.sort();
    ids.dedup();
    let Some(capability) = capability else { return (ids, false) };
    let kept: Vec<String> = ids.iter().filter(|id| model_matches(capability, id)).cloned().collect();
    if kept.is_empty() { (ids, false) } else { (kept, true) }
}

/// Liste les modèles d’un service (`GET {adresse}/models`), pour choisir le modèle d’une fonctionnalité : l’adresse
/// et la clé saisies, sinon celles enregistrées (la clé n’est jamais rendue). Un service sans liste, ou qui refuse,
/// le dit : l’écran passe alors à la saisie du nom.
pub(super) async fn list_models(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let probe = Probe::read(args)?;
    let capability = (!matches!(probe.scope, Scope::Default)).then_some(probe.capability);
    let worker = state.clone();
    let remote = blocking(move || probe.remote(&worker)).await?;
    let Some(remote) = remote else {
        return Ok(json!({ "ok": false, "reason": "failed", "models": [], "message": crate::kernel::i18n::tr("Indiquez l’adresse de l’API pour voir ses modèles.") }));
    };
    let listed = async {
        send_json(&remote, "models", TEST_TIMEOUT, Body::Empty, crate::kernel::i18n::fr("la liste des modèles")).await
    }
    .await;
    Ok(match listed {
        Ok(value) => {
            let ids: Vec<String> = value["data"].as_array().into_iter().flatten().filter_map(|model| model["id"].as_str().map(str::to_string)).collect();
            if ids.is_empty() {
                json!({ "ok": false, "reason": "unlisted", "models": [], "message": crate::kernel::i18n::tr(&format!("{} ne donne pas la liste de ses modèles : saisissez le nom du modèle.", remote.host())) })
            } else {
                let (models, filtered) = filter_models(capability, ids);
                json!({ "ok": true, "models": models, "filtered": filtered })
            }
        }
        // Pas de liste (404) : l’écran passe à la saisie du nom ; un refus ou un service muet : à corriger d’abord.
        Err(error) if error.message.contains("(404)") => json!({
            "ok": false,
            "reason": "unlisted",
            "models": [],
            "message": crate::kernel::i18n::tr(&format!("{} ne donne pas la liste de ses modèles : saisissez le nom du modèle.", remote.host())),
        }),
        Err(error) => json!({ "ok": false, "reason": "failed", "models": [], "message": crate::kernel::i18n::translate(&error.message) }),
    })
}

pub(super) fn translated(mut value: Value) -> Value {
    crate::kernel::i18n::translate_fields(&mut value, &["label", "service", "name", "problems", "warnings", "message"]);
    value
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    match command {
        // Noms des fonctionnalités et du service d’Alfred, avertissements : écrits en français, montrés dans la langue
        // de l’utilisateur.
        "ai.providers" => Some(providers(state).await.map(translated)),
        "ai.setProvider" => Some(set_provider(state, args).await.map(translated)),
        "ai.setModuleProvider" => Some(set_module_provider(state, args).await.map(translated)),
        "ai.moduleProviders" => Some(module_providers(state).await.map(translated)),
        "ai.testProvider" => Some(test_provider(state, args).await),
        "ai.listModels" => Some(list_models(state, args).await),
        _ => crate::ai::ai_local::handle(state, command, args).await,
    }
}
