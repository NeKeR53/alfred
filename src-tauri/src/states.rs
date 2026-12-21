//! États partagés : la seule source de vérité des données d’un service dans Alfred. Les pages s’abonnent à un état
//! (`useAlfredState`) ; l’interface suit l’état, et un changement met à jour toutes les interfaces au même moment.
//!
//! - **Entités normalisées.** Un objet (ticket, mail, job CI) est rangé une seule fois, sous sa clé d’entité
//!   (`jira/ticket` + son identifiant), dans la portée de son compte. Le module qui détient le client déclare ses types
//!   d’entité (`entities` : nom, champ identifiant, forme, version) : c’est un contrat entre modules.
//! - **États nommés.** `jira/mes-tickets`, `jenkins/ci` + sous-clé `<job>` (`states` du manifeste). Un état de liste
//!   (`entity`) garde seulement les identifiants ; la lecture rend la liste avec ses objets. Un autre état garde sa
//!   valeur telle quelle.
//! - **Alimentation.** Une fonction de lecture déclare l’état (`state`) ou l’entité (`entity`) qu’elle alimente : sa
//!   sortie met à jour le magasin, sans rien de plus à faire pour le module ([`feed`]). Une page, une fonction ou un
//!   script du module peut aussi publier (`frame.states.publish`).
//! - **Notification.** Chaque changement réel (valeur différente) émet `states:changed` avec les clés touchées : chaque
//!   coquille relit les abonnements qui en dépendent. Le bus d’événements reçoit `module/etat.<id>` et
//!   `module/entite.<id>` pour les fonctions abonnées (`events.subscribes`).
//! - **Portée.** Espace, mode « données d’exemple », compte (instance du client) : deux comptes ne partagent rien.
//!   Un module lit les états de son module et de ses dépendances (`requires`) seulement ; seul le module déclarant
//!   publie.
//! - **Paramètres.** Un état se décline par paramètres (`params` : `jira/tickets-du-filtre` avec `{ jql }`) : chaque
//!   jeu de valeurs normalisé (clés triées) est un état à part, partagé par tous les abonnés qui le demandent.
//! - **Fournisseur.** Le module déclarant tient l’état à jour par sa politique de rafraîchissement (`refresh`),
//!   dans le cœur : voir `state_refresh.rs`.
//! - **Gardé sur le disque.** Le magasin vit en mémoire et se recopie dans `<espace>/.alfred/etats.sqlite`
//!   (`states_disk.rs`) : au lancement, chaque abonné reçoit tout de suite la dernière valeur connue, avec l’heure de
//!   son dernier changement (`updatedAt`) et de sa dernière lecture réussie (`checkedAt`). Jamais une réponse scellée
//!   (référence de secret), ni un état `persist: false`. Une valeur d’une autre version du contrat (`version` de
//!   l’état ou de l’entité), d’un module retiré ou d’un compte supprimé est oubliée. Sans lecture, un état ne change
//!   pas.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use serde_json::{json, Map, Value};

use crate::error::{arg, opt_arg, AppError, AppResult};
use crate::permissions::Subject;
use crate::space::{EntityDecl, ModuleManifest, Space, StateDecl};
use crate::state::AppState;

/// Événement reçu par les coquilles à chaque changement : `{ keys: [...] }`.
pub const CHANGED: &str = "states:changed";
/// Une valeur plus grosse n’est pas rangée.
const MAX_VALUE: usize = 4 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
/// Taille totale du magasin (et de sa copie sur le disque) : au-delà, les valeurs les plus anciennes partent.
const MAX_TOTAL: usize = 64 * 1024 * 1024;

struct Stored {
    value: Value,
    /// Dernier changement de la valeur.
    at: u64,
    /// Dernière lecture réussie (ou publication), même sans changement : l’âge de la valeur.
    checked: Option<u64>,
    /// Taille de la valeur en JSON.
    size: usize,
    module: String,
    /// Client du compte (vide sans compte) : un compte supprimé oublie ses valeurs.
    client: String,
    /// Version du contrat (état, entité) au moment de l’écriture.
    version: String,
    /// La valeur se garde sur le disque (ni secret, ni état `persist: false`).
    persist: bool,
}

#[derive(Default)]
struct Store {
    entries: HashMap<String, Stored>,
    total: usize,
}

fn store() -> std::sync::MutexGuard<'static, Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(Mutex::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default()
}

/// Portée d’une donnée : espace, mode exemple, compte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub space: String,
    pub examples: bool,
    pub instance: String,
    /// Client du compte (vide sans compte) : n’entre pas dans les clés.
    pub client: String,
}

pub(crate) fn state_key(scope: &Scope, owner: &str, id: &str, sub: &str) -> String {
    format!("etat\u{1f}{}\u{1f}{}\u{1f}{owner}/{id}\u{1f}{}\u{1f}{sub}", scope.space, scope.examples, scope.instance)
}

fn entity_key(scope: &Scope, owner: &str, entity: &str, id: &str) -> String {
    format!("entite\u{1f}{}\u{1f}{}\u{1f}{owner}/{entity}\u{1f}{}\u{1f}{id}", scope.space, scope.examples, scope.instance)
}

/// Paramètres normalisés d’un état : les seuls paramètres déclarés, non nuls, en JSON aux clés triées (`""` pour un
/// état sans paramètres). Deux abonnés avec les mêmes valeurs ont la même sous-clé, quel que soit l’ordre.
pub(crate) fn params_key(declared: &StateDecl, source: &Value) -> String {
    if declared.params.is_empty() {
        return String::new();
    }
    let mut chosen = Map::new();
    for name in declared.param_names() {
        if let Some(value) = source.get(name).filter(|value| !value.is_null()) {
            chosen.insert(name.to_string(), value.clone());
        }
    }
    // `Map` de serde_json garde ses clés triées : la chaîne est stable.
    Value::Object(chosen).to_string()
}

/// Paramètres d’une sous-clé, pour les rendre aux abonnés et à la fonction de rafraîchissement.
pub(crate) fn params_of(sub: &str) -> Value {
    serde_json::from_str::<Value>(sub).ok().filter(Value::is_object).unwrap_or_else(|| json!({}))
}

