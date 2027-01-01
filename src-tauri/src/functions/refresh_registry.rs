//! Les cibles suivies : abonnements, état du rafraîchissement de chacune, prochaine lecture. La boucle qui lit est
//! dans `state_refresh.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::functions::state_age::{period, provider_max_age, FAR};
use crate::functions::state_store::checked_of;
use crate::functions::state_targets::StateTarget;
use crate::kernel::state::AppState;

/// Un abonnement de page non renouvelé par sa coquille expire.
pub const PAGE_TTL: Duration = Duration::from_secs(90);

pub(super) struct Subscription {
    pub(super) target: StateTarget,
    /// Qui s’abonne : `page module/page`, `fonction module/fonction`.
    pub(super) by: String,
    pub(super) expires: Instant,
}

/// État du rafraîchissement d’une cible.
#[derive(Debug, Clone)]
pub(super) struct Status {
    pub(super) next: Instant,
    pub(super) running: bool,
    pub(super) runs: u64,
    pub(super) failures: u32,
    pub(super) last_run_at: Option<u64>,
    pub(super) last_ok_at: Option<u64>,
    pub(super) last_error: Option<String>,
    /// Une lecture sans politique a déjà été faite (état vide au premier abonnement).
    pub(super) loaded: bool,
    /// Lecture demandée maintenant (« Actualiser », écriture du module), même pour un état sans politique.
    pub(super) forced: bool,
}

impl Status {
    /// Une cible qu’on se met à suivre : sa prochaine lecture dépend de l’âge de sa valeur connue (disque compris).
    pub(super) fn for_target(target: &StateTarget) -> Self {
        let checked = checked_of(target);
        Self {
            next: Instant::now() + due_in(target, checked),
            running: false,
            runs: 0,
            failures: 0,
            last_run_at: None,
            last_ok_at: checked,
            last_error: None,
            loaded: false,
            forced: false,
        }
    }
}

/// Âge maximal d’une valeur : celui choisi par l’utilisateur (la page Activité), sinon celui du fournisseur
/// (`maxAge`), sinon sa période (`refresh.every`), sinon [`DEFAULT_MAX_AGE`].
pub(crate) fn max_age(target: &StateTarget) -> Duration {
    crate::functions::states_disk::override_of(&target.scope.space, &target.name())
        .map_or_else(|| provider_max_age(&target.declared), period)
}

/// Dans combien de temps la cible est à relire, d’après sa dernière lecture réussie (`checked`, ms). Vide ou
/// périmée : maintenant. Fraîche : à sa période s’il en a une (comptée depuis cette lecture), sinon jamais.
fn due_in(target: &StateTarget, checked: Option<u64>) -> Duration {
    let Some(checked) = checked else { return Duration::ZERO };
    let age = Duration::from_millis(crate::kernel::clock::now_ms().saturating_sub(checked));
    let max_age = max_age(target);
    if age >= max_age {
        return Duration::ZERO;
    }
    match &target.declared.refresh {
        Some(refresh) => {
            let every = period(refresh.every);
            let left = if age < every { every - age } else { every };
            left.min(max_age - age)
        }
        None => FAR,
    }
}

/// La cible est-elle périmée (ou vide) ?
pub(super) fn is_stale(target: &StateTarget) -> bool {
    due_in(target, checked_of(target)).is_zero()
}

#[derive(Default)]
pub(super) struct Registry {
    pub(super) subscriptions: HashMap<String, Subscription>,
    pub(super) statuses: HashMap<String, Status>,
    pub(super) last_start: Option<Instant>,
}

pub(super) fn registry() -> std::sync::MutexGuard<'static, Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Mutex::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Réveille la boucle : un abonné attend une lecture, elle part sans attendre le prochain passage.
pub(super) fn wake() -> &'static tokio::sync::Notify {
    static WAKE: OnceLock<tokio::sync::Notify> = OnceLock::new();
    WAKE.get_or_init(tokio::sync::Notify::new)
}

fn new_id() -> String {
    use rand::Rng;
    let suffix: String = rand::rng().sample_iter(rand::distr::Alphanumeric).take(16).map(char::from).collect();
    format!("abo-{suffix}")
}

/// État du rafraîchissement d’une cible, pour ses abonnés (`refresh` de `frame.states.get`).
pub fn status_of(key: &str) -> Value {
    let registry = registry();
    let Some(status) = registry.statuses.get(key) else { return Value::Null };
    let next_in = status.next.saturating_duration_since(Instant::now()).as_millis() as u64;
    json!({
        "running": status.running,
        "lastRunAt": status.last_run_at,
        "lastOkAt": status.last_ok_at,
        "lastError": status.last_error,
        "failures": status.failures,
        "nextAt": crate::kernel::clock::now_ms() + next_in,
        "runs": status.runs,
    })
}

