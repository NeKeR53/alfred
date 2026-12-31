//! Où tourne une capacité pour un module (et pour la consolidation de la mémoire), et ce qu’il faut lui configurer.

use super::*;

/// Le modèle local de la capacité est-il installé et prêt ?
pub fn local_ready(state: &AppState, capability: Capability) -> bool {
    match capability {
        Capability::Embeddings => state.port::<dyn Embeddings>().serving(state),
        Capability::Ocr => state.port::<dyn Documents>().ocr_status(state)["status"] == "ready",
        Capability::Decisions => crate::ai::decisions::model_status(state)["status"] == "ready",
        Capability::Transcription => state.port::<dyn Dictation>().ready(state),
        // La voix du système parle toujours.
        Capability::Speech => true,
        Capability::Vision => state.port::<dyn Documents>().vision_ready(state),
        Capability::Diarization => state.port::<dyn Meetings>().diarization_installed(state),
        Capability::Llm => false,
    }
}

/// Le service par défaut d’un module (`ai[].default` de son `module.json`).
pub(super) fn publisher(need: &crate::space::api::AiNeed) -> Option<RemoteProvider> {
    let default = need.default.as_ref()?;
    let base_url = normalize_base_url(&default.base_url).ok()?;
    let api_key = if default.auth == "publisher-key" { default.key.clone().filter(|key| !key.trim().is_empty()) } else { None };
    Some(RemoteProvider { base_url, model: default.model.trim().to_string(), api_key, voice: String::new() })
}

/// Le modèle d’API recommandé par l’éditeur (`ai[].recommended`, `mode: "remote"`), s’il est utilisable : adresse
/// valable, modèle, clé présente quand l’authentification en demande une.
pub(super) fn recommended_remote(need: &crate::space::api::AiNeed) -> Option<RemoteProvider> {
    let recommended = need.recommended.as_ref().filter(|recommended| recommended.mode == "remote")?;
    let base_url = normalize_base_url(&recommended.base_url).ok()?;
    let api_key = if recommended.auth == "publisher-key" {
        Some(recommended.key.clone().map(|key| key.trim().to_string()).filter(|key| !key.is_empty())?)
    } else {
        None
    };
    usable(RemoteProvider { base_url, model: recommended.model.trim().to_string(), api_key, voice: String::new() })
}

pub(super) fn need_of(state: &AppState, module: &str, capability: Capability) -> Option<crate::space::api::AiNeed> {
    let manifest = state.try_space()?.module(module).ok()?;
    manifest.ai.into_iter().find(|need| need.capability == capability.id())
}

/// Services en ligne que des modules proposent et qui peuvent servir : ceux des modules installés avant la reprise, et
/// ceux que l’utilisateur a acceptés d’un clic. Absent avant la reprise : tout sert, comme avant.
pub(super) const ONLINE_SETTING: &str = "ai.modules.online";

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Online {
    /// `<module>/<capacité>@<hôte>` : une mise à jour du module qui vise un autre service attend un nouveau clic.
    pub(super) agreed: BTreeSet<String>,
    /// Espaces déjà connus, injoignables pendant la reprise : leurs modules y entrent à leur prochaine ouverture.
    pub(super) unread_spaces: BTreeSet<String>,
}

pub(super) fn online_entry(module: &str, capability: Capability, remote: &RemoteProvider) -> String {
    format!("{module}/{}@{}", capability.id(), remote.host())
}

pub(super) fn read_online(db: &rusqlite::Connection) -> AppResult<Option<Online>> {
    // Illisible n’est pas absent : sans ce réglage tout service proposé sert, illisible il attend le clic.
    crate::kernel::app_db::get_typed_or(db, ONLINE_SETTING, || Some(Online::default()))
}

/// Ce service proposé par un module attend-il le clic de l’utilisateur avant que le travail parte en ligne ?
pub(super) fn waits_for_click(state: &AppState, module: &str, capability: Capability, remote: &RemoteProvider) -> AppResult<bool> {
    let db = state.app_db()?;
    Ok(read_online(&db)?.is_some_and(|online| !online.agreed.contains(&online_entry(module, capability, remote))))
}