/// Sous-clé demandée par un abonné : `params`, ou `key` pour un état à un seul paramètre.
fn request_sub(declared: &StateDecl, args: &Value) -> String {
    match args.get("params").filter(|params| params.is_object()) {
        Some(params) => params_key(declared, params),
        None => match (args.get("key").and_then(id_text), declared.param_names().as_slice()) {
            (Some(key), [only]) => params_key(declared, &json!({ *only: key })),
            _ => params_key(declared, &json!({})),
        },
    }
}

/// Texte d’un identifiant ou d’une sous-clé : une chaîne, ou un nombre.
fn id_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Besoin dont le compte entre dans la portée : celui déclaré, sinon le seul besoin du module.
fn need_of(manifest: &ModuleManifest, declared: Option<&str>) -> Option<String> {
    match declared {
        Some(need) => Some(need.to_string()),
        None if manifest.clients.len() == 1 => Some(manifest.clients[0].id.clone()),
        None => None,
    }
}

/// Client et instance réelle du compte : celle demandée, sinon celle par défaut du client relié au besoin.
fn resolve_instance(space: &Space, owner: &str, need: Option<&str>, wanted: Option<String>) -> (String, String) {
    let Some(need) = need else { return (String::new(), String::new()) };
    match crate::clients::client_for(space, owner, need) {
        Ok(def) => {
            let instance = def.effective(wanted.as_deref()).map(|client| client.instance).unwrap_or_else(|_| wanted.unwrap_or_default());
            (def.id, instance)
        }
        Err(_) => (String::new(), wanted.unwrap_or_default()),
    }
}

/// Version du contrat d’un état : la sienne, et celle de son entité pour une liste.
pub(crate) fn state_version(manifest: &ModuleManifest, declared: &StateDecl) -> String {
    let entity = declared
        .entity
        .as_ref()
        .and_then(|id| manifest.entities.iter().find(|entity| &entity.id == id))
        .map(|entity| format!("/e{}", entity.version))
        .unwrap_or_default();
    format!("s{}{entity}", declared.version)
}

pub(crate) fn entity_version(entity: &EntityDecl) -> String {
    format!("e{}", entity.version)
}

/// Ce qu’une écriture range avec la valeur : son module, son compte, sa version, et si elle se garde sur le disque.
pub(crate) struct Meta<'a> {
    module: &'a str,
    client: &'a str,
    version: String,
    persist: bool,
}

impl<'a> Meta<'a> {
    fn state(manifest: &'a ModuleManifest, scope: &'a Scope, declared: &StateDecl) -> Self {
        Self { module: &manifest.id, client: &scope.client, version: state_version(manifest, declared), persist: declared.persist != Some(false) }
    }

    fn entity(module: &'a str, scope: &'a Scope, entity: &EntityDecl) -> Self {
        Self { module, client: &scope.client, version: entity_version(entity), persist: true }
    }
}

/// Ce que désigne un nom : un état ou un type d’entité du module.
pub(crate) enum Target<'a> {
    State(&'a StateDecl),
    Entity(&'a EntityDecl),
}

pub(crate) fn target<'a>(manifest: &'a ModuleManifest, id: &str) -> Option<Target<'a>> {
    if let Some(state) = manifest.states.iter().find(|state| state.id == id) {
        return Some(Target::State(state));
    }
    manifest.entities.iter().find(|entity| entity.id == id).map(Target::Entity)
}

/// Changements d’une opération : clés touchées, et événements du bus.
#[derive(Default)]
pub(crate) struct Changes {
    keys: Vec<String>,
    events: Vec<(String, Value)>,
}

fn set(changes: &mut Changes, key: String, value: Value, event: Option<(String, Value)>, meta: &Meta) {
    let text = value.to_string();
    let size = text.len();
    if size > MAX_VALUE {
        return;
    }
    let now = now_ms();
    let mut store = store();
    crate::states_disk::mark(&key);
    if let Some(stored) = store.entries.get_mut(&key).filter(|stored| stored.value == value) {
        // Même valeur : rien ne change pour les abonnés, mais elle vient d’être lue.
        stored.checked = Some(now);
        stored.version = meta.version.clone();
        return;
    }
    // Une réponse scellée (référence de secret) ne se garde jamais sur le disque.
    let persist = meta.persist && !crate::secret_refs::contains_reference(&text);
    if let Some(old) = store.entries.remove(&key) {
        store.total -= old.size;
    }
    while (store.entries.len() >= MAX_ENTRIES || store.total + size > MAX_TOTAL) && !store.entries.is_empty() {
        let Some(oldest) = store.entries.iter().min_by_key(|(_, stored)| stored.at).map(|(key, _)| key.clone()) else { break };
        if let Some(old) = store.entries.remove(&oldest) {
            store.total -= old.size;
        }
        crate::states_disk::mark(&oldest);
    }
    store.total += size;
    store.entries.insert(
        key.clone(),
        Stored {
            value,
            at: now,
            checked: Some(now),
            size,
            module: meta.module.to_string(),
            client: meta.client.to_string(),
            version: meta.version.clone(),
            persist,
        },
    );
    changes.keys.push(key);
    if let Some(event) = event {
        changes.events.push(event);
    }
}

/// Ligne du disque d’une clé du magasin : à garder, ou à effacer (absente, ou qui ne se garde pas).
fn disk_row(key: &str) -> Option<Option<crate::states_disk::Row>> {
    let store = store();
    Some(store.entries.get(key).filter(|stored| stored.persist).map(|stored| crate::states_disk::Row {
        key: key.to_string(),
        module: stored.module.clone(),
        client: stored.client.clone(),
        version: stored.version.clone(),
        value: stored.value.to_string(),
        at: stored.at,
        checked: stored.checked,
    }))
}

/// Écrit sur le disque ce qui a changé.
pub(crate) fn flush() {
    crate::states_disk::flush(disk_row);
}

/// Ouvre la mémoire de l’espace sur le disque et la charge dans le magasin : appelé quand l’espace s’ouvre. Une
/// valeur d’un module retiré, d’un état ou d’une entité qui n’existe plus, ou d’une autre version, est oubliée.
pub fn open_space(space: &Space) {
    let root = space.root.to_string_lossy().to_string();
    let manifests: HashMap<String, ModuleManifest> =
        space.module_ids().into_iter().filter_map(|id| space.module(&id).ok().map(|manifest| (id, manifest))).collect();
    let keep = |row: &crate::states_disk::Row| expected_version(&manifests, &row.key).is_some_and(|version| version == row.version);
    let rows = match crate::states_disk::open(&root, &space.local_dir(), keep) {
        Ok(rows) => rows,
        Err(error) => {
            log::error!("états gardés sur le disque, {root} : {}", error.message);
            return;
        }
    };
    let mut store = store();
    for row in rows {
        let Ok(value) = serde_json::from_str::<Value>(&row.value) else { continue };
        let size = row.value.len();
        if store.entries.contains_key(&row.key) || store.total + size > MAX_TOTAL || store.entries.len() >= MAX_ENTRIES {
            continue;
        }
        store.total += size;
        store.entries.insert(
            row.key,
            Stored { value, at: row.at, checked: row.checked, size, module: row.module, client: row.client, version: row.version, persist: true },
        );
    }
}

