//! Les clients dans les Réglages : leur état, leur enregistrement et leur validation.

use std::sync::Arc;

use serde_json::{json, Map, Value};

use super::{AuthKind, Client, ClientDef, DEFAULT_INSTANCE, Instance, fingerprint, forget, forget_trust, last_test, load, load_all, record_trust, require, store, trust_changes, trust_key, trusted_fingerprint, trusted_instances};
use crate::accounts::adapters::client_files;
use crate::accounts::api::{PageFeeds, ReservedKeys};
use crate::accounts::{oauth, vault};
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::valid_id;
use crate::kernel::state::AppState;

/// État d’une instance : `ready`, `toValidate`, `missingSecret`, `toConnect` ou `invalid`, avec le détail qui
/// l’explique.
pub(super) fn instance_state(state: &AppState, client: &Client) -> Value {
    let auth = &client.auth;
    let mut problem = client.validate().err().map(|error| error.message);
    let (mut has_secret, mut connected) = (auth.kind == AuthKind::None, None);
    if let Some(kind) = auth.kind.vault_kind() {
        let keys = state.port::<dyn ReservedKeys>();
        let entry = auth.secret.as_deref().and_then(|id| vault::entry(state, id).ok().flatten());
        // La clé d’un skill n’est pas celle de ce compte, même s’il la nomme encore (fichier venu d’un autre poste).
        let owned = entry.as_ref().and_then(|entry| keys.refuse_account(state, &entry.id).err());
        match entry.filter(|entry| entry.kind == kind) {
            Some(_) if owned.is_some() => problem = problem.or(owned.map(|error| error.message)),
            Some(entry) => match vault::secret_state(&entry) {
                Ok(secret) => {
                    // Une application OAuth publique (PKCE) n’a pas de secret client : l’entrée suffit.
                    has_secret = secret.has_secret || auth.kind == AuthKind::Oauth2;
                    if auth.kind == AuthKind::Oauth2 {
                        connected = Some(secret.connected);
                    }
                }
                Err(error) => problem = problem.or(Some(error.message)),
            },
            None if auth.kind == AuthKind::Oauth2 => connected = Some(false),
            None => {}
        }
    }
    // Validation : ce que l’utilisateur a approuvé, comparé à ce que dit le fichier aujourd’hui.
    let validation = (auth.kind != AuthKind::None).then(|| {
        let current = fingerprint(client);
        let stored =
            state.try_space().and_then(|space| trusted_fingerprint(state, &space, &client.trust_key()).ok().flatten());
        json!({
            "validated": stored.as_ref() == Some(&current),
            "everValidated": stored.is_some(),
            "changes": trust_changes(stored.as_ref(), &current),
            "fingerprint": current,
        })
    });
    let to_validate = validation.as_ref().is_some_and(|validation| validation["validated"] == json!(false));
    let status = if client.validate().is_err() {
        "invalid"
    } else if to_validate {
        "toValidate"
    } else if !has_secret {
        "missingSecret"
    } else if connected == Some(false) {
        "toConnect"
    } else {
        "ready"
    };
    let last_test = state.try_space().map_or(Value::Null, |space| last_test(state, &space, client));
    json!({
        "status": status,
        "hasSecret": has_secret,
        "connected": connected,
        "problem": problem,
        "validation": validation,
        "lastTest": last_test,
    })
}

/// Ordre de gravité des états : celui d’un client est le pire de ses instances.
pub(super) const STATUS_ORDER: [&str; 6] = ["invalid", "toValidate", "noInstance", "missingSecret", "toConnect", "ready"];

pub(super) fn describe_instance(state: &AppState, def: &ClientDef, index: usize, instance: &Instance) -> Value {
    // La clé d’un skill n’est pas montrée comme celle du compte : une nouvelle clé saisie ici prendrait sa place.
    let keys = state.port::<dyn ReservedKeys>();
    let secret = instance.secret.as_ref().filter(|id| keys.refuse_account(state, id).is_ok());
    let base = json!({
        "id": instance.id,
        "label": instance.display_label(),
        "url": instance.url,
        "method": instance.method,
        "secret": secret,
        "headers": instance.headers,
        "insecureTls": instance.insecure_tls,
        "params": instance.params,
        "default": index == 0,
    });
    let mut item = base;
    match def.resolve_instance(instance) {
        Ok(client) => {
            let described = instance_state(state, &client);
            for (key, value) in described.as_object().into_iter().flatten() {
                item[key] = value.clone();
            }
            item["effectiveUrl"] = json!(client.base_url);
            item["authType"] = json!(client.auth.kind);
        }
        Err(error) => {
            item["status"] = json!("invalid");
            item["problem"] = json!(error.message);
            item["hasSecret"] = json!(false);
            item["connected"] = Value::Null;
            item["validation"] = Value::Null;
            item["effectiveUrl"] = Value::Null;
            item["authType"] = Value::Null;
        }
    }
    item
}

