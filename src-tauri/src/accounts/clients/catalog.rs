//! Les clients de l’espace : les lire, les écrire, les retirer, et trouver celui qui répond à un besoin.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{json, Value};

use super::{Client, ClientDef, forget_tests, record_trust, trusted_instances};
use crate::accounts::adapters::client_files;
use crate::accounts::adapters::clients_store as store;
use crate::accounts::api::PageFeeds;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::kernel::space::{valid_id, Space};
use crate::kernel::state::AppState;

/// Lit un client ; `None` s’il n’existe pas. L’identifiant est validé avant de toucher au disque : il vient d’une
/// page et ne doit pas pouvoir désigner un autre fichier.
pub fn load(space: &Space, id: &str) -> AppResult<Option<ClientDef>> {
    if !valid_id(id) {
        return Ok(None);
    }
    let Some(text) = client_files::read(space, id)? else { return Ok(None) };
    let mut client: ClientDef = serde_json::from_str(&text)
        .map_err(|error| AppError::new(format!("Le fichier du client « {id} » est illisible : {error}")))?;
    client.expand();
    // Le nom du fichier fait foi, comme pour les modules.
    client.id = id.to_string();
    if client.label.trim().is_empty() {
        client.label = id.to_string();
    }
    Ok(Some(client))
}

pub(super) fn require(space: &Space, id: &str) -> AppResult<ClientDef> {
    load(space, id)?.ok_or_else(|| AppError::new(format!("Le client « {id} » n’existe pas dans cet espace de travail.")))
}

/// Instance d’un client des Réglages : celle nommée, sinon celle par défaut.
pub(super) fn require_instance(space: &Space, args: &Value) -> AppResult<Client> {
    let def = require(space, &arg::<String>(args, "id")?)?;
    def.effective(opt_arg::<String>(args, "instance")?.as_deref())
}

/// Tous les clients de l’espace ; un fichier illisible est rendu avec son erreur plutôt que de masquer les autres.
/// Les clients lisibles de l’espace.
pub fn all(space: &Space) -> Vec<ClientDef> {
    load_all(space).into_iter().filter_map(|(_, client)| client.ok()).collect()
}

pub(super) fn load_all(space: &Space) -> Vec<(String, AppResult<ClientDef>)> {
    let mut ids: Vec<String> = client_files::names(space).into_iter().filter(|id| valid_id(id)).collect();
    ids.sort();
    ids.into_iter()
        .filter_map(|id| match load(space, &id) {
            Ok(Some(client)) => Some((id, Ok(client))),
            Ok(None) => None,
            Err(error) => Some((id, Err(error))),
        })
        .collect()
}