/// Ferme la mémoire d’un espace sur le disque (un autre s’ouvre) : ce qui restait à écrire l’est.
pub fn close_space(root: &str) {
    crate::states_disk::close(root, disk_row);
}

/// Version attendue d’une clé, d’après les manifestes : `None` si son module, son état ou son entité n’existe plus.
fn expected_version(manifests: &HashMap<String, ModuleManifest>, key: &str) -> Option<String> {
    let mut parts = key.split('\u{1f}');
    let kind = parts.next()?;
    let name = parts.nth(2)?;
    let (owner, id) = name.split_once('/')?;
    let manifest = manifests.get(owner)?;
    match kind {
        "etat" => manifest.states.iter().find(|state| state.id == id).map(|state| state_version(manifest, state)),
        "entite" => manifest.entities.iter().find(|entity| entity.id == id).map(entity_version),
        _ => None,
    }
}

/// Oublie les valeurs du magasin d’un espace qui répondent à `matches`, et prévient leurs abonnés.
fn forget(state: &AppState, root: &str, matches: impl Fn(&str, &Stored) -> bool) {
    let gone: Vec<String> = {
        let mut store = store();
        let gone: Vec<String> = store
            .entries
            .iter()
            .filter(|(key, stored)| crate::states_disk::space_of(key) == Some(root) && matches(key, stored))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &gone {
            if let Some(old) = store.entries.remove(key) {
                store.total -= old.size;
            }
        }
        gone
    };
    if !gone.is_empty() {
        state.emit(CHANGED, json!({ "keys": gone }));
    }
}

/// Oublie les valeurs d’un module (retiré de l’espace), en mémoire et sur le disque.
pub fn forget_module(state: &AppState, space: &Space, module: &str) {
    let root = space.root.to_string_lossy().to_string();
    crate::states_disk::delete_where(&root, "module = ?1", &[module]);
    forget(state, &root, |_, stored| stored.module == module);
}

/// Oublie les valeurs d’un compte supprimé (`instance`), ou de tous les comptes d’un client supprimé (`None`).
pub fn forget_client(state: &AppState, space: &Space, client: &str, instance: Option<&str>) {
    let root = space.root.to_string_lossy().to_string();
    match instance {
        Some(instance) => {
            crate::states_disk::delete_where(&root, "client = ?1 AND instance = ?2", &[client, instance]);
            forget(state, &root, |key, stored| stored.client == client && crate::states_disk::instance_of(key) == Some(instance));
        }
        None => {
            crate::states_disk::delete_where(&root, "client = ?1", &[client]);
            forget(state, &root, |_, stored| stored.client == client);
        }
    }
}

/// Dernière lecture réussie de la valeur d’une cible, si elle suit la version de son contrat.
pub(crate) fn checked_of(target: &StateTarget) -> Option<u64> {
    let version = match &target.entity {
        Some(entity) => entity_version(entity),
        None => state_version(&target.manifest, &target.declared),
    };
    store().entries.get(&target.key).filter(|stored| stored.version == version).and_then(|stored| stored.checked)
}

/// Une lecture du fournisseur a réussi : la valeur date de son départ (`at`), même si elle n’a pas changé.
pub(crate) fn mark_checked(key: &str, at: u64) {
    if let Some(stored) = store().entries.get_mut(key) {
        stored.checked = Some(at);
        crate::states_disk::mark(key);
    }
    flush();
}

/// Range un objet sous sa clé d’entité, fusionné champ par champ avec celui déjà rangé (une liste qui rend moins de
/// champs que le détail ne les efface pas). Rend son identifiant.
fn upsert(changes: &mut Changes, scope: &Scope, owner: &str, entity: &EntityDecl, object: &Value) -> Option<String> {
    let fields = object.as_object()?;
    let id = id_text(fields.get(entity.key_field())?)?;
    let key = entity_key(scope, owner, &entity.id, &id);
    let merged = match valid_entry(&key, &entity_version(entity)).map(|(value, _, _)| value) {
        Some(Value::Object(mut old)) => {
            for (name, value) in fields {
                old.insert(name.clone(), value.clone());
            }
            Value::Object(old)
        }
        _ => object.clone(),
    };
    let event = (
        format!("{owner}/entite.{}", entity.id),
        json!({ "entity": format!("{owner}/{}", entity.id), "id": id, "instance": scope.instance, "examples": scope.examples }),
    );
    set(changes, key, merged, Some(event), &Meta::entity(owner, scope, entity));
    Some(id)
}

