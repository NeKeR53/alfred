//! Le magasin des états : la mémoire, ses limites, sa copie sur le disque et ce qu’elle oublie.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::functions::state_targets::{entity_key, entity_version, id_text, state_key, state_version, Scope, StateTarget};
use crate::kernel::space::Space;
use crate::kernel::state::AppState;
use crate::space::api::{EntityDecl, ModuleManifest, StateDecl};

/// Événement reçu par les coquilles à chaque changement : `{ keys: [...] }`.
pub const CHANGED: &str = "states:changed";

/// Une valeur plus grosse n’est pas rangée.
const MAX_VALUE: usize = 4 * 1024 * 1024;

const MAX_ENTRIES: usize = 20_000;

/// Taille totale du magasin (et de sa copie sur le disque) : au-delà, les valeurs les plus anciennes partent.
const MAX_TOTAL: usize = 64 * 1024 * 1024;

pub(super) struct Stored {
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
pub(super) struct Store {
    pub(super) entries: HashMap<String, Stored>,
    total: usize,
}

pub(super) fn store() -> std::sync::MutexGuard<'static, Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(Mutex::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Ce qu’une écriture range avec la valeur : son module, son compte, sa version, et si elle se garde sur le disque.
pub(crate) struct Meta<'a> {
    module: &'a str,
    client: &'a str,
    version: String,
    persist: bool,
}

impl<'a> Meta<'a> {
    pub(super) fn state(manifest: &'a ModuleManifest, scope: &'a Scope, declared: &StateDecl) -> Self {
        Self { module: &manifest.id, client: &scope.client, version: state_version(manifest, declared), persist: declared.persist != Some(false) }
    }

    pub(super) fn entity(module: &'a str, scope: &'a Scope, entity: &EntityDecl) -> Self {
        Self { module, client: &scope.client, version: entity_version(entity), persist: true }
    }
}

/// Changements d’une opération : clés touchées, et événements du bus.
#[derive(Default)]
pub(crate) struct Changes {
    pub(super) keys: Vec<String>,
    pub(super) events: Vec<(String, Value)>,
}

pub(super) fn set(changes: &mut Changes, key: String, value: Value, event: Option<(String, Value)>, meta: &Meta) {
    let text = value.to_string();
    let size = text.len();
    if size > MAX_VALUE {
        return;
    }
    let now = crate::kernel::clock::now_ms();
    let mut store = store();
    crate::functions::states_disk::mark(&key);
    if let Some(stored) = store.entries.get_mut(&key).filter(|stored| stored.value == value) {
        // Même valeur : rien ne change pour les abonnés, mais elle vient d’être lue.
        stored.checked = Some(now);
        stored.version = meta.version.clone();
        return;
    }
    // Une réponse scellée (référence de secret) ne se garde jamais sur le disque.
    let persist = meta.persist && !crate::accounts::api::contains_reference(&text);
    if let Some(old) = store.entries.remove(&key) {
        store.total -= old.size;
    }
    while (store.entries.len() >= MAX_ENTRIES || store.total + size > MAX_TOTAL) && !store.entries.is_empty() {
        let Some(oldest) = store.entries.iter().min_by_key(|(_, stored)| stored.at).map(|(key, _)| key.clone()) else { break };
        if let Some(old) = store.entries.remove(&oldest) {
            store.total -= old.size;
        }
        crate::functions::states_disk::mark(&oldest);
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
fn disk_row(key: &str) -> Option<Option<crate::functions::states_disk::Row>> {
    let store = store();
    Some(store.entries.get(key).filter(|stored| stored.persist).map(|stored| crate::functions::states_disk::Row {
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
    crate::functions::states_disk::flush(disk_row);
}

/// Ouvre la mémoire de l’espace sur le disque et la charge dans le magasin : appelé quand l’espace s’ouvre. Une
/// valeur d’un module retiré, d’un état ou d’une entité qui n’existe plus, ou d’une autre version, est oubliée.
pub fn open_space(space: &Space) {
    let root = space.root.to_string_lossy().to_string();
    let manifests: HashMap<String, ModuleManifest> =
        space.module_ids().into_iter().filter_map(|id| space.module(&id).ok().map(|manifest| (id, manifest))).collect();
    let keep = |row: &crate::functions::states_disk::Row| expected_version(&manifests, &row.key).is_some_and(|version| version == row.version);
    let rows = match crate::functions::states_disk::open(&root, &space.local_dir(), keep) {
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
    crate::functions::states_disk::close(root, disk_row);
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
pub(super) fn forget(state: &AppState, root: &str, matches: impl Fn(&str, &Stored) -> bool) {
    let gone: Vec<String> = {
        let mut store = store();
        let gone: Vec<String> = store
            .entries
            .iter()
            .filter(|(key, stored)| crate::functions::states_disk::space_of(key) == Some(root) && matches(key, stored))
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
    crate::functions::states_disk::delete(&root, crate::functions::states_disk::Gone::Module(module));
    forget(state, &root, |_, stored| stored.module == module);
}

/// Oublie les valeurs d’un compte supprimé (`instance`), ou de tous les comptes d’un client supprimé (`None`).
pub fn forget_client(state: &AppState, space: &Space, client: &str, instance: Option<&str>) {
    let root = space.root.to_string_lossy().to_string();
    match instance {
        Some(instance) => {
            crate::functions::states_disk::delete(&root, crate::functions::states_disk::Gone::Account(client, instance));
            forget(state, &root, |key, stored| stored.client == client && crate::functions::states_disk::instance_of(key) == Some(instance));
        }
        None => {
            crate::functions::states_disk::delete(&root, crate::functions::states_disk::Gone::Client(client));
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
        crate::functions::states_disk::mark(key);
    }
    flush();
}

/// Valeur d’une clé, si elle suit la version du contrat : `(valeur, dernier changement, dernière lecture)`. Une
/// valeur d’une autre version est oubliée : elle sera relue.
pub(super) fn valid_entry(key: &str, version: &str) -> Option<(Value, u64, Option<u64>)> {
    let mut store = store();
    match store.entries.get(key) {
        Some(stored) if stored.version == version => Some((stored.value.clone(), stored.at, stored.checked)),
        Some(_) => {
            if let Some(old) = store.entries.remove(key) {
                store.total -= old.size;
            }
            crate::functions::states_disk::mark(key);
            None
        }
        None => None,
    }
}

/// Objets d’une liste d’entités, dans l’ordre de ses identifiants (un objet d’une autre version manque).
pub(super) fn listed(keys: &[String], version: &str) -> Vec<Value> {
    keys.iter().filter_map(|key| valid_entry(key, version)).map(|(object, _, _)| object).collect()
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

/// Redémarrage d’Alfred, pour les tests : le magasin d’un espace se vide (le disque reste).
#[cfg(test)]
pub(crate) fn drop_memory_for_tests(root: &str) {
    let mut store = store();
    store.entries.retain(|key, _| crate::functions::states_disk::space_of(key) != Some(root));
    store.total = store.entries.values().map(|stored| stored.size).sum();
}
