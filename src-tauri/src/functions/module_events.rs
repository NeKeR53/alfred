//! Événements entre modules. Un module publie un événement qu’il a déclaré (« ticket-cree ») ; les modules qui s’y
//! abonnent reçoivent son contenu dans une de leurs fonctions. Le module qui publie ne connaît pas ses abonnés :
//! c’est ce qui remplace l’appel direct à la fonction d’un autre module.
//!
//! La livraison passe par une file gardée dans la base de l’espace : elle survit à une fermeture d’Alfred, garde
//! l’ordre des événements pour chaque abonné et retente trois fois une fonction qui échoue. Un module qui s’abonne
//! à un autre sans en dépendre (`requires`) doit en avoir l’accord de l’utilisateur, demandé à la première
//! livraison.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

use crate::agents::api::Delegations;
use crate::functions::adapters::module_events_store as store;
use crate::kernel::error::{arg, opt_arg, AppError, AppResult};
use crate::accounts::api::Subject;
use crate::kernel::quiet::Quiet;
use crate::kernel::space::{valid_id, Space};
use crate::kernel::state::AppState;

const ATTEMPTS: i64 = 3;
/// Pause avant un nouvel essai, multipliée par le nombre d’essais faits. Courte en essai : on y compte les essais.
const RETRY_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 2000 });
/// Livraisons terminées gardées.
const KEEP: i64 = 2_000;
/// Contenu d’un événement : 256 Ko au plus (un événement signale, il ne transporte pas un fichier).
const MAX_PAYLOAD: usize = 256 * 1024;

/// « module/événement » d’un abonnement, l’événement local étant écrit sans module.
fn qualified(module: &str, event: &str) -> String {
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
pub fn publish(delegations: &dyn Delegations, space: &Space, module: &str, id: &str, payload: &Value) -> AppResult<Value> {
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
    delegations.event_published(space, &event, payload);
    Ok(json!({ "event": event, "subscribers": targets.len() }))
}

/// Changement d’un état partagé (`module/etat.<id>`) ou d’une entité (`module/entite.<id>`), publié par le magasin
/// des états (`states.rs`) : livré comme un événement déclaré aux fonctions abonnées (`events.subscribes`).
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

/// Événement d’un état ou d’une entité déclaré par le module : `etat.<id>` ou `entite.<id>`.
fn state_event(space: &Space, module: &str, id: &str) -> bool {
    let Ok(manifest) = space.module(module) else { return false };
    match (id.strip_prefix("etat."), id.strip_prefix("entite.")) {
        (Some(state), _) => manifest.states.iter().any(|declared| declared.id == state),
        (_, Some(entity)) => manifest.entities.iter().any(|declared| declared.id == entity),
        _ => false,
    }
}

/// Occurrences publiées, pour la règle « une fois par occurrence observée » : la première publication d’un
/// identifiant d’occurrence rend vrai, les suivantes faux. Les 10 000 dernières sont gardées.
pub fn first_occurrence(space: &Space, event: &str, occurrence: &str) -> AppResult<bool> {
    if occurrence.is_empty() || occurrence.len() > 200 {
        return Err(AppError::new("L’identifiant d’occurrence fait de 1 à 200 caractères."));
    }
    let db = store::open(space)?;
    store::add_occurrence(&db, event, occurrence)
}

/// Problèmes de déclaration, pour `check` : abonnement à un événement que personne ne déclare, fonction absente.
pub fn problems(space: &Space, only: Option<&str>) -> Vec<Value> {
    let mut problems = Vec::new();
    let modules = space.module_ids();
    let declared = |event: &str| -> bool {
        let Some((module, id)) = event.split_once('/') else { return false };
        state_event(space, module, id)
            || space.module(module).is_ok_and(|manifest| manifest.events.publishes.iter().any(|published| published.id == id))
    };
    for module in modules.iter().filter(|module| only.is_none_or(|only| only == module.as_str())) {
        let Ok(manifest) = space.module(module) else { continue };
        for event in &manifest.events.publishes {
            if !valid_id(&event.id) {
                problems.push(json!({ "module": module, "event": event.id, "problem": "Identifiant d’événement invalide : minuscules, chiffres et tirets." }));
            }
        }
        for subscription in &manifest.events.subscribes {
            let event = qualified(module, &subscription.event);
            if !declared(&event) {
                problems.push(json!({
                    "module": module,
                    "event": event,
                    "problem": "Aucun module ne déclare cet événement dans `events.publishes` : l’abonnement ne recevra rien.",
                }));
            }
            if !manifest.functions.iter().any(|function| function.id == subscription.function) {
                problems.push(json!({
                    "module": module,
                    "event": event,
                    "problem": format!("La fonction « {} » n’est pas déclarée dans le module (identifiant local, sans « module/ »).", subscription.function),
                }));
            }
        }
    }
    problems
}

// ---------------------------------------------------------------------------------------------------------------
// Livraison
// ---------------------------------------------------------------------------------------------------------------

struct Courier {
    wake: tokio::sync::Notify,
    /// Abonnés en cours de livraison : un seul événement à la fois par abonné, pour garder l’ordre.
    busy: Mutex<HashSet<String>>,
}

fn courier() -> &'static Courier {
    static COURIER: OnceLock<Courier> = OnceLock::new();
    COURIER.get_or_init(|| Courier { wake: tokio::sync::Notify::new(), busy: Mutex::new(HashSet::new()) })
}