fn upsert_all(changes: &mut Changes, scope: &Scope, owner: &str, entity: &EntityDecl, value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().filter_map(|item| upsert(changes, scope, owner, entity, item)).collect(),
        Value::Object(_) => upsert(changes, scope, owner, entity, value).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Fusionne des changements dans un état (lecture incrémentale) : pour une liste d’entités, `changed` (ou la liste
/// rendue) met à jour les objets et ajoute en tête les identifiants nouveaux, `removed` retire des identifiants ; pour
/// une valeur objet, les champs rendus remplacent les anciens ; sinon la valeur rendue remplace l’état.
pub(crate) fn merge_state(
    changes: &mut Changes,
    manifest: &ModuleManifest,
    scope: &Scope,
    declared: &StateDecl,
    sub: &str,
    output: &Value,
) -> AppResult<()> {
    let owner = manifest.id.as_str();
    let key = state_key(scope, owner, &declared.id, sub);
    let current = valid_entry(&key, &state_version(manifest, declared)).map(|(value, _, _)| value);
    let merged = match &declared.entity {
        Some(entity_id) => {
            let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id).ok_or_else(|| {
                AppError::new(format!("L’état « {} » liste des « {entity_id} », type d’entité non déclaré.", declared.id))
            })?;
            let (changed, removed) = match output {
                Value::Array(_) => (output.clone(), Value::Null),
                Value::Object(fields) if fields.contains_key("changed") || fields.contains_key("removed") => (
                    fields.get("changed").cloned().unwrap_or_else(|| json!([])),
                    fields.get("removed").cloned().unwrap_or(Value::Null),
                ),
                _ => (declared.items.as_deref().and_then(|field| output.get(field)).cloned().unwrap_or_else(|| json!([])), Value::Null),
            };
            let fresh = upsert_all(changes, scope, owner, entity, &changed);
            let removed: Vec<String> = removed.as_array().into_iter().flatten().filter_map(id_text).collect();
            let mut ids: Vec<String> = current.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(id_text).collect();
            let known: std::collections::HashSet<String> = ids.iter().cloned().collect();
            let added: Vec<String> = fresh.into_iter().filter(|id| !known.contains(id)).collect();
            ids.retain(|id| !removed.contains(id));
            let mut next = added;
            next.extend(ids);
            Value::Array(next.into_iter().map(Value::String).collect())
        }
        None => match (current, output) {
            (Some(Value::Object(mut old)), Value::Object(fields)) => {
                for (name, value) in fields {
                    old.insert(name.clone(), value.clone());
                }
                Value::Object(old)
            }
            _ => output.clone(),
        },
    };
    let event = state_event(owner, declared, scope, sub);
    set(changes, key, merged, Some(event), &Meta::state(manifest, scope, declared));
    Ok(())
}

fn state_event(owner: &str, declared: &StateDecl, scope: &Scope, sub: &str) -> (String, Value) {
    (
        format!("{owner}/etat.{}", declared.id),
        json!({ "state": format!("{owner}/{}", declared.id), "params": params_of(sub), "key": sub, "instance": scope.instance, "examples": scope.examples }),
    )
}

/// Écrit la valeur d’un état : pour une liste d’entités, les objets vont au magasin et l’état garde leurs identifiants.
pub(crate) fn write_state(
    changes: &mut Changes,
    manifest: &ModuleManifest,
    scope: &Scope,
    declared: &StateDecl,
    sub: &str,
    value: &Value,
) -> AppResult<()> {
    let owner = manifest.id.as_str();
    let stored = match &declared.entity {
        Some(entity_id) => {
            let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id).ok_or_else(|| {
                AppError::new(format!("L’état « {} » liste des « {entity_id} », type d’entité non déclaré.", declared.id))
            })?;
            let list = match &declared.items {
                Some(field) => value.get(field).unwrap_or(&Value::Null),
                None => value,
            };
            if !list.is_array() {
                return Err(AppError::new(format!(
                    "L’état « {} » attend une liste d’objets{} : la valeur reçue n’en est pas une.",
                    declared.id,
                    declared.items.as_deref().map(|field| format!(" dans « {field} »")).unwrap_or_default()
                )));
            }
            Value::Array(upsert_all(changes, scope, owner, entity, list).into_iter().map(Value::String).collect())
        }
        None => value.clone(),
    };
    let event = state_event(owner, declared, scope, sub);
    set(changes, state_key(scope, owner, &declared.id, sub), stored, Some(event), &Meta::state(manifest, scope, declared));
    Ok(())
}

/// Annonce les changements aux coquilles, au bus d’événements et aux automatisations déclenchées par un état.
pub(crate) fn announce(state: &std::sync::Arc<AppState>, space: &Space, changes: Changes) {
    flush();
    if changes.keys.is_empty() {
        return;
    }
    state.emit(CHANGED, json!({ "keys": changes.keys }));
    for (event, payload) in changes.events {
        if let Err(error) = crate::module_events::publish_internal(space, &event, &payload) {
            log::error!("bus d’événements, {event} : {}", error.message);
        }
        if event.contains("/etat.") {
            crate::automations::state_changed(state, &payload);
        }
    }
    crate::module_events::kick();
}

/// La sortie d’une fonction met à jour l’état ou l’entité qu’elle déclare (`state`, `entity`, `param`). Appelé par
/// le cœur après chaque fonction qu’il lance (`functions::call_in`) et par la coquille après une fonction TypeScript
/// (`states.feed`). Une fonction qui ne déclare rien ne change rien.
pub fn feed(
    state: &std::sync::Arc<AppState>,
    space: &Space,
    reference: &str,
    input: &Value,
    accounts: Option<&Map<String, Value>>,
    examples: bool,
    output: &Value,
) -> AppResult<()> {
    let Some((owner, id)) = reference.split_once('/') else { return Ok(()) };
    let manifest = space.module(owner)?;
    let Some(declared) = manifest.functions.iter().find(|function| function.id == id) else { return Ok(()) };
    if declared.state.is_none() && declared.entity.is_none() {
        return Ok(());
    }
    let examples = examples || crate::examples::is_on(state, owner);
    let wanted = |need: Option<&str>| -> Option<String> {
        input
            .get("instance")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| need.and_then(|need| accounts.and_then(|accounts| accounts.get(need))).and_then(Value::as_str).map(str::to_string))
    };
    let scope_for = |client: Option<&str>| {
        let need = need_of(&manifest, client);
        let (client, instance) = resolve_instance(space, owner, need.as_deref(), wanted(need.as_deref()));
        Scope { space: space.root.to_string_lossy().to_string(), examples, instance, client }
    };
    let mut changes = Changes::default();
    // Une liste (ou une valeur) : seulement une lecture la remplace.
    if let (Some(state_id), Some(crate::space::Effect::Read)) = (&declared.state, declared.effect) {
        let state_decl = manifest.states.iter().find(|candidate| &candidate.id == state_id).ok_or_else(|| {
            AppError::new(format!("La fonction « {reference} » alimente « {state_id} », état non déclaré dans `states`."))
        })?;
        let sub = params_key(state_decl, input);
        write_state(&mut changes, &manifest, &scope_for(state_decl.client.as_deref()), state_decl, &sub, output)?;
    }
    // Un objet, ou des objets : une lecture d’un seul ticket, ou une écriture qui rend le ticket modifié.
    if let Some(entity_id) = &declared.entity {
        let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id).ok_or_else(|| {
            AppError::new(format!("La fonction « {reference} » met à jour « {entity_id} », entité non déclarée dans `entities`."))
        })?;
        upsert_all(&mut changes, &scope_for(entity.client.as_deref()), owner, entity, output);
    }
    announce(state, space, changes);
    Ok(())
}

