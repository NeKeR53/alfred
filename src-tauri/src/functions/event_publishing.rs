//! Publier un événement : ses abonnés, la file des livraisons, et le réveil du livreur (`module_events.rs`).

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::functions::adapters::module_events_store as store;
use crate::functions::api::EventFollowers;
use crate::kernel::error::{AppError, AppResult};
use crate::kernel::space::Space;

/// Livraisons terminées gardées.
const KEEP: i64 = 2_000;

/// Contenu d’un événement : 256 Ko au plus (un événement signale, il ne transporte pas un fichier).
const MAX_PAYLOAD: usize = 256 * 1024;

/// « module/événement » d’un abonnement, l’événement local étant écrit sans module.
pub(super) fn qualified(module: &str, event: &str) -> String {
    if event.contains('/') { event.to_string() } else { format!("{module}/{event}") }
}

/// Abonnés d’un événement : « module/fonction ».
pub fn subscribers(space: &Space, event: &str) -> Vec<String> {
    let mut found = Vec::new();
    for module in space.module_ids() {
        let Ok(manifest) = space.module(&module) else { continue };
        for subscription in &manifest.events.subscribes {
            if qualified(&module, &subscription.event) == event {
                found.push(format!("{module}/{}", subscription.function));
            }
        }
    }
    found
}

/// Publie un événement déclaré par le module : une livraison par abonné, dans l’ordre de publication.
pub fn publish(followers: &dyn EventFollowers, space: &Space, module: &str, id: &str, payload: &Value) -> AppResult<Value> {
    let manifest = space.module(module)?;
    if !manifest.events.publishes.iter().any(|event| event.id == id) {
        return Err(AppError::new(format!(
            "L’événement « {id} » n’est pas déclaré dans `events.publishes` du module « {module} »."
        )));
    }
    let text = payload.to_string();
    if text.len() > MAX_PAYLOAD {
        return Err(AppError::new("Contenu d’événement trop gros (256 Ko au plus) : transmettre un identifiant, pas les données."));
    }
    let event = format!("{module}/{id}");
    let targets = subscribers(space, &event);
    let db = store::open(space)?;
    let now = crate::kernel::app_db::now();
    for subscriber in &targets {
        store::add_pending(&db, &event, &text, subscriber, &now)?;
    }
    store::prune_finished(&db, KEEP)?;
    // Les conversations d’agent qui attendent cet événement sont relancées (suivis, `ai.watch`).
    followers.event_published(space, &event, payload);
    Ok(json!({ "event": event, "subscribers": targets.len() }))
}

/// Changement d’un état partagé (`module/etat.<id>`) ou d’une entité (`module/entite.<id>`), publié par le magasin
/// des états (`state_writing.rs`) : livré comme un événement déclaré aux fonctions abonnées (`events.subscribes`).
pub fn publish_internal(space: &Space, event: &str, payload: &Value) -> AppResult<()> {
    let targets = subscribers(space, event);
    if targets.is_empty() {
        return Ok(());
    }
    let db = store::open(space)?;
    let now = crate::kernel::app_db::now();
    let text = payload.to_string();
    for subscriber in &targets {
        store::add_pending(&db, &event, &text, subscriber, &now)?;
    }
    Ok(())
}

pub(super) struct Courier {
    pub(super) wake: tokio::sync::Notify,
    /// Abonnés en cours de livraison : un seul événement à la fois par abonné, pour garder l’ordre.
    pub(super) busy: Mutex<HashSet<String>>,
}

pub(super) fn courier() -> &'static Courier {
    static COURIER: OnceLock<Courier> = OnceLock::new();
    COURIER.get_or_init(|| Courier { wake: tokio::sync::Notify::new(), busy: Mutex::new(HashSet::new()) })
}

pub fn kick() {
    courier().wake.notify_one();
}