/// Un client tel que les Réglages et l’agent le voient : sa définition, ses instances et leur état. Un client à
/// une seule instance garde aussi la forme d’avant les instances (`auth` avec son entrée du coffre, `validation`
/// avec une seule empreinte).
pub(super) fn describe(state: &AppState, def: &ClientDef, used_by: &[Value]) -> Value {
    let instances: Vec<Value> =
        def.instances.iter().enumerate().map(|(index, instance)| describe_instance(state, def, index, instance)).collect();
    let definition_problem = def.validate_definition().err().map(|error| error.message);
    let status = if definition_problem.is_some() {
        "invalid"
    } else if instances.is_empty() {
        "noInstance"
    } else {
        STATUS_ORDER
            .iter()
            .find(|status| instances.iter().any(|instance| instance["status"].as_str() == Some(status)))
            .copied()
            .unwrap_or("ready")
    };
    let simple = def.is_simple();
    let checked: Vec<&Value> = instances.iter().filter(|instance| !instance["validation"].is_null()).collect();
    let validation = (!checked.is_empty()).then(|| {
        let pending: Vec<&&Value> =
            checked.iter().filter(|instance| instance["validation"]["validated"] == json!(false)).collect();
        let changes: Vec<Value> = if simple {
            checked[0]["validation"]["changes"].as_array().cloned().unwrap_or_default()
        } else {
            pending
                .iter()
                .flat_map(|instance| {
                    instance["validation"]["changes"].as_array().cloned().unwrap_or_default().into_iter().map(
                        |mut change| {
                            change["instance"] = instance["id"].clone();
                            change["instanceLabel"] = instance["label"].clone();
                            change
                        },
                    )
                })
                .collect()
        };
        let fingerprints: Map<String, Value> = checked
            .iter()
            .map(|instance| {
                (instance["id"].as_str().unwrap_or_default().to_string(), instance["validation"]["fingerprint"].clone())
            })
            .collect();
        json!({
            "validated": pending.is_empty(),
            "everValidated": if pending.is_empty() {
                true
            } else {
                pending.iter().all(|instance| instance["validation"]["everValidated"] == json!(true))
            },
            "changes": changes,
            "fingerprint": if simple { checked[0]["validation"]["fingerprint"].clone() } else { Value::Null },
            "fingerprints": fingerprints,
        })
    });
    let problem = definition_problem.or_else(|| {
        instances.iter().find_map(|instance| {
            instance["problem"].as_str().map(|problem| {
                if simple {
                    problem.to_string()
                } else {
                    format!("{} : {problem}", instance["label"].as_str().unwrap_or_default())
                }
            })
        })
    });
    let single = (instances.len() == 1).then(|| &instances[0]);
    let mut item = json!({
        "id": def.id,
        "label": def.label,
        "baseUrl": def.base_url,
        "headers": def.headers,
        "testPath": def.test_path,
        "methods": def.methods,
        "instances": instances,
        "simple": simple,
        "status": status,
        "problem": problem,
        "usedBy": used_by,
        "validation": validation,
        "hasSecret": single.map_or(json!(false), |instance| instance["hasSecret"].clone()),
        "connected": single.map_or(Value::Null, |instance| instance["connected"].clone()),
    });
    if !def.schemes.is_empty() {
        item["schemes"] = json!(def.schemes);
    }
    if simple {
        let mut auth = serde_json::to_value(&def.methods[0].auth).unwrap_or_else(|_| json!({}));
        if let Some(secret) = instances[0]["secret"].as_str() {
            auth["secret"] = json!(secret);
        }
        item["auth"] = auth;
    }
    item
}

/// Vue des clients et des besoins des modules, celle des Réglages (`clients.list`).
pub fn overview(state: &Arc<AppState>) -> AppResult<Value> {
    list(state)
}