/// Nom d’un état ou d’une entité, vu du module qui le demande : « module/id », ou « id » dans son module. Le
/// module ne voit que les siens et ceux de ses dépendances (`requires`).
pub(crate) fn visible(space: &Space, subject: &Subject, name: &str) -> AppResult<(ModuleManifest, String)> {
    let (owner, id) = match name.split_once('/') {
        Some((owner, id)) => (owner.to_string(), id.to_string()),
        None => (subject.module.clone(), name.to_string()),
    };
    if owner != subject.module && !space.module(&subject.module).is_ok_and(|manifest| manifest.requires_module(&owner)) {
        return Err(AppError::new(format!(
            "« {owner}/{id} » est un état du module « {owner} » : déclare `requires: [{{ \"module\": \"{owner}\" }}]` pour t’y abonner."
        )));
    }
    let manifest = space.module(&owner)?;
    if target(&manifest, &id).is_none() {
        return Err(AppError::new(format!(
            "Le module « {owner} » ne déclare ni état ni entité « {id} » (`states`, `entities` de son module.json)."
        )));
    }
    Ok((manifest, id))
}

/// Compte visé par un demandeur : celui qu’il nomme, sinon celui choisi pour le besoin (par la page, ou pour
/// `dépendance/besoin`), sinon celui de sa page, sinon celui par défaut.
pub(crate) fn subject_scope(state: &AppState, space: &Space, subject: &Subject, manifest: &ModuleManifest, client: Option<&str>, args: &Value) -> AppResult<Scope> {
    let need = need_of(manifest, client);
    let wanted = opt_arg::<String>(args, "instance")?.or_else(|| {
        let need = need.as_deref()?;
        let named = if manifest.id == subject.module { need.to_string() } else { format!("{}/{need}", manifest.id) };
        subject.accounts.get(&named).cloned().or_else(|| subject.instance.clone())
    });
    let (client, instance) = resolve_instance(space, &manifest.id, need.as_deref(), wanted);
    Ok(Scope {
        space: space.root.to_string_lossy().to_string(),
        examples: subject.examples || crate::examples::is_on(state, &manifest.id),
        instance,
        client,
    })
}

/// Valeur d’une clé, si elle suit la version du contrat : `(valeur, dernier changement, dernière lecture)`. Une
/// valeur d’une autre version est oubliée : elle sera relue.
fn valid_entry(key: &str, version: &str) -> Option<(Value, u64, Option<u64>)> {
    let mut store = store();
    match store.entries.get(key) {
        Some(stored) if stored.version == version => Some((stored.value.clone(), stored.at, stored.checked)),
        Some(_) => {
            if let Some(old) = store.entries.remove(key) {
                store.total -= old.size;
            }
            crate::states_disk::mark(key);
            None
        }
        None => None,
    }
}

/// Objets d’une liste d’entités, dans l’ordre de ses identifiants (un objet d’une autre version manque).
fn listed(keys: &[String], version: &str) -> Vec<Value> {
    keys.iter().filter_map(|key| valid_entry(key, version)).map(|(object, _, _)| object).collect()
}

/// Valeur courante d’un état (liste rendue avec ses objets) ou d’une entité, avec les clés dont elle dépend.
fn read(state: &AppState, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "name")?;
    let sub = opt_arg::<Value>(args, "key")?.as_ref().and_then(id_text).unwrap_or_default();
    let space = state.space()?;
    let (manifest, id) = visible(&space, &subject, &name)?;
    let owner = manifest.id.clone();
    match target(&manifest, &id) {
        Some(Target::State(declared)) => {
            let scope = subject_scope(state, &space, &subject, &manifest, declared.client.as_deref(), args)?;
            let key = state_key(&scope, &owner, &id, &request_sub(declared, args));
            let refresh = crate::state_refresh::status_of(&key);
            let Some((stored, at, checked)) = valid_entry(&key, &state_version(&manifest, declared)) else {
                return Ok(json!({ "value": null, "empty": true, "deps": [key], "refresh": refresh, "instance": scope.instance }));
            };
            let mut deps = vec![key];
            let value = match (&declared.entity, &stored) {
                (Some(entity_id), Value::Array(ids)) => {
                    let entity = manifest.entities.iter().find(|entity| &entity.id == entity_id);
                    let entity_scope = entity
                        .map(|entity| subject_scope(state, &space, &subject, &manifest, entity.client.as_deref(), args))
                        .transpose()?
                        .unwrap_or_else(|| scope.clone());
                    let keys: Vec<String> =
                        ids.iter().filter_map(id_text).map(|id| entity_key(&entity_scope, &owner, entity_id, &id)).collect();
                    let objects = listed(&keys, &entity.map(entity_version).unwrap_or_default());
                    deps.extend(keys);
                    Value::Array(objects)
                }
                _ => stored,
            };
            Ok(json!({ "value": value, "empty": false, "updatedAt": at, "checkedAt": checked, "deps": deps, "refresh": refresh, "instance": scope.instance }))
        }
        Some(Target::Entity(entity)) => {
            if sub.is_empty() {
                return Err(AppError::new(format!("« {owner}/{id} » est une entité : donne son identifiant dans `key`.")));
            }
            let scope = subject_scope(state, &space, &subject, &manifest, entity.client.as_deref(), args)?;
            let key = entity_key(&scope, &owner, &id, &sub);
            let refresh = crate::state_refresh::status_of(&key);
            let found = valid_entry(&key, &entity_version(entity));
            Ok(json!({
                "value": found.as_ref().map(|(value, _, _)| value.clone()),
                "empty": found.is_none(),
                "updatedAt": found.as_ref().map(|(_, at, _)| *at),
                "checkedAt": found.as_ref().and_then(|(_, _, checked)| *checked),
                "deps": [key],
                "refresh": refresh,
                "instance": scope.instance,
            }))
        }
        None => Err(AppError::new("État inconnu.")),
    }
}