/// Libellés des clients (et de leurs instances) de l’espace qui utilisent cette entrée du coffre.
pub fn using_secret(space: &Space, secret: &str) -> Vec<String> {
    load_all(space)
        .into_iter()
        .filter_map(|(_, client)| client.ok())
        .flat_map(|client| {
            client
                .instances
                .iter()
                .filter(|instance| instance.secret.as_deref() == Some(secret))
                .filter_map(|instance| client.resolve_instance(instance).ok().map(|resolved| resolved.label))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Retire cette entrée du coffre des comptes de l’espace qui la nomment : elle a changé de propriétaire. Un compte validé le
/// reste, sans clé.
pub fn release_secret(state: &Arc<AppState>, secret: &str) -> AppResult<()> {
    let Some(space) = state.try_space() else { return Ok(()) };
    for (id, def) in load_all(&space) {
        let Ok(mut def) = def else { continue };
        if !def.instances.iter().any(|instance| instance.secret.as_deref() == Some(secret)) {
            continue;
        }
        let trusted = trusted_instances(state, &space, &def);
        for instance in def.instances.iter_mut().filter(|instance| instance.secret.as_deref() == Some(secret)) {
            instance.secret = None;
        }
        store(&space, &def)?;
        for instance in def.instances.iter().filter(|instance| trusted.contains(&instance.id)) {
            record_trust(state, &space, &def.resolve_instance(instance)?)?;
        }
        state.emit("clients:changed", json!({ "client": id }));
    }
    Ok(())
}

/// Client qui répond au besoin `need` du module : celui que suivent ses sections par instance.
pub fn client_for(space: &Space, module: &str, need: &str) -> AppResult<ClientDef> {
    resolve(space, module, need)
}

/// Client que désigne le nom demandé par un module : la liaison faite par l’utilisateur d’abord, sinon le client de
/// l’espace qui porte ce nom. `dépendance/besoin` désigne le client d’un module dont celui-ci dépend : il suit
/// toujours la liaison de ce module.
pub(super) fn resolve(space: &Space, module: &str, name: &str) -> AppResult<ClientDef> {
    if let Some((owner, need)) = dependency_reference(name) {
        return resolve(space, owner, &dependency_need(space, module, owner, need)?);
    }
    let need = format!("{module}/{name}");
    if let Some(bound) = space.manifest()?.bindings.get(&need) {
        return load(space, bound)?.ok_or_else(|| {
            AppError::new(format!(
                "La demande « {need} » est reliée au client « {bound} », qui n’existe plus. La relier à un autre service dans Réglages › Modules, page du module, « Refaire la mise en route »."
            ))
        });
    }
    load(space, name)?.ok_or_else(|| {
        AppError::new(format!(
            "Le client « {name} » n’existe pas dans cet espace de travail. L’ajouter dans Réglages › Comptes, ou relier la demande « {need} » à un autre service dans Réglages › Modules, page du module, « Refaire la mise en route »."
        ))
    })
}

pub(super) fn store(space: &Space, def: &ClientDef) -> AppResult<()> {
    client_files::save(space, &def.id, &def.to_file())
}

/// Client et instance que désigne un choix de compte pour le besoin `name` ; le troisième champ dit s’il vient d’un
/// autre service du même type (`client/instance`), choisi par l’utilisateur pour la page.
pub(super) fn chosen_account(space: &Space, module: &str, name: &str, instance: Option<String>) -> AppResult<(ClientDef, Option<String>, bool)> {
    let def = resolve(space, module, name)?;
    let Some((other, id)) = instance.as_deref().and_then(|value| value.split_once('/')) else {
        return Ok((def, instance, false));
    };
    if other == def.id {
        return Ok((def, Some(id.to_string()), false));
    }
    let borrowed = compatible_clients(space, module, name)
        .into_iter()
        .find(|candidate| candidate.id == other)
        .ok_or_else(|| AppError::new(format!("Le compte « {other}/{id} » n’est pas un compte du type de « {name} ».")))?;
    Ok((borrowed, Some(id.to_string()), true))
}

/// Services dont un compte peut servir au besoin `need` du module `module` : le sien d’abord (sa liaison, ou le
/// client de même nom), puis ceux du même type. Un service est du même type quand il porte l’identifiant du besoin,
/// quand un autre module le reçoit pour un besoin de même identifiant, ou quand il a l’adresse que le module décrit
/// pour ce service (`clients[].client.baseUrl`). Un compte Bitbucket connecté pour un module sert ainsi à un autre.
pub fn compatible_clients(space: &Space, module: &str, need: &str) -> Vec<ClientDef> {
    let (owner, id) = need.split_once('/').unwrap_or((module, need));
    let own = client_for(space, module, need).ok();
    let described = space
        .module(owner)
        .ok()
        .and_then(|manifest| manifest.clients.into_iter().find(|candidate| candidate.id == id))
        .and_then(|declared| declared.client)
        .and_then(|client| client.get("baseUrl").and_then(|url| url.as_str()).map(str::to_string))
        .filter(|url| !url.trim().is_empty());
    let mut same_need: BTreeSet<String> = BTreeSet::new();
    for other in space.module_ids() {
        let Ok(manifest) = space.module(&other) else { continue };
        for declared in manifest.clients.iter().filter(|declared| declared.id == id) {
            if let Ok(client) = client_for(space, &other, &declared.id) {
                same_need.insert(client.id);
            }
        }
    }
    let mut found: Vec<ClientDef> = own.clone().into_iter().collect();
    for client in all(space) {
        if found.iter().any(|known| known.id == client.id) {
            continue;
        }
        let same_type = client.id == id
            || same_need.contains(&client.id)
            || described.as_deref().is_some_and(|url| url.trim_end_matches('/') == client.base_url.trim_end_matches('/'));
        if same_type {
            found.push(client);
        }
    }
    found
}

/// `dépendance/besoin`, quand les deux sont des identifiants valides ; tout autre nom est cherché tel quel.
pub(super) fn dependency_reference(name: &str) -> Option<(&str, &str)> {
    name.split_once('/').filter(|(owner, need)| valid_id(owner) && valid_id(need))
}

/// Besoin `need` du module `owner`, demandé par `module` qui doit en dépendre ; renvoie l’identifiant du besoin.
pub(super) fn dependency_need(space: &Space, module: &str, owner: &str, need: &str) -> AppResult<String> {
    let requester = space.module(module)?;
    if !requester.requires_module(owner) {
        return Err(AppError::new(format!(
            "Le client « {owner}/{need} » appartient au module « {owner} », dont « {module} » ne dépend pas : ajouter `{{ \"module\": \"{owner}\" }}` à `requires` dans son module.json."
        )));
    }
    let provider = space.module(owner)?;
    if !provider.clients.iter().any(|declared| declared.id == need) {
        return Err(AppError::new(format!("Le module « {owner} » ne déclare pas de client « {need} » dans `clients`.")));
    }
    Ok(need.to_string())
}

/// Retire un client de l’espace, avec tout ce qui s’y rattache (comptes, validation, accords, tests), sans
/// commit ; rend son nom. Les entrées du coffre restent : le coffre est commun à tous les espaces de travail.
pub(super) fn forget(state: &AppState, space: &Space, id: &str) -> AppResult<String> {
    // Les états lus avec ses comptes partent avec lui.
    state.port::<dyn PageFeeds>().forget_client(state, space, id, None);
    let label = load(space, id).ok().flatten().map(|client| client.label).unwrap_or_else(|| id.to_string());
    client_files::remove(space, id)?;
    // Les demandes reliées à ce client redeviennent « à relier » plutôt que de pointer dans le vide.
    let mut manifest = space.manifest()?;
    let before = manifest.bindings.len();
    manifest.bindings.retain(|_, bound| bound != id);
    if manifest.bindings.len() != before {
        space.write_manifest(&manifest)?;
    }
    {
        // Un futur client du même identifiant ne doit hériter ni de la validation ni des accords de celui-ci.
        let db = store::trust_db(state)?;
        store::forget_trust_and_grants(&db, &space.key(), id)?;
    }
    forget_tests(state, space, id)?;
    Ok(label)
}

/// Clients qui répondent aujourd’hui à un besoin d’un module de l’espace (liaison, sinon même identifiant).
pub(super) fn used_clients(space: &Space) -> AppResult<std::collections::BTreeSet<String>> {
    let bindings = space.manifest()?.bindings;
    let mut used = std::collections::BTreeSet::new();
    for module_id in space.module_ids() {
        let Ok(module) = space.module(&module_id) else { continue };
        for need in &module.clients {
            let key = format!("{module_id}/{}", need.id);
            used.insert(bindings.get(&key).cloned().unwrap_or_else(|| need.id.clone()));
        }
    }
    Ok(used)
}

/// Un service appartient aux modules qui s’en servent : celui qu’aucun module n’utilise plus (son module a été
/// supprimé) quitte l’espace avec ses comptes. Sans commit ; rend les noms des services retirés.
pub fn forget_unused(state: &AppState, space: &Space) -> AppResult<Vec<String>> {
    // Un module illisible garde ses services : on ne sait pas ce qu’il utilise.
    if space.module_ids().iter().any(|id| space.module(id).is_err()) {
        return Ok(Vec::new());
    }
    let used = used_clients(space)?;
    let mut labels = Vec::new();
    for (id, _) in load_all(space) {
        if !used.contains(&id) {
            labels.push(forget(state, space, &id)?);
        }
    }
    if !labels.is_empty() {
        state.emit("clients:changed", Value::Null);
    }
    Ok(labels)
}