/// L’utilisateur choisit « Comme proposé par le module » : le service proposé peut servir.
pub(super) fn agree(state: &AppState, module: &str, capability: Capability) -> AppResult<()> {
    let Some(remote) = need_of(state, module, capability).as_ref().and_then(recommended_remote) else { return Ok(()) };
    let db = state.app_db()?;
    let Some(mut online) = read_online(&db)? else { return Ok(()) };
    if online.agreed.insert(online_entry(module, capability, &remote)) {
        crate::kernel::app_db::set_setting(&db, ONLINE_SETTING, &serde_json::to_value(online)?)?;
    }
    Ok(())
}

/// Où tourne `capability` pour `module`, avec ce qui le décide. Ordre : le choix forcé par l’utilisateur pour ce
/// module, puis le modèle recommandé par le module (`recommended`), puis le réglage de la fonctionnalité et le
/// réglage par défaut (dont le service IA d’Alfred), puis le modèle local installé, puis le service par défaut du
/// module (`default`). Une recommandation inutilisable (clé absente, adresse invalide, modèle local absent) passe
/// à la suite, comme un service en ligne proposé par un module nouveau, tant que l’utilisateur ne l’a pas accepté
/// ([`ONLINE_SETTING`]). Rien d’utilisable : `None`.
pub(super) fn decide_for_module(state: &AppState, module: &str, capability: Capability) -> AppResult<(Option<Provider>, &'static str)> {
    // Module secret : un fournisseur public est écarté à chaque niveau, comme s’il n’était pas réglé (`ai_secret`).
    let secret = module != MEMORY_SCOPE && crate::ai::ai_secret::module_secret(state, module);
    let accept = |provider: &Provider| !secret || crate::ai::ai_secret::provider_secret(state, provider);
    let found = |provider: Option<Provider>, via: &'static str| provider.filter(|provider| accept(provider)).map(|provider| (Some(provider), via));
    let scope = Scope::Module(module.to_string(), capability);
    let need = need_of(state, module, capability);
    let chosen = read_stored(state, &scope)?;
    match chosen.mode() {
        "local" => return Ok((Some(Provider::Local), "module")),
        "remote" => {
            if let Some(decided) = found(user_remote(state, &scope, &chosen)?.and_then(usable).map(Provider::Remote), "module") {
                return Ok(decided);
            }
        }
        "publisher" => {
            if let Some(decided) = found(need.as_ref().and_then(publisher).map(Provider::Remote), "publisher") {
                return Ok(decided);
            }
        }
        _ => {}
    }
    let agreed = |remote: Option<RemoteProvider>| -> AppResult<Option<Provider>> {
        let Some(remote) = remote else { return Ok(None) };
        Ok((!waits_for_click(state, module, capability, &remote)?).then_some(Provider::Remote(remote)))
    };
    if chosen.mode() != "capability" {
        if let Some(decided) = found(agreed(need.as_ref().and_then(recommended_remote))?, "recommended") {
            return Ok(decided);
        }
        let local_recommended = need.as_ref().and_then(|need| need.recommended.as_ref()).is_some_and(|recommended| recommended.mode == "local");
        if local_recommended && local_ready(state, capability) {
            return Ok((Some(Provider::Local), "recommended"));
        }
    }
    // La mémoire est activée d’office (AP-131) : elle ne prend le modèle d’Alfred qu’une fois permis par l’utilisateur.
    if module == MEMORY_SCOPE && chosen.mode() != "capability" && !state.port::<dyn Choices>().uses_online(state)? {
        return Ok((None, "none"));
    }
    let (general, via) = decide_global(state, capability)?;
    if let Some(decided) = found(general, via) {
        return Ok(decided);
    }
    if local_ready(state, capability) {
        return Ok((Some(Provider::Local), "local"));
    }
    if let Some(decided) = found(agreed(need.as_ref().and_then(publisher))?, "publisher") {
        return Ok(decided);
    }
    Ok((None, if secret { "secret" } else { "none" }))
}

/// Les estampilles « secret » ont changé : les fournisseurs déjà résolus sont relus, l’index du sens se revoit.
pub fn secrets_changed(state: &AppState) {
    clear_cache(state);
    state.port::<dyn Embeddings>().provider_changed();
    state.emit("ai:providers", Value::Null);
}

