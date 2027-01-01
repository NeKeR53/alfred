//! Le filet des passages (AP-185). Aucune attente réelle d’une échéance : le temps d’éveil est donné au contrôle.

use crate::kernel::error::AppResult;
use crate::automations::definition::Automation;
use chrono::Local;
use std::sync::Mutex;
use crate::automations::origin::Origin;
use crate::automations::slot::Slot;
use crate::automations::definition::Step;
use crate::automations::limits::function_limit;
use crate::automations::commands::handle;
use crate::automations::slot::passage;
use crate::automations::execution::run;
use crate::automations::limits::step_limit;
use std::sync::mpsc;

use serde_json::{json, Value};

use super::super::tests::{gives, reports, setup, simulated_ui, wait_until};
use super::*;

const MINUTE: Duration = Duration::from_secs(60);

fn later(minutes: u32) -> Duration {
    crate::kernel::awake::now() + MINUTE * minutes
}

async fn call(state: &Arc<AppState>, command: &str, args: Value) -> Value {
    handle(state, command, &args).await.unwrap().unwrap_or_else(|error| panic!("{command} : {}", error.message))
}

async fn create(state: &Arc<AppState>, name: &str, steps: Value) -> Automation {
    let made = call(state, "automations.save", json!({ "name": name, "trigger": { "kind": "script" }, "action": { "kind": "steps", "steps": steps } })).await;
    let id = made["id"].as_str().unwrap().to_string();
    existing(&lock_db(state).unwrap(), &state.space().unwrap().key(), &id).unwrap()
}

/// La pastille prise par un fil qui ne la rend pas, comme au 29 décembre ; `release` la rend.
struct Frozen {
    release: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Frozen {
    fn pill() -> Self {
        let (release, released) = mpsc::channel();
        let (held, taken) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _pill = crate::pill::hold_for_test();
            held.send(()).unwrap();
            let _ = released.recv();
        });
        taken.recv().unwrap();
        Self { release, thread: Some(thread) }
    }
}

impl Drop for Frozen {
    fn drop(&mut self) {
        let _ = self.release.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn alerts(events: &Arc<Mutex<Vec<Value>>>, kind: &str) -> usize {
    events.lock().unwrap().iter().filter(|payload| payload["kind"] == kind).count()
}

fn watch_alerts(state: &Arc<AppState>) -> Arc<Mutex<Vec<Value>>> {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (mut events, kept) = (state.events.subscribe(), seen.clone());
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.name == "automation:alert" {
                kept.lock().unwrap().push(event.payload);
            }
        }
    });
    seen
}

fn start(state: &Arc<AppState>, automation: &Automation, origin: Origin) -> tokio::task::JoinHandle<AppResult<Value>> {
    let (state, automation) = (state.clone(), automation.clone());
    crate::kernel::blocking::spawn(async move {
        let key = state.space()?.key();
        run(&state, &key, &automation, origin, None).await
    })
}