/// Publication par le module déclarant (page, fonction, script) : une valeur d’état, ou un ou des objets.
fn publish(state: &std::sync::Arc<AppState>, args: &Value) -> AppResult<Value> {
    let subject: Subject = arg(args, "subject")?;
    let name: String = arg(args, "name")?;
    let value = args.get("value").cloned().unwrap_or(Value::Null);
    let space = state.space()?;
    let (manifest, id) = visible(&space, &subject, &name)?;
    if manifest.id != subject.module {
        return Err(AppError::new(format!(
            "Seul le module « {} » publie ses états : les autres s’y abonnent.",
            manifest.id
        )));
    }
    let mut changes = Changes::default();
    match target(&manifest, &id) {
        Some(Target::State(declared)) => {
            let scope = subject_scope(state, &space, &subject, &manifest, declared.client.as_deref(), args)?;
            write_state(&mut changes, &manifest, &scope, declared, &request_sub(declared, args), &value)?;
        }
        Some(Target::Entity(entity)) => {
            let scope = subject_scope(state, &space, &subject, &manifest, entity.client.as_deref(), args)?;
            upsert_all(&mut changes, &scope, &manifest.id, entity, &value);
        }
        None => {}
    }
    let changed = changes.keys.len();
    announce(state, &space, changes);
    Ok(json!({ "changed": changed }))
}

/// Valeur courante d’un état, telle que la lit un abonné (liste rendue avec ses objets) : la `current` d’une lecture
/// incrémentale.
pub(crate) fn current_value(manifest: &ModuleManifest, scope: &Scope, declared: &StateDecl, sub: &str) -> Value {
    let Some((stored, _, _)) = valid_entry(&state_key(scope, &manifest.id, &declared.id, sub), &state_version(manifest, declared)) else {
        return Value::Null;
    };
    match (&declared.entity, &stored) {
        (Some(entity_id), Value::Array(ids)) => {
            let version = manifest.entities.iter().find(|entity| &entity.id == entity_id).map(entity_version).unwrap_or_default();
            let keys: Vec<String> = ids.iter().filter_map(id_text).map(|id| entity_key(scope, &manifest.id, entity_id, &id)).collect();
            Value::Array(listed(&keys, &version))
        }
        (_, value) => value.clone(),
    }
}

/// Un état visé par un abonné : son module, sa déclaration, sa portée, sa sous-clé et sa clé dans le magasin.
#[derive(Debug, Clone)]
pub(crate) struct StateTarget {
    pub manifest: ModuleManifest,
    /// L’état ; pour une entité suivie seule, un état sans politique au nom de l’entité.
    pub declared: StateDecl,
    pub scope: Scope,
    /// Paramètres normalisés ; pour une entité, son identifiant.
    pub sub: String,
    pub key: String,
    /// Entité suivie seule (`useAlfredState("jira/ticket", { key })`) : lue par la fonction qui la déclare avec
    /// `param`, au premier abonnement et sur « Actualiser ».
    pub entity: Option<EntityDecl>,
}

impl StateTarget {
    pub fn name(&self) -> String {
        format!("{}/{}", self.manifest.id, self.declared.id)
    }
}

/// L’état que demande un abonné (`name`, `params` ou `key`, `instance`), avec son accord vérifié (module ou
/// dépendance). Une entité n’est pas un état à rafraîchir : refus.
pub(crate) fn state_target(state: &AppState, space: &Space, subject: &Subject, args: &Value) -> AppResult<StateTarget> {
    let name: String = arg(args, "name")?;
    let (manifest, id) = visible(space, subject, &name)?;
    match target(&manifest, &id) {
        Some(Target::State(declared)) => {
            let declared = declared.clone();
            let scope = subject_scope(state, space, subject, &manifest, declared.client.as_deref(), args)?;
            let sub = request_sub(&declared, args);
            let key = state_key(&scope, &manifest.id, &declared.id, &sub);
            Ok(StateTarget { manifest, declared, scope, sub, key, entity: None })
        }
        Some(Target::Entity(entity)) => {
            let entity = entity.clone();
            let Some(sub) = args.get("key").and_then(id_text) else {
                return Err(AppError::new(format!("« {name} » est une entité : donne son identifiant dans `key`.")));
            };
            let scope = subject_scope(state, space, subject, &manifest, entity.client.as_deref(), args)?;
            let key = entity_key(&scope, &manifest.id, &entity.id, &sub);
            let declared = StateDecl { id: entity.id.clone(), description: entity.description.clone(), ..Default::default() };
            Ok(StateTarget { manifest, declared, scope, sub, key, entity: Some(entity) })
        }
        None => Err(AppError::new("État inconnu.")),
    }
}

/// États et entités de l’espace, pour l’agent (`space_overview`) : de quoi s’abonner sans lire les manifestes. Pour
/// chaque état : son fournisseur, sa description, ses paramètres décrits avec un exemple, sa politique, et l’appel à
/// écrire dans une page.
pub fn agent_overview(space: &Space) -> Value {
    let mut states = Vec::new();
    let mut entities = Vec::new();
    for module in space.module_ids() {
        let Ok(manifest) = space.module(&module) else { continue };
        for declared in &manifest.states {
            let name = format!("{module}/{}", declared.id);
            // L’appel montre les paramètres qui ont un exemple ; un paramètre facultatif sans exemple n’y figure pas.
            // Aucun exemple : chaque paramètre apparaît avec « … », à remplir d’après sa description.
            let exemplified: Map<String, Value> = declared
                .params
                .iter()
                .filter_map(|param| match param {
                    crate::space::StateParam::Described(described) => {
                        described.example.clone().map(|value| (param.id().to_string(), value))
                    }
                    crate::space::StateParam::Name(_) => None,
                })
                .collect();
            let example: Map<String, Value> = if exemplified.is_empty() {
                declared.params.iter().map(|param| (param.id().to_string(), json!("…"))).collect()
            } else {
                exemplified
            };
            let call = if example.is_empty() {
                format!("useAlfredState(\"{name}\")")
            } else {
                format!("useAlfredState(\"{name}\", {{ params: {} }})", Value::Object(example))
            };
            states.push(json!({
                "state": name,
                "provider": module,
                "description": declared.description,
                "params": declared.params.iter().map(|param| json!({ "id": param.id(), "description": param.description() })).collect::<Vec<_>>(),
                "entity": declared.entity.as_ref().map(|entity| format!("{module}/{entity}")),
                "refresh": declared.refresh,
                "maxAge": crate::state_refresh::provider_max_age(declared).as_secs(),
                "subscribe": call,
            }));
        }
        for entity in &manifest.entities {
            entities.push(json!({
                "entity": format!("{module}/{}", entity.id),
                "description": entity.description,
                "key": entity.key_field(),
                "version": entity.version,
                "subscribe": format!("useAlfredState(\"{module}/{}\", {{ key }})", entity.id),
            }));
        }
    }
    json!({ "states": states, "entities": entities })
}