/// Le module déclare-t-il cette capacité (`ai` de son `module.json`) ?
pub fn declares(state: &AppState, module: &str, capability: Capability) -> bool {
    need_of(state, module, capability).is_some()
}

/// Où tourne `capability` pour `module` (fil bloquant). Rien d’utilisable : l’erreur [`setup_needed`].
pub fn resolve_for_module_blocking(state: &AppState, module: &str, capability: Capability) -> AppResult<Provider> {
    match decide_for_module(state, module, capability)? {
        (Some(provider), _) => Ok(provider),
        (None, "secret") => Err(crate::ai::ai_secret::refused(
            module,
            &crate::kernel::i18n::fr(format!("{} n’a aucun modèle secret pour lui (local, ou API estampillée secrète).", capability.label())),
        )),
        (None, _) => Err(setup_needed(module, capability)),
    }
}

/// Réglage propre à la consolidation de la mémoire (`memory/`), séparé du modèle du chat : rangé comme le choix d’un
/// module, sous un identifiant réservé qu’aucun module de l’espace ne peut prendre (`valid_id` refuse le `_`).
pub const MEMORY_SCOPE: &str = "_memoire";

/// Le modèle de langage de la consolidation et ce qui le décide. À appeler hors d’un fil asynchrone (trousseau).
pub fn memory_model(state: &AppState) -> AppResult<Value> {
    let capability = Capability::Llm;
    let scope = Scope::Module(MEMORY_SCOPE.to_string(), capability);
    let chosen = read_stored(state, &scope)?;
    let (provider, via) = decide_for_module(state, MEMORY_SCOPE, capability)?;
    let remote = provider.as_ref().and_then(Provider::remote);
    Ok(json!({
        "mode": chosen.mode(),
        "baseUrl": chosen.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default(),
        "model": chosen.remote.as_ref().map(|remote| remote.model.clone()).unwrap_or_default(),
        "hasKey": key_of(state, &scope)?.is_some(),
        "via": via,
        "ready": remote.is_some(),
        "host": remote.map(RemoteProvider::host),
        "effectiveModel": remote.map(|remote| remote.model.clone()),
        "service": service(state).filter(|config| config.model(capability).is_some()).map(|config| config.display_name()),
    }))
}

/// Enregistre le modèle de la consolidation : `auto` (le modèle de langage d’Alfred), `remote` (adresse, modèle, clé).
pub fn set_memory_model(state: &AppState, args: &Value) -> AppResult<Value> {
    save_choice(state, &Scope::Module(MEMORY_SCOPE.to_string(), Capability::Llm), args)?;
    state.port::<dyn Choices>().allow_online(state)?;
    state.emit("ai:providers", json!({ "capability": Capability::Llm.id() }));
    memory_model(state)
}

/// Le service qui rédige la consolidation ; aucun : `None` (la consolidation se fait sans rédaction).
pub fn memory_writer(state: &AppState) -> AppResult<Option<RemoteProvider>> {
    Ok(decide_for_module(state, MEMORY_SCOPE, Capability::Llm)?.0.and_then(|provider| provider.remote().cloned()))
}

/// Où tourne `capability` pour `module`. Rien d’utilisable : l’erreur [`setup_needed`].
pub async fn resolve_for_module(state: &Arc<AppState>, capability: Capability, module: &str) -> AppResult<Provider> {
    let (state, module) = (state.clone(), module.to_string());
    blocking(move || resolve_for_module_blocking(&state, &module, capability)).await
}