/// La panne d’AP-184 venue d’un autre défaut : un passage attend la pastille pour toujours. Il se voit, se libère, le
/// suivant part, l’alerte part une fois, et le passage mort qui se réveille n’écrit rien.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passage_stuck_on_the_pill_is_freed_told_once_and_writes_nothing_when_it_wakes() {
    if crate::kernel::held::ran_alone("automations::net::tests::a_passage_stuck_on_the_pill_is_freed_told_once_and_writes_nothing_when_it_wakes") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let _ui = simulated_ui(&state);
    let events = watch_alerts(&state);
    let key = space.key();
    let mine = |passage: &str| passage.starts_with(&key);
    gives(&space, "releve", &json!({ "why": "Rien." }));
    let automation = create(&state, "Relevé", json!([{ "function": "outils/releve" }, { "capability": "shell.notify", "input": { "title": "Fini" } }])).await;
    let frozen = Frozen::pill();

    let first = start(&state, &automation, Origin::Cron);
    wait_until(|| is_running(&key, &automation.id)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(reap_where(&state, later(10), mine).is_empty(), "dix minutes : la limite d’un appel au modèle n’est pas passée");

    let buried = reap_where(&state, later(20), mine);
    assert_eq!(buried.len(), 1, "la place se rend sans la pastille");
    assert!(!is_running(&key, &automation.id));
    wait_until(|| alerts(&events, "stuck") == 1).await;
    let listed = call(&state, "automations.list", Value::Null).await;
    let line = &listed["automations"][0];
    assert_eq!((&line["running"], &line["lastStatus"]), (&json!(false), &json!("error")), "{line}");
    assert!(line["lastError"].as_str().unwrap().starts_with("Passage interrompu : il n’avançait plus depuis "), "{line}");
    let report = reports(&state, &space, &automation.id).remove(0);
    assert_eq!(report["status"], "error");

    // Le suivant part ; bloqué à son tour, il est libéré sans seconde alerte.
    let second = start(&state, &automation, Origin::Cron);
    wait_until(|| is_running(&key, &automation.id)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let again = reap_where(&state, later(20), mine);
    assert_eq!(again.len(), 1);

    // L’échec s’écrit sur un fil à part : attendu avant que le suivant ne prenne la place.
    wait_until(|| existing(&lock_db(&state).unwrap(), &key, &automation.id).unwrap().last_status.as_deref() == Some("error")).await;

    // Le passage suivant prend la place ; les morts qui se réveillent ne la lui rendent pas.
    let third = Slot::take(&state, &key, &automation.id).unwrap();
    drop(frozen);
    for woken in [first, second] {
        assert!(woken.await.unwrap().is_err());
    }
    for handle in buried.into_iter().chain(again) {
        handle.join().unwrap();
    }
    assert!(is_running(&key, &automation.id), "la place du suivant lui reste");
    drop(third);
    assert_eq!(alerts(&events, "stuck"), 1);
    assert_eq!(reports(&state, &space, &automation.id).len(), 2, "les morts n’écrivent aucun compte rendu de plus");
    let last = existing(&lock_db(&state).unwrap(), &key, &automation.id).unwrap();
    assert_eq!(last.last_status.as_deref(), Some("error"), "ni « ok » par-dessus");

    // La pastille rendue, le passage aboutit : dit réparé, une fois.
    start(&state, &automation, Origin::Cron).await.unwrap().unwrap();
    start(&state, &automation, Origin::Cron).await.unwrap().unwrap();
    wait_until(|| alerts(&events, "recovered") == 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(alerts(&events, "recovered"), 1);
}

/// Le temps de veille ne compte pas, et un travail long mais permis n’est jamais coupé.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_allowed_passage_and_a_sleeping_mac_are_never_cut() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let key = space.key();
    let mine = |passage: &str| passage.starts_with(&key);
    gives(&space, "cas", &json!({ "why": "Un cas.", "launch": { "instruction": "Trie.", "maxMinutes": 30 } }));
    let agent = create(&state, "Long", json!([{ "function": "outils/cas" }])).await;
    let asks = create(&state, "Question", json!([{ "ask": { "question": "Envoyer ?", "choices": ["Oui", "Non"], "maxMinutes": 120 } }])).await;
    // Personne ne répond : l’agent travaille, la question attend.
    let working = start(&state, &agent, Origin::Cron);
    let waiting = start(&state, &asks, Origin::Cron);
    wait_until(|| passage(&key, &agent.id).is_some_and(|passage| passage.conversation.lock().unwrap().is_some())).await;
    wait_until(|| crate::pill::queued_for(&asks.id).is_some()).await;

    // Veille : l’horloge du mur saute de deux heures, pas le temps d’éveil.
    super::super::testing_tick(&state, &(Local::now() + chrono::Duration::hours(2)).format("%Y-%m-%d %H:%M").to_string());
    assert!(reap_where(&state, crate::kernel::awake::now(), mine).is_empty());
    assert!(reap_where(&state, later(34), mine).is_empty(), "l’agent a ses 30 minutes, et plus");
    assert!(is_running(&key, &agent.id) && is_running(&key, &asks.id));

    // Bien après leurs limites, ils sont libérés.
    let buried = reap_where(&state, later(40), mine);
    assert!(!is_running(&key, &agent.id) && is_running(&key, &asks.id), "la question a deux heures");
    for handle in buried.into_iter().chain(reap_where(&state, later(130), mine)) {
        handle.join().unwrap();
    }
    assert!(!is_running(&key, &asks.id));
    assert!(working.await.unwrap().is_err() && waiting.await.unwrap().is_err());
}

/// Une revue ou une exception confiée au responsable a, elle aussi, tout le temps de son tour.
#[tokio::test(flavor = "multi_thread")]
async fn a_supervision_turn_is_never_cut_before_its_time() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let key = space.key();
    let mine = |passage: &str| passage.starts_with(&key);
    let made = call(&state, "automations.save", json!({ "name": "Surveillée", "trigger": { "kind": "script" }, "action": { "kind": "script", "function": "outils/boum" }, "supervision": { "exceptions": true } })).await;
    let id = made["id"].as_str().unwrap();
    let automation = existing(&lock_db(&state).unwrap(), &key, id).unwrap();
    // Personne ne répond à la demande d’agent.
    assert!(run(&state, &key, &automation, Origin::Cron, None).await.is_err());
    let watched = format!("{id}:superviser");
    wait_until(|| is_running(&key, &watched)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(reap_where(&state, later(19), mine).is_empty(), "quinze minutes de tour, et la marge");
    assert!(is_running(&key, &watched));
    for handle in reap_where(&state, later(25), mine) {
        handle.join().unwrap();
    }
    assert!(!is_running(&key, &watched));
}

/// Trois refus d’affilée le disent, une fois ; un « Lancer » à la main ne compte pas.
#[tokio::test(flavor = "multi_thread")]
async fn three_refusals_are_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    let events = watch_alerts(&state);
    let key = space.key();
    let automation = create(&state, "Relevé", json!([{ "function": "outils/echo" }])).await;
    let held = Slot::take(&state, &key, &automation.id).unwrap();
    for origin in [Origin::Manual, Origin::Manual, Origin::Manual, Origin::Cron, Origin::Cron] {
        assert!(run(&state, &key, &automation, origin, None).await.is_err());
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(alerts(&events, "stuck"), 0);
    // Un agent long et sain : les refus se suivent, rien à en dire.
    *held.1.conversation.lock().unwrap() = Some("auto-essai".into());
    for _ in 0..4 {
        assert!(run(&state, &key, &automation, Origin::Cron, None).await.is_err());
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(alerts(&events, "stuck"), 0);
    *held.1.conversation.lock().unwrap() = None;
    for _ in 0..3 {
        assert!(run(&state, &key, &automation, Origin::Cron, None).await.is_err());
    }
    wait_until(|| alerts(&events, "stuck") == 1).await;
    drop(held);
    run(&state, &key, &automation, Origin::Cron, None).await.unwrap();
    wait_until(|| alerts(&events, "recovered") == 1).await;
    assert_eq!(alerts(&events, "stuck"), 1);
}

/// La limite d’une étape est au-delà de celle que le cœur applique déjà.
#[test]
fn every_limit_is_beyond_the_one_already_applied() {
    let dir = tempfile::tempdir().unwrap();
    let (_state, space) = setup(dir.path());
    assert!(function_limit(&space, "outils/echo") >= crate::functions::scripts::TIMEOUT);
    assert!(function_limit(&space, "outils/absente") >= Duration::from_secs(180));
    let ask: Step = serde_json::from_value(json!({ "ask": { "question": "?", "choices": ["a", "b"], "maxMinutes": 1440 } })).unwrap();
    assert_eq!(step_limit(&space, &ask), MINUTE * 1440);
}

/// Le redémarrage du gardien ne ferme rien : les automatisations et leurs échéances se relisent sur le disque.
#[tokio::test(flavor = "multi_thread")]
async fn a_forced_restart_keeps_every_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let (state, space) = setup(dir.path());
    for (name, trigger) in [("Chaque matin", json!({ "kind": "cron", "cron": "0 7 * * *" })), ("Une fois", json!({ "kind": "once", "at": "2099-01-02T08:00" }))] {
        call(&state, "automations.save", json!({ "name": name, "function": "outils/echo", "trigger": trigger })).await;
    }
    let before = call(&state, "automations.list", Value::Null).await;

    let after = dir.path().join("apres");
    std::fs::create_dir_all(&after).unwrap();
    for entry in std::fs::read_dir(dir.path().join("data")).unwrap().map(Result::unwrap) {
        if entry.file_name().to_string_lossy().starts_with("alfred.sqlite") {
            std::fs::copy(entry.path(), after.join(entry.file_name())).unwrap();
        }
    }
    let again = AppState::new(&after).unwrap();
    again.set_space(Some(space));
    let listed = call(&again, "automations.list", Value::Null).await;
    let deadlines = |list: &Value| list["automations"].as_array().unwrap().iter().map(|one| (one["name"].clone(), one["nextRunAt"].clone())).collect::<Vec<_>>();
    assert_eq!(deadlines(&listed), deadlines(&before));
    assert!(deadlines(&listed).iter().all(|(_, next)| next.is_string()), "{listed}");
}