pub(super) fn list(state: &Arc<AppState>) -> AppResult<Value> {
    let space = state.space()?;
    let bindings = space.manifest()?.bindings;
    let loaded = load_all(&space);
    let exists = |id: &str| loaded.iter().any(|(known, _)| known == id);

    // Demandes des modules : ce que chaque module déclare vouloir, et le client qui y répond aujourd’hui.
    let mut needs = Vec::new();
    for module_id in space.module_ids() {
        let Ok(module) = space.module(&module_id) else { continue };
        for need in &module.clients {
            let key = format!("{module_id}/{}", need.id);
            let binding = bindings.get(&key).cloned();
            let resolved = match &binding {
                Some(bound) => exists(bound).then(|| bound.clone()),
                None => exists(&need.id).then(|| need.id.clone()),
            };
            needs.push(json!({
                "key": key,
                "module": module_id,
                "moduleName": if module.name.is_empty() { &module_id } else { &module.name },
                "id": need.id,
                "label": if need.label.is_empty() { &need.id } else { &need.label },
                "baseUrl": need.base_url,
                "auth": need.auth,
                "binding": binding,
                "client": resolved,
            }));
        }
    }

    let clients: Vec<Value> = loaded
        .iter()
        .map(|(id, client)| {
            let used_by: Vec<Value> = needs
                .iter()
                .filter(|need| need["client"].as_str() == Some(id))
                .map(|need| json!({ "key": need["key"], "module": need["module"], "moduleName": need["moduleName"], "label": need["label"] }))
                .collect();
            match client {
                Ok(client) => describe(state, client, &used_by),
                Err(error) => json!({
                    "id": id, "label": id, "baseUrl": "", "headers": {}, "methods": [], "instances": [], "simple": false,
                    "status": "invalid", "hasSecret": false, "connected": null, "usedBy": used_by, "problem": error.message,
                    "validation": null,
                }),
            }
        })
        .collect();
    Ok(json!({ "clients": clients, "needs": needs, "redirectUri": oauth::redirect_uri(state).ok() }))
}

/// Une entrée absente du coffre est admise (le fichier voyage entre postes, pas le coffre), mais pas une entrée
/// du mauvais type : la requête échouerait à chaque fois.
pub(super) fn check_entry_kind(state: &AppState, client: &Client) -> AppResult<()> {
    if let (Some(secret), Some(kind)) = (&client.auth.secret, client.auth.kind.vault_kind()) {
        if vault::entry(state, secret)?.is_some_and(|entry| entry.kind != kind) {
            return Err(AppError::new(
                "L’entrée du coffre choisie n’est pas du type attendu par cette authentification.",
            ));
        }
        state.port::<dyn ReservedKeys>().refuse_account(state, secret)?;
    }
    Ok(())
}

/// Écrit le fichier d’un client. `validated` distingue les deux origines : l’utilisateur, dans les Réglages, dont
/// l’enregistrement vaut validation, et l’agent, dont le client naît ou redevient « à valider ».
///
/// Sous sa forme simple, le client porte son instance : celle de l’utilisateur est validée avec lui. Sous la forme
/// à plusieurs instances, les instances du fichier existant sont gardées telles quelles : elles se modifient une à
/// une (`clients.saveInstance`), et l’agent n’y touche jamais.
pub(super) fn write_client(state: &Arc<AppState>, args: &Value, validated: bool) -> AppResult<Value> {
    let space = state.space()?;
    let mut def: ClientDef = arg(args, "client")?;
    let carried = def.carries_instance();
    def.normalize();
    def.validate_definition()?;
    let existing = load(&space, &def.id)?;
    if opt_arg::<bool>(args, "create")?.unwrap_or(false) && existing.is_some() {
        return Err(AppError::new(format!("Un client porte déjà l’identifiant « {} ».", def.id)));
    }
    let mut previously_trusted =
        existing.as_ref().map(|old| trusted_instances(state, &space, old)).unwrap_or_default();
    // Instances reçues : celle de la forme simple, ou la liste `instances` que l’agent déclare.
    let incoming = std::mem::take(&mut def.instances);
    let received = carried || !incoming.is_empty();
    match &existing {
        // L’utilisateur enregistre la forme simple : il a vu l’instance entière.
        Some(_) if validated && carried => def.instances = incoming,
        // Les autres instances du fichier restent ; celles reçues les complètent ou les remplacent, en gardant
        // l’entrée du coffre déjà reliée quand elles n’en nomment pas.
        Some(old) => def.instances = merge_instances(&old.instances, incoming),
        None if received => def.instances = incoming,
        None if !def.base_url.is_empty() => {
            // Un nouveau client à adresse fixe naît avec son instance, à relier à une entrée du coffre.
            def.instances = vec![Instance {
                id: DEFAULT_INSTANCE.to_string(),
                method: def.methods[0].id.clone(),
                ..Instance::default()
            }];
            // Créée avec le client par l’utilisateur, elle n’a rien qu’il n’ait vu.
            previously_trusted.push(DEFAULT_INSTANCE.to_string());
        }
        None => {}
    }
    // Une instance reçue avec le client est vérifiée comme une instance des Réglages ; celles gardées du fichier
    // existant montrent leurs problèmes dans la liste.
    if received {
        for instance in &def.instances {
            let client = def.resolve_instance(instance)?;
            if validated {
                client.validate()?;
            }
            check_entry_kind(state, &client)?;
        }
    }
    store(&space, &def)?;
    if validated {
        for instance in &def.instances {
            let Ok(client) = def.resolve_instance(instance) else { continue };
            // L’utilisateur a vu l’instance qu’il enregistre avec le client ; les autres ne restent validées que si
            // elles l’étaient déjà : une instance réécrite hors des Réglages le reste jusqu’à sa validation.
            if (carried || previously_trusted.contains(&instance.id)) && client.validate().is_ok() {
                record_trust(state, &space, &client)?;
            }
        }
    }
    state.emit("clients:changed", json!({ "client": def.id }));
    Ok(describe(state, &def, &[]))
}