/// Les étapes « IA » de la configuration d’un module (`setup.rs`) : une par capacité déclarée, avec ce qui la
/// fait tourner, ou ce qui manque. À appeler hors d’un fil asynchrone.
pub fn module_steps(state: &AppState, manifest: &crate::space::api::ModuleManifest) -> Vec<Value> {
    let secret = manifest.id != MEMORY_SCOPE && crate::ai::ai_secret::module_secret(state, &manifest.id);
    manifest
        .ai
        .iter()
        .filter_map(|need| {
            let capability = Capability::parse(&need.capability).ok()?;
            let (provider, via) = decide_for_module(state, &manifest.id, capability).unwrap_or((None, "none"));
            let scope = Scope::Module(manifest.id.clone(), capability);
            let chosen = read_stored(state, &scope).unwrap_or_default();
            let chosen_url = chosen.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default();
            let has_key = key_for(state, &scope, &chosen_url).ok().flatten().is_some();
            // Ce que donne le réglage de la fonctionnalité (et le réglage par défaut), pour le dire à l’écran.
            let general = decide_shown(state, capability).0;
            // Le modèle local nommé : « sur cet ordinateur (Parakeet Ultra) », jamais un autre à sa place.
            let model_of = |provider: Option<&Provider>| match provider {
                Some(Provider::Local) => local_model_label(state, capability),
                provider => provider.and_then(Provider::remote).map(|remote| remote.model.clone()),
            };
            // Un service en ligne proposé, pas encore accepté : `waiting`. Le travail ne part pas en ligne avant le clic.
            let waiting = |remote: Option<RemoteProvider>| {
                remote.is_some_and(|remote| waits_for_click(state, &manifest.id, capability, &remote).unwrap_or(true))
            };
            let recommended = need.recommended.as_ref().map(|recommended| {
                json!({
                    "mode": recommended.mode,
                    "host": (recommended.mode == "remote").then(|| crate::ai::model_files::host(&recommended.base_url)),
                    "model": recommended.model,
                    "usable": if recommended.mode == "remote" { recommended_remote(need).is_some() } else { local_ready(state, capability) },
                    "waiting": waiting(recommended_remote(need)),
                })
            });
            let local = local_ready(state, capability);
            let local_installable = capability.has_local() && matches!(capability, Capability::Embeddings | Capability::Ocr | Capability::Decisions);
            Some(json!({
                "key": format!("{}/ai:{}", manifest.id, capability.id()),
                "module": manifest.id,
                "capability": capability.id(),
                "label": if need.label.is_empty() { capability.label().to_string() } else { need.label.clone() },
                "help": need.help,
                "optional": !need.required,
                "state": if provider.is_some() { "ready" } else { "missing" },
                "via": via,
                // Module secret : seuls les modèles secrets servent ; `providerSecret` dit si celui qui sert l’est.
                "secret": secret,
                "providerSecret": provider.as_ref().map(|provider| crate::ai::ai_secret::provider_secret(state, provider)),
                "provider": provider.as_ref().map(Provider::kind),
                "model": model_of(provider.as_ref()),
                "host": provider.as_ref().and_then(Provider::remote).map(RemoteProvider::host),
                "service": service(state).filter(|config| config.model(capability).is_some()).map(|config| config.display_name()),
                "localReady": local,
                "localInstallable": local_installable,
                "publisher": need.default.as_ref().map(|default| json!({
                    "host": crate::ai::model_files::host(&default.base_url),
                    "model": default.model,
                    "waiting": waiting(publisher(need)),
                })),
                "recommended": recommended,
                "general": {
                    "secret": general.as_ref().map(|provider| crate::ai::ai_secret::provider_secret(state, provider)),
                    "provider": general.as_ref().map(Provider::kind),
                    "host": general.as_ref().and_then(Provider::remote).map(RemoteProvider::host),
                    "model": model_of(general.as_ref()),
                },
                "choice": {
                    "mode": chosen.mode(),
                    "baseUrl": chosen.remote.as_ref().map(|remote| remote.base_url.clone()).unwrap_or_default(),
                    "model": chosen.remote.as_ref().map(|remote| remote.model.clone()).unwrap_or_default(),
                    "hasKey": has_key,
                },
            }))
        })
        .collect()
}

/// Avertissements pour l’éditeur d’un module : une clé fournie dans `module.json` se lit par quiconque l’installe.
pub fn module_warnings(manifest: &crate::space::api::ModuleManifest) -> Vec<String> {
    let mut warnings = Vec::new();
    for need in &manifest.ai {
        let fields = [
            ("default", need.default.as_ref().is_some_and(|default| default.auth == "publisher-key")),
            ("recommended", need.recommended.as_ref().is_some_and(|recommended| recommended.auth == "publisher-key")),
        ];
        for (field, flagged) in fields {
            if flagged {
                warnings.push(crate::kernel::i18n::fr(format!(
                    "« {} » : la clé API de `ai[].{field}` est lisible par toute personne qui installe le module. Préférez le service IA d’Alfred ou un proxy sans clé (`auth: \"none\"`), avec un quota et une clé renouvelable côté service.",
                    need.capability
                )));
            }
        }
    }
    warnings
}