pub fn kick() {
    courier().wake.notify_one();
}

pub fn start(state: Arc<AppState>) {
    static QUIET: Quiet = Quiet::new();
    crate::kernel::blocking::spawn(async move {
        loop {
            let woken = tokio::time::timeout(Duration::from_secs(5), courier().wake.notified()).await.is_ok();
            if let Some(space) = state.try_space() {
                if let Err(error) = QUIET.look(&space, "", woken, || dispatch_pending(&state, &space)) {
                    log::error!("événements : {}", error.message);
                }
            }
        }
    });
}

/// Rend `true` si aucune livraison n’attend.
fn dispatch_pending(state: &Arc<AppState>, space: &Space) -> AppResult<bool> {
    let db = store::open(space)?;
    let waiting = store::waiting_subscribers(&db)?;
    let idle = waiting.is_empty();
    for subscriber in waiting {
        {
            let mut busy = courier().busy.lock().map_err(|_| AppError::new("Événements indisponibles."))?;
            if !busy.insert(subscriber.clone()) {
                continue;
            }
        }
        let state = state.clone();
        let space = space.clone();
        crate::kernel::blocking::spawn(async move {
            if let Err(error) = deliver_all(&state, &space, &subscriber).await {
                log::error!("livraison à {subscriber} : {}", error.message);
            }
            if let Ok(mut busy) = courier().busy.lock() {
                busy.remove(&subscriber);
            }
            state.emit("events:changed", Value::Null);
        });
    }
    Ok(idle)
}

/// L’abonné a-t-il le droit de recevoir cet événement ? Son propre module ou une dépendance : oui ; sinon,
/// l’accord de l’utilisateur, demandé une fois.
async fn authorized(state: &Arc<AppState>, space: &Space, subscriber: &str, event: &str) -> AppResult<()> {
    let (module, _) = subscriber.split_once('/').unwrap_or_default();
    let (publisher, id) = event.split_once('/').unwrap_or_default();
    if module == publisher || space.module(module).is_ok_and(|manifest| manifest.requires_module(publisher)) {
        return Ok(());
    }
    let subject = Subject {
        kind: "function".into(),
        module: module.to_string(),
        reference: format!("{module}/*"),
        instance: None,
        ..Default::default()
    };
    let name = space.module(publisher).map(|manifest| manifest.name).unwrap_or_else(|_| publisher.to_string());
    state.port::<dyn crate::accounts::api::Consents>().ensure(state, &subject, &format!("event:{event}"), &format!("l’événement « {id} » du module {name}")).await
}