/// Instances du fichier complétées par celles reçues (même identifiant : remplacée ; sinon ajoutée à la fin). Une
/// instance reçue sans entrée du coffre garde celle qui était reliée.
pub(super) fn merge_instances(old: &[Instance], incoming: Vec<Instance>) -> Vec<Instance> {
    let mut merged = old.to_vec();
    for mut instance in incoming {
        match merged.iter_mut().find(|known| known.id == instance.id) {
            Some(known) => {
                if instance.secret.is_none() {
                    instance.secret = known.secret.take();
                }
                *known = instance;
            }
            None => merged.push(instance),
        }
    }
    merged
}

/// Ajout ou modification d’une instance depuis les Réglages : l’utilisateur saisit son adresse et choisit son
/// entrée du coffre, l’enregistrement vaut validation.
pub(super) fn save_instance(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let mut def = require(&space, &arg::<String>(args, "client")?)?;
    def.validate_definition()?;
    let mut instance: Instance = arg(args, "instance")?;
    instance.normalize();
    if instance.label.is_empty() && instance.id != DEFAULT_INSTANCE {
        return Err(AppError::new("Saisir le nom de l’instance."));
    }
    if !valid_id(&instance.id) {
        return Err(AppError::new(format!(
            "Identifiant d’instance invalide : « {} ». Utiliser des minuscules, des chiffres et des tirets.",
            instance.id
        )));
    }
    let Some(method) = def.method(&instance.method) else {
        return Err(AppError::new(format!("Le client « {} » n’a pas de méthode « {} ».", def.label, instance.method)));
    };
    // Seuls les paramètres que la méthode déclare sont gardés ; leur valeur reste du texte simple.
    let declared: Vec<&str> = method.params.iter().map(|param| param.id.as_str()).collect();
    instance.params.retain(|name, _| declared.contains(&name.as_str()));
    if let Some((name, _)) = instance.params.iter().find(|(_, value)| value.len() > 200 || value.contains(char::is_control)) {
        return Err(AppError::new(format!("Valeur invalide pour le paramètre « {name} » : un texte court, sur une ligne.")));
    }
    let position = def.instances.iter().position(|known| known.id == instance.id);
    let create = opt_arg::<bool>(args, "create")?.unwrap_or(false);
    match (position, create) {
        (Some(_), true) => {
            return Err(AppError::new(format!("Le client « {} » a déjà une instance « {} ».", def.label, instance.id)))
        }
        (None, false) => {
            return Err(AppError::new(format!("Le client « {} » n’a pas d’instance « {} ».", def.label, instance.id)))
        }
        (Some(index), false) => def.instances[index] = instance.clone(),
        (None, true) => def.instances.push(instance.clone()),
    }
    let client = def.resolve_instance(&instance)?;
    client.validate()?;
    check_entry_kind(state, &client)?;
    store(&space, &def)?;
    record_trust(state, &space, &client)?;
    state.emit("clients:changed", json!({ "client": def.id, "instance": instance.id }));
    Ok(describe(state, &def, &[]))
}

pub(super) fn delete_instance(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let mut def = require(&space, &arg::<String>(args, "client")?)?;
    let id: String = arg(args, "instance")?;
    let index = def
        .instances
        .iter()
        .position(|instance| instance.id == id)
        .ok_or_else(|| AppError::new(format!("Le client « {} » n’a pas d’instance « {id} ».", def.label)))?;
    def.instances.remove(index);
    store(&space, &def)?;
    // Une future instance du même identifiant ne doit pas hériter de cette validation.
    forget_trust(state, &space, &trust_key(&def.id, &id))?;
    // Les états lus avec ce compte partent avec lui.
    state.port::<dyn PageFeeds>().forget_client(state, &space, &def.id, Some(&id));
    state.emit("clients:changed", json!({ "client": def.id, "instance": id }));
    Ok(describe(state, &def, &[]))
}