/// Redémarrage d’Alfred, pour les tests : le magasin d’un espace se vide (le disque reste).
#[cfg(test)]
pub(crate) fn drop_memory_for_tests(root: &str) {
    let mut store = store();
    store.entries.retain(|key, _| crate::states_disk::space_of(key) != Some(root));
    store.total = store.entries.values().map(|stored| stored.size).sum();
}

#[cfg(all(test, unix))]
pub(crate) fn publish_for_tests(state: &std::sync::Arc<AppState>, args: &Value) -> Value {
    publish(state, args).unwrap()
}

#[cfg(all(test, unix))]
pub(crate) fn read_for_tests(state: &AppState, args: &Value) -> Value {
    read(state, args).unwrap()
}


pub async fn handle(state: &std::sync::Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    if let Some(result) = crate::state_refresh::handle(state, command, args) {
        return Some(result);
    }
    match command {
        // États déclarés par les modules, pour choisir celui qui déclenche une automatisation.
        "states.catalog" => Some((|| {
            let space = state.space()?;
            let mut found = Vec::new();
            for module in space.module_ids() {
                let Ok(manifest) = space.module(&module) else { continue };
                for declared in &manifest.states {
                    found.push(json!({
                        "name": format!("{module}/{}", declared.id),
                        "module": manifest.name,
                        "description": declared.description,
                        "params": declared.params,
                        "refresh": declared.refresh,
                        "maxAge": crate::state_refresh::provider_max_age(declared).as_secs(),
                    }));
                }
            }
            Ok(json!({ "states": found }))
        })()),
        "frame.states.get" => Some(read(state, args)),
        "frame.states.publish" => Some(publish(state, args)),
        // La coquille a exécuté une fonction TypeScript : sa sortie alimente l’état qu’elle déclare.
        "states.feed" => Some((|| {
            let function: String = arg(args, "function")?;
            let space = state.space()?;
            let input = args.get("input").cloned().unwrap_or_else(|| json!({}));
            let examples = args.get("examples").and_then(Value::as_bool).unwrap_or(false);
            let output = args.get("output").cloned().unwrap_or(Value::Null);
            feed(state, &space, &function, &input, args.get("accounts").and_then(Value::as_object), examples, &output)?;
            Ok(Value::Null)
        })()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::{EntityDecl, FunctionDecl, StateDecl};

    fn jira(space: &Space) {
        let mut manifest = ModuleManifest { id: "jira".into(), name: "Jira".into(), ..Default::default() };
        manifest.entities.push(EntityDecl { id: "ticket".into(), key: Some("cle".into()), version: 1, ..Default::default() });
        manifest.states.push(StateDecl { id: "mes-tickets".into(), entity: Some("ticket".into()), ..Default::default() });
        manifest.states.push(StateDecl { id: "suivis".into(), entity: Some("ticket".into()), items: Some("issues".into()), ..Default::default() });
        manifest.states.push(StateDecl { id: "ci".into(), params: vec!["job".into()], ..Default::default() });
        for (id, state, entity, param) in [
            ("mes-tickets", Some("mes-tickets"), None, None),
            ("suivis", Some("suivis"), None, None),
            ("ticket", None, Some("ticket"), Some("cle")),
            ("ci", Some("ci"), None, None),
        ] {
            manifest.functions.push(FunctionDecl {
                id: id.into(),
                effect: Some(crate::space::Effect::Read),
                state: state.map(str::to_string),
                entity: entity.map(str::to_string),
                param: param.map(str::to_string),
                ..Default::default()
            });
        }
        space.write_module(&manifest).unwrap();
        space.write_module(&ModuleManifest { id: "sprint".into(), name: "Sprint".into(), requires: vec![crate::space::Requirement { module: "jira".into(), ..Default::default() }], ..Default::default() }).unwrap();
        space.write_module(&ModuleManifest { id: "suivi".into(), name: "Suivi".into(), requires: vec![crate::space::Requirement { module: "jira".into(), ..Default::default() }], ..Default::default() }).unwrap();
        space.write_module(&ModuleManifest { id: "autre".into(), name: "Autre".into(), ..Default::default() }).unwrap();
    }

    fn page(module: &str) -> Subject {
        Subject { kind: "page".into(), module: module.into(), reference: format!("{module}/accueil"), ..Default::default() }
    }

    fn get(state: &AppState, subject: &Subject, name: &str, key: Option<&str>) -> AppResult<Value> {
        read(state, &json!({ "subject": subject, "name": name, "key": key }))
    }

    #[test]
    fn a_consumer_finds_each_state_its_described_params_and_the_call_to_write() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let mut manifest = ModuleManifest { id: "jira".into(), name: "Jira".into(), ..Default::default() };
        manifest.entities.push(EntityDecl { id: "ticket".into(), key: Some("cle".into()), version: 1, ..Default::default() });
        manifest.states.push(StateDecl {
            id: "tickets-du-filtre".into(),
            description: "Les tickets d’un filtre JQL.".into(),
            entity: Some("ticket".into()),
            params: vec![
                crate::space::StateParam::Described(crate::space::ParamDecl {
                    id: "jql".into(),
                    description: "Filtre JQL des tickets".into(),
                    example: Some(json!("assignee = currentUser()")),
                }),
                // Facultatif, sans exemple : décrit, mais absent de l’appel proposé.
                crate::space::StateParam::Described(crate::space::ParamDecl {
                    id: "page".into(),
                    description: "Page de résultats".into(),
                    example: None,
                }),
            ],
            ..Default::default()
        });
        manifest.states.push(StateDecl { id: "ci".into(), params: vec!["job".into()], ..Default::default() });
        space.write_module(&manifest).unwrap();

        let view = agent_overview(&space);
        let filter = &view["states"][0];
        assert_eq!(filter["state"], json!("jira/tickets-du-filtre"));
        assert_eq!(filter["provider"], json!("jira"));
        assert_eq!(
            filter["params"],
            json!([{ "id": "jql", "description": "Filtre JQL des tickets" }, { "id": "page", "description": "Page de résultats" }])
        );
        assert_eq!(filter["entity"], json!("jira/ticket"));
        assert_eq!(
            filter["subscribe"],
            json!(r#"useAlfredState("jira/tickets-du-filtre", { params: {"jql":"assignee = currentUser()"} })"#)
        );
        assert_eq!(view["entities"][0]["subscribe"], json!(r#"useAlfredState("jira/ticket", { key })"#));

        // Un paramètre sans description est refusé par `check`.
        let problems = crate::function_results::state_problems(&space, "jira");
        assert!(problems.iter().any(|problem| problem["problem"].as_str().unwrap().contains("Décris le paramètre « job »")), "{problems:?}");
        assert!(!problems.iter().any(|problem| problem["problem"].as_str().unwrap().contains("« jql »")));
    }

    #[tokio::test]
    async fn one_ticket_lives_once_and_every_list_shows_its_latest_version() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        state.set_space(Some(space.clone()));
        jira(&space);
        let mut events = state.events.subscribe();

        // Vide tant que personne n’a lu.
        let empty = get(&state, &page("sprint"), "jira/mes-tickets", None).unwrap();
        assert_eq!(empty["empty"], json!(true));

        // Deux listes de deux formes, montrées par deux modules (sprint, suivi), partagent le ticket ALF-1.
        let tickets = json!([{ "cle": "ALF-1", "titre": "Export", "etat": "ouvert" }, { "cle": "ALF-2", "titre": "Menu" }]);
        feed(&state, &space, "jira/mes-tickets", &json!({}), None, false, &tickets).unwrap();
        feed(&state, &space, "jira/suivis", &json!({}), None, false, &json!({ "issues": [{ "cle": "ALF-1" }] })).unwrap();
        let changed = events.recv().await.unwrap();
        assert_eq!(changed.name, CHANGED);
        let mine = get(&state, &page("sprint"), "jira/mes-tickets", None).unwrap();
        assert_eq!(mine["value"][0]["titre"], json!("Export"));
        let followed = get(&state, &page("suivi"), "jira/suivis", None).unwrap();
        assert_eq!(followed["value"], json!([{ "cle": "ALF-1", "titre": "Export", "etat": "ouvert" }]), "fusion : la liste courte n’efface rien");

        // Relire ce seul ticket met à jour les deux listes ; la clé de l’entité est dans leurs dépendances.
        while events.try_recv().is_ok() {}
        feed(&state, &space, "jira/ticket", &json!({ "cle": "ALF-1" }), None, false, &json!({ "cle": "ALF-1", "etat": "fermé" })).unwrap();
        let changed = events.recv().await.unwrap();
        let keys: Vec<String> = serde_json::from_value(changed.payload["keys"].clone()).unwrap();
        assert_eq!(keys.len(), 1, "seul l’objet change");
        for list in [&mine, &followed] {
            assert!(list["deps"].as_array().unwrap().contains(&json!(keys[0])));
        }
        assert_eq!(get(&state, &page("sprint"), "jira/mes-tickets", None).unwrap()["value"][0]["etat"], json!("fermé"));
        assert_eq!(get(&state, &page("suivi"), "jira/suivis", None).unwrap()["value"][0]["etat"], json!("fermé"));
        assert_eq!(get(&state, &page("sprint"), "jira/ticket", Some("ALF-1")).unwrap()["value"]["titre"], json!("Export"));

        // La même valeur ne notifie personne.
        feed(&state, &space, "jira/ticket", &json!({}), None, false, &json!({ "cle": "ALF-1", "etat": "fermé" })).unwrap();
        assert!(events.try_recv().is_err());

        // Sous-clé, mode exemple, isolement entre modules, publication réservée au module déclarant.
        feed(&state, &space, "jira/ci", &json!({ "job": "alfred" }), None, false, &json!({ "etat": "vert" })).unwrap();
        assert_eq!(get(&state, &page("jira"), "ci", Some("alfred")).unwrap()["value"], json!({ "etat": "vert" }));
        assert_eq!(get(&state, &page("jira"), "ci", Some("autre")).unwrap()["empty"], json!(true));
        let sample = Subject { examples: true, ..page("sprint") };
        assert_eq!(get(&state, &sample, "jira/mes-tickets", None).unwrap()["empty"], json!(true));
        assert!(get(&state, &page("autre"), "jira/mes-tickets", None).unwrap_err().message.contains("requires"));
        let refused = publish(&state, &json!({ "subject": page("sprint"), "name": "jira/ci", "key": "alfred", "value": 1 }));
        assert!(refused.unwrap_err().message.contains("Seul le module"));
        publish(&state, &json!({ "subject": page("jira"), "name": "ci", "key": "alfred", "value": { "etat": "rouge" } })).unwrap();
        assert_eq!(get(&state, &page("sprint"), "jira/ci", Some("alfred")).unwrap()["value"]["etat"], json!("rouge"));
    }

    /// Un compte supprimé oublie ses valeurs (mémoire et disque) ; un autre compte du même client garde les siennes.
    #[tokio::test]
    async fn a_deleted_account_forgets_its_values() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        jira(&space);
        state.set_space(Some(space.clone()));
        let manifest = space.module("jira").unwrap();
        let declared = manifest.states.iter().find(|state| state.id == "mes-tickets").unwrap().clone();
        let root = space.root.to_string_lossy().to_string();
        let scope = |instance: &str| Scope { space: root.clone(), examples: false, instance: instance.into(), client: "jira-cloud".into() };
        let mut changes = Changes::default();
        write_state(&mut changes, &manifest, &scope("acme"), &declared, "", &json!([{ "cle": "A-1" }])).unwrap();
        write_state(&mut changes, &manifest, &scope("perso"), &declared, "", &json!([{ "cle": "P-1" }])).unwrap();
        announce(&state, &space, changes);
        let key = |instance: &str| state_key(&scope(instance), "jira", "mes-tickets", "");
        assert!(store().entries.contains_key(&key("acme")));

        forget_client(&state, &space, "jira-cloud", Some("acme"));
        assert!(!store().entries.contains_key(&key("acme")), "le compte supprimé est oublié");
        assert!(store().entries.contains_key(&key("perso")), "l’autre compte garde ses valeurs");
        state.set_space(None);
        drop_memory_for_tests(&root);
        state.set_space(Some(space.clone()));
        assert!(!store().entries.contains_key(&key("acme")), "oublié sur le disque aussi");
        assert_eq!(current_value(&manifest, &scope("perso"), &declared, ""), json!([{ "cle": "P-1" }]));
        forget_client(&state, &space, "jira-cloud", None);
        assert!(!store().entries.contains_key(&key("perso")), "client supprimé : tous ses comptes");
    }
}