async fn deliver_all(state: &Arc<AppState>, space: &Space, subscriber: &str) -> AppResult<()> {
    loop {
        if state.try_space().is_none_or(|current| current.root != space.root) {
            return Ok(());
        }
        let next: Option<(i64, String, String, String, i64)> = {
            let db = store::open(space)?;
            store::next_pending(&db, subscriber)?
        };
        let Some((id, event, payload, published_at, attempts)) = next else { return Ok(()) };
        let mark = |status: &str, attempts: i64, error: Option<&str>| -> AppResult<()> {
            store::mark(&store::open(space)?, id, status, attempts, error)
        };
        if let Err(error) = authorized(state, space, subscriber, &event).await {
            mark("refused", attempts, Some(&error.message))?;
            crate::functions::journal(state, "event", subscriber, false, None, &format!("{event} non livré : {}", error.message), None);
            continue;
        }
        let input = json!({
            "event": event,
            "from": event.split_once('/').map(|(module, _)| module).unwrap_or_default(),
            "payload": serde_json::from_str::<Value>(&payload).unwrap_or(Value::Null),
            "publishedAt": published_at,
        });
        let started = std::time::Instant::now();
        match crate::functions::call(state, subscriber, input, "événement").await {
            Ok(_) => {
                mark("done", attempts + 1, None)?;
                crate::functions::journal(
                    state,
                    "event",
                    subscriber,
                    true,
                    Some(started.elapsed().as_millis() as u64),
                    &format!("{event} livré"),
                    Some(&json!({ "delivery": id })),
                );
            }
            Err(error) => {
                let attempts = attempts + 1;
                if attempts >= ATTEMPTS {
                    mark("failed", attempts, Some(&error.message))?;
                    crate::functions::journal(
                        state,
                        "event",
                        subscriber,
                        false,
                        None,
                        &format!("{event} non livré après {ATTEMPTS} essais : {}", error.message),
                        Some(&json!({ "delivery": id, "error": error.message })),
                    );
                } else {
                    mark("pending", attempts, Some(&error.message))?;
                    tokio::time::sleep(RETRY_PAUSE * attempts as u32).await;
                }
            }
        }
    }
}