/// L’instance par défaut est la première : celle qu’utilise une page qui n’en nomme pas.
pub(super) fn default_instance(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let mut def = require(&space, &arg::<String>(args, "client")?)?;
    let id: String = arg(args, "instance")?;
    let index = def
        .instances
        .iter()
        .position(|instance| instance.id == id)
        .ok_or_else(|| AppError::new(format!("Le client « {} » n’a pas d’instance « {id} ».", def.label)))?;
    let instance = def.instances.remove(index);
    def.instances.insert(0, instance);
    store(&space, &def)?;
    state.emit("clients:changed", json!({ "client": def.id, "instance": id }));
    Ok(describe(state, &def, &[]))
}

/// Validation depuis les Réglages : l’utilisateur a vu les valeurs (`fingerprints`, une par instance, telles que
/// la liste les lui a montrées ; `fingerprint` pour un client à une seule instance) et les approuve. Si le fichier
/// a encore changé entre-temps, rien n’est validé.
pub(super) fn validate_client(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let def = require(&space, &arg::<String>(args, "id")?)?;
    def.validate_definition()?;
    let shown: Map<String, Value> = match (args.get("fingerprints"), args.get("fingerprint")) {
        (Some(Value::Object(map)), _) => map.clone(),
        (_, Some(single)) => {
            def.instances.first().map(|instance| (instance.id.clone(), single.clone())).into_iter().collect()
        }
        _ => Map::new(),
    };
    let mut approved = Vec::new();
    for instance in &def.instances {
        let client = def.resolve_instance(instance)?;
        if client.auth.kind == AuthKind::None {
            continue;
        }
        let current = fingerprint(&client);
        if trusted_fingerprint(state, &space, &client.trust_key())?.as_ref() == Some(&current) {
            continue;
        }
        client.validate()?;
        if shown.get(&instance.id) != Some(&current) {
            return Err(AppError::new(format!(
                "Le client « {} » a changé depuis l’affichage de ses valeurs. Les relire avant de le valider.",
                def.label
            )));
        }
        approved.push(client);
    }
    for client in &approved {
        record_trust(state, &space, client)?;
    }
    state.emit("clients:changed", json!({ "client": def.id }));
    Ok(describe(state, &def, &[]))
}

/// Validation par l’agent, à la demande de l’utilisateur qui lui a confié le réglage : le client est approuvé tel que
/// son fichier le décrit aujourd’hui. Toute modification ultérieure le remettra « à valider ».
pub fn validate_by_agent(state: &Arc<AppState>, id: &str) -> AppResult<Value> {
    let space = state.space()?;
    let def = require(&space, id)?;
    def.validate_definition()?;
    // Toutes les instances, telles que le fichier les décrit : une instance invalide empêche la validation.
    let mut approved = Vec::new();
    for instance in &def.instances {
        let client = def.resolve_instance(instance)?;
        client.validate()?;
        approved.push(client);
    }
    for client in &approved {
        record_trust(state, &space, client)?;
    }
    state.emit("clients:changed", json!({ "client": def.id }));
    Ok(describe(state, &def, &[]))
}

pub(super) fn delete(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let id: String = arg(args, "id")?;
    if !valid_id(&id) || !client_files::exists(&space, &id) {
        return Err(AppError::new(format!("Le client « {id} » n’existe pas dans cet espace de travail.")));
    }
    forget(state, &space, &id)?;
    state.emit("clients:changed", json!({ "client": id }));
    Ok(Value::Null)
}

pub(super) fn bind(state: &Arc<AppState>, args: &Value) -> AppResult<Value> {
    let space = state.space()?;
    let need: String = arg(args, "need")?;
    let client: Option<String> = opt_arg(args, "client")?;
    if !need.split_once('/').is_some_and(|(module, name)| valid_id(module) && valid_id(name)) {
        return Err(AppError::new(format!("Demande invalide : « {need} ». La forme attendue est « module/client ».")));
    }
    let mut manifest = space.manifest()?;
    match client.filter(|client| !client.is_empty()) {
        Some(client) => {
            require(&space, &client)?;
            manifest.bindings.insert(need.clone(), client);
        }
        None => {
            manifest.bindings.remove(&need);
        }
    }
    space.write_manifest(&manifest)?;
    state.emit("clients:changed", json!({ "need": need }));
    Ok(json!({ "bindings": manifest.bindings }))
}