/// Erreurs de `ai` dans `module.json`, pour `check` : capacité inconnue, recommandation mal formée.
pub fn manifest_problems(manifest: &crate::space::api::ModuleManifest) -> Vec<String> {
    let mut problems = Vec::new();
    if !matches!(manifest.confidentiality.trim(), "" | "public" | "secret") {
        problems.push(crate::kernel::i18n::fr(format!("`confidentiality` « {} » inconnu : « public » (par défaut) ou « secret ».", manifest.confidentiality)));
    }
    for need in &manifest.ai {
        if let Err(error) = Capability::parse(&need.capability) {
            problems.push(format!("`ai[].capability` : {}", error.message));
            continue;
        }
        let Some(recommended) = need.recommended.as_ref() else { continue };
        let at = crate::kernel::i18n::fr(format!("`ai[].recommended` de « {} »", need.capability));
        match recommended.mode.as_str() {
            "remote" => {
                if let Err(message) = normalize_base_url(&recommended.base_url) {
                    problems.push(format!("{at} : `baseUrl` invalide ({message})."));
                }
                if recommended.model.trim().is_empty() {
                    problems.push(crate::kernel::i18n::fr(format!("{at} : `model` manque (le modèle à demander à l’API).")));
                }
                match recommended.auth.as_str() {
                    "" | "none" => {}
                    "publisher-key" if recommended.key.as_deref().is_some_and(|key| !key.trim().is_empty()) => {}
                    "publisher-key" => problems.push(format!("{at} : `auth: \"publisher-key\"` demande `key`.")),
                    other => problems.push(crate::kernel::i18n::fr(format!("{at} : `auth` « {other} » inconnu (`none` ou `publisher-key`)."))),
                }
            }
            "local" => {
                if Capability::parse(&need.capability).is_ok_and(|capability| !capability.has_local()) {
                    problems.push(crate::kernel::i18n::fr(format!("{at} : Alfred n’a pas de modèle local pour « {} » ; recommandez une API.", need.capability)));
                }
            }
            other => problems.push(crate::kernel::i18n::fr(format!("{at} : `mode` « {other} » inconnu (`remote` ou `local`)."))),
        }
    }
    problems
}

/// La consolidation de la mémoire se règle comme un module : son « manifeste », pour la section « Par module ».
pub(super) fn memory_manifest() -> crate::space::api::ModuleManifest {
    crate::space::api::ModuleManifest {
        id: MEMORY_SCOPE.into(),
        name: crate::kernel::i18n::tr("Mémoire d’Alfred"),
        ai: vec![crate::space::api::AiNeed {
            capability: Capability::Llm.id().into(),
            required: false,
            label: crate::kernel::i18n::tr("Consolidation de la mémoire"),
            help: crate::kernel::i18n::tr("Rédige les synthèses et met à jour les fiches ; reçoit des extraits de votre mémoire."),
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// Ce que chaque module installé utilise pour ses fonctionnalités d’IA, en un appel (Réglages, « Par module ») :
/// la mémoire d’Alfred d’abord, puis les modules qui déclarent `ai`. Le trousseau est lu hors du fil asynchrone.
pub(super) async fn module_providers(state: &Arc<AppState>) -> AppResult<Value> {
    let state = state.clone();
    blocking(move || {
        let mut manifests = vec![memory_manifest()];
        if let Some(space) = state.try_space() {
            manifests.extend(space.module_ids().iter().filter_map(|id| space.module(id).ok()).filter(|module| !module.ai.is_empty()));
        }
        let modules: Vec<Value> = manifests
            .iter()
            .map(|manifest| {
                json!({
                    "module": manifest.id,
                    "name": if manifest.name.is_empty() { manifest.id.clone() } else { manifest.name.clone() },
                    "secret": manifest.id != MEMORY_SCOPE && crate::ai::ai_secret::module_secret(&state, &manifest.id),
                    "declaredSecret": crate::ai::ai_secret::declared_secret(manifest),
                    "steps": module_steps(&state, manifest),
                    "warnings": module_warnings(manifest),
                })
            })
            .collect();
        Ok(json!({ "modules": modules }))
    })
    .await
}