pub async fn handle(state: &Arc<AppState>, command: &str, args: &Value) -> Option<AppResult<Value>> {
    let result = match command {
        "frame.events.publish" => (|| {
            let subject: Subject = arg(args, "subject")?;
            let id: String = arg(args, "event")?;
            let space = state.space()?;
            // Une occurrence déjà publiée (même identifiant pour cet événement) ne l’est pas une seconde fois.
            if let Some(occurrence) = opt_arg::<String>(args, "occurrence")? {
                if !first_occurrence(&space, &format!("{}/{id}", subject.module), &occurrence)? {
                    return Ok(json!({ "event": format!("{}/{id}", subject.module), "subscribers": 0, "duplicate": true }));
                }
            }
            let payload = args.get("payload").unwrap_or(&Value::Null);
            let delegations = state.port::<dyn Delegations>();
            let result = publish(delegations.as_ref(), &space, &subject.module, &id, payload)?;
            kick();
            // La mémoire garde l’événement si elle est active pour ce module (sans jamais faire échouer la publication),
            // sauf des données d’exemple.
            if !subject.examples {
                state.port::<dyn crate::memory::api::Keeping>().capture_event(state, &subject.module, &id, payload);
            }
            Ok(result)
        })(),
        "events.deliveries" => (|| {
            let limit: Option<usize> = opt_arg(args, "limit")?;
            Ok(Value::Array(store::recent(&state.space()?, limit.unwrap_or(200).min(1000))?))
        })(),
        _ => return None,
    };
    // Une lecture n’annonce rien : un écran qui relit à l’annonce tournerait sans fin.
    if result.is_ok() && command != "events.deliveries" {
        state.emit("events:changed", Value::Null);
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::{EventDecl, FunctionDecl, ModuleManifest, Requirement, SubscriptionDecl};

    fn module(space: &Space, manifest: ModuleManifest, scripts: &[(&str, &str)]) {
        space.write_module(&manifest).unwrap();
        let dir = space.module_dir(&manifest.id).join("functions");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, body) in scripts {
            std::fs::write(dir.join(format!("{name}.sh")), body).unwrap();
        }
    }

    fn script(id: &str) -> FunctionDecl {
        FunctionDecl { id: id.into(), runtime: crate::functions::scripts::Runtime::Bash, ..Default::default() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_published_event_reaches_each_subscriber_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let mut support = ModuleManifest { id: "support".into(), name: "Support".into(), ..Default::default() };
        support.events.publishes.push(EventDecl { id: "ticket-cree".into(), ..Default::default() });
        module(&space, support, &[]);
        // « taches » dépend de « support » : livré sans question. Il écrit chaque contenu reçu dans un fichier.
        let journal = dir.path().join("recus.txt");
        let mut taches = ModuleManifest { id: "taches".into(), name: "Tâches".into(), ..Default::default() };
        taches.requires.push(Requirement { module: "support".into(), ..Default::default() });
        taches.functions.push(script("creer"));
        taches.events.subscribes.push(SubscriptionDecl { event: "support/ticket-cree".into(), function: "creer".into() });
        module(&space, taches, &[("creer", &format!("cat >> '{}'; echo >> '{}'", journal.display(), journal.display()))]);
        // « echecs » échoue toujours : trois essais, puis l’échec reste visible.
        let mut echecs = ModuleManifest { id: "echecs".into(), name: "Échecs".into(), ..Default::default() };
        echecs.requires.push(Requirement { module: "support".into(), ..Default::default() });
        echecs.functions.push(script("casser"));
        echecs.events.subscribes.push(SubscriptionDecl { event: "support/ticket-cree".into(), function: "casser".into() });
        module(&space, echecs, &[("casser", "echo 'refus' >&2; exit 2")]);
        state.set_space(Some(space.clone()));
        let delegations = state.port::<dyn Delegations>();

        assert!(publish(delegations.as_ref(), &space, "support", "inconnu", &json!({})).is_err());
        assert!(publish(delegations.as_ref(), &space, "taches", "ticket-cree", &json!({})).is_err(), "seul le module qui le déclare publie");
        assert_eq!(publish(delegations.as_ref(), &space, "support", "ticket-cree", &json!({ "id": 1 })).unwrap()["subscribers"], 2);
        publish(delegations.as_ref(), &space, "support", "ticket-cree", &json!({ "id": 2 })).unwrap();
        start(state.clone());
        kick();
        for _ in 0..150 {
            let rows = store::recent(&space, 10).unwrap();
            if rows.iter().all(|row| row["status"] != "pending") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let received = std::fs::read_to_string(&journal).unwrap();
        let lines: Vec<Value> = received.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["payload"], json!({ "id": 1 }), "dans l’ordre");
        assert_eq!(lines[1]["payload"], json!({ "id": 2 }));
        assert_eq!(lines[0]["event"], "support/ticket-cree");
        assert_eq!(lines[0]["from"], "support");
        let rows = store::recent(&space, 10).unwrap();
        let failed: Vec<&Value> = rows.iter().filter(|row| row["subscriber"] == "echecs/casser").collect();
        assert!(failed.iter().all(|row| row["status"] == "failed" && row["attempts"] == 3), "{failed:?}");
        assert!(failed[0]["error"].as_str().unwrap().contains("refus"));
    }

    #[test]
    fn check_reports_dangling_subscriptions() {
        let dir = tempfile::tempdir().unwrap();
        let space = Space::open_or_create(dir.path(), Some("Test")).unwrap();
        let mut taches = ModuleManifest { id: "taches".into(), name: "Tâches".into(), ..Default::default() };
        taches.events.subscribes.push(SubscriptionDecl { event: "support/ticket-cree".into(), function: "creer".into() });
        module(&space, taches, &[]);
        let found = problems(&space, None);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(problems(&space, Some("autre")).is_empty());
    }
}