/// Abonne `by` à un état : rend l’identifiant de l’abonnement. Le premier abonné d’une cible lance sa lecture.
/// Une cible déjà suivie (par un autre abonné) mais périmée se relit pour le nouveau venu.
pub fn subscribe(target: StateTarget, by: &str, ttl: Duration) -> String {
    let id = new_id();
    let stale = is_stale(&target);
    let mut registry = registry();
    let key = target.key.clone();
    match registry.statuses.get_mut(&key) {
        Some(status) if stale && !status.running => status.next = Instant::now(),
        Some(_) => {}
        None => {
            let status = Status::for_target(&target);
            registry.statuses.insert(key, status);
        }
    }
    registry.subscriptions.insert(id.clone(), Subscription { target, by: by.to_string(), expires: Instant::now() + ttl });
    wake().notify_one();
    id
}

/// Retour sur une page (ou ouverture) : ses états périmés se relisent ; les frais ne bougent pas.
pub fn revisit(ids: &[String]) -> usize {
    let targets: Vec<StateTarget> = {
        let registry = registry();
        ids.iter().filter_map(|id| registry.subscriptions.get(id)).map(|subscription| subscription.target.clone()).collect()
    };
    let stale: Vec<String> = targets.iter().filter(|target| is_stale(target)).map(|target| target.key.clone()).collect();
    let mut registry = registry();
    let mut count = 0;
    for key in stale {
        if let Some(status) = registry.statuses.get_mut(&key).filter(|status| !status.running) {
            status.next = Instant::now();
            count += 1;
        }
    }
    if count > 0 {
        wake().notify_one();
    }
    count
}

/// L’âge maximal d’un état a changé : ses cibles suivies recalculent leur prochaine lecture.
pub(super) fn rescheduled(name: &str) {
    let targets: Vec<StateTarget> = {
        let registry = registry();
        registry.subscriptions.values().filter(|subscription| subscription.target.name() == name).map(|subscription| subscription.target.clone()).collect()
    };
    let due: Vec<(String, Duration)> =
        targets.iter().map(|target| (target.key.clone(), due_in(target, checked_of(target)))).collect();
    let mut registry = registry();
    for (key, due) in due {
        if let Some(status) = registry.statuses.get_mut(&key).filter(|status| !status.running) {
            status.next = Instant::now() + due;
        }
    }
}

pub fn unsubscribe(id: &str) -> bool {
    registry().subscriptions.remove(id).is_some()
}

/// La coquille renouvelle les abonnements de ses pages ouvertes.
pub fn renew(ids: &[String]) -> usize {
    let mut registry = registry();
    let until = Instant::now() + PAGE_TTL;
    let mut renewed = 0;
    for id in ids {
        if let Some(subscription) = registry.subscriptions.get_mut(id) {
            subscription.expires = until;
            renewed += 1;
        }
    }
    renewed
}

/// Relit maintenant une cible suivie (« Actualiser ») : elle part au prochain passage de la boucle. Une lecture en
/// cours en tient lieu : une seule pour tous.
pub fn refresh_now(key: &str) -> bool {
    let mut registry = registry();
    let Some(status) = registry.statuses.get_mut(key) else { return false };
    if !status.running {
        status.next = Instant::now();
        status.forced = true;
        wake().notify_one();
    }
    true
}

/// Lectures terminées d’une cible : la page attend la suivante après « Actualiser ».
pub(super) fn runs_of(key: &str) -> u64 {
    registry().statuses.get(key).map(|status| status.runs).unwrap_or(0)
}

/// Une écriture du module : les états qu’elle déclare changer (`touches`) se relisent, une lecture par cible ; sans
/// déclaration, tous les états suivis du module. Une écriture qui rend son objet (`entity`) ne fait rien relire : sa
/// sortie met l’entité à jour.
pub fn module_written(state: &AppState, module: &str, function: Option<&str>) {
    let touches: Option<Vec<String>> = function.and_then(|function| {
        let space = state.try_space()?;
        let manifest = space.module(module).ok()?;
        manifest.functions.iter().find(|declared| declared.id == function).and_then(|declared| declared.touches.clone())
    });
    let root = state.try_space().map(|space| space.root.to_string_lossy().to_string()).unwrap_or_default();
    let mut registry = registry();
    let keys: Vec<String> = registry
        .subscriptions
        .values()
        .filter(|subscription| subscription.target.manifest.id == module && subscription.target.scope.space == root)
        .filter(|subscription| touches.as_ref().is_none_or(|touched| touched.contains(&subscription.target.declared.id)))
        .map(|subscription| subscription.target.key.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    for key in keys {
        if let Some(status) = registry.statuses.get_mut(&key).filter(|status| !status.running) {
            status.next = Instant::now();
            status.forced = true;
            wake().notify_one();
        }
    }
}

#[cfg(all(test, unix))]
pub(crate) fn is_tracked(key: &str) -> bool {
    registry().statuses.contains_key(key)
}

/// Redémarrage d’Alfred, pour les tests : plus d’abonnement ni de rafraîchissement dans cet espace.
#[cfg(all(test, unix))]
pub(crate) fn drop_registry_for_tests(root: &str) {
    let mut registry = registry();
    registry.subscriptions.retain(|_, subscription| subscription.target.scope.space != root);
    registry.statuses.retain(|key, _| crate::functions::states_disk::space_of(key) != Some(root));
}
