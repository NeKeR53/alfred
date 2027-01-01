//! L’écoute « En continu » (A-35) contre un faux service qui garde la connexion ouverte, comme un vrai.

// Une partie du banc ne sert qu’aux essais en bash et `curl`, sous macOS et Linux.
#![cfg_attr(not(unix), allow(dead_code))]

use crate::automations::commands::agent_list;
use crate::automations::commands::handle;
use crate::automations::launch::is_idle;
use crate::automations::commands::save_from;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use std::sync::atomic::AtomicUsize;


use super::*;
use crate::functions::scripts::Runtime;
use crate::space::{FunctionDecl, ModuleManifest};

const fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

/// Le rythme annoncé : 1 s entre deux départs, et des pauses qui doublent quand rien n’attend vraiment.
#[test]
fn the_pace_never_spins() {
    let mut pace = Pace::default();
    assert_eq!(pace.after(Outcome::Idle, seconds(50)), Duration::ZERO, "l’attente a eu lieu : le départ suit");
    assert_eq!(pace.after(Outcome::Acted, Duration::from_millis(300)), Duration::from_millis(700));
    let pauses: Vec<u64> = (0..8).map(|_| pace.after(Outcome::Failed, seconds(1)).as_secs()).collect();
    assert_eq!(pauses, [1, 2, 4, 8, 16, 32, 60, 60]);
    assert_eq!(pace.after(Outcome::Acted, seconds(2)), Duration::ZERO, "un passage qui agit remet le rythme à zéro");
    let empty: Vec<u64> = (0..3).map(|_| pace.after(Outcome::Idle, Duration::ZERO).as_secs()).collect();
    assert_eq!(empty, [1, 2, 4], "un script qui n’attend pas ne tourne pas à vide");
    // Il oublie de dire `idle` : dix passages à la seconde près, puis il ralentit.
    let mut forgets = Pace::default();
    let pauses: Vec<u64> = (0..15).map(|_| forgets.after(Outcome::Acted, Duration::ZERO).as_secs()).collect();
    assert_eq!(pauses[..11], [1; 11]);
    assert_eq!(pauses[11..], [2, 4, 5, 5], "une discussion animée n’attend jamais une minute");
}

#[test]
fn only_an_explicit_true_is_empty() {
    assert!(is_idle(&json!({ "idle": true, "vu": 3 })));
    for other in [json!({}), json!({ "idle": "true" }), json!({ "idle": 1 }), json!(null), json!([]), json!("idle")] {
        assert!(!is_idle(&other), "{other}");
    }
    assert_eq!(cause("code 1 après 512 ms"), cause("code 1 après 98 ms"));
}

/// Un service à attente longue : il répond dès qu’un message arrive, sinon rien au bout de l’attente.
#[derive(Default)]
struct Service {
    inbox: Mutex<Vec<String>>,
    arrived: Notify,
    waiting: AtomicUsize,
    peak: AtomicUsize,
    down: AtomicBool,
    starts: Mutex<Vec<Instant>>,
    ends: Mutex<Vec<Instant>>,
}

struct Waiting(Arc<Service>);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::SeqCst);
        locked(&self.0.ends).push(Instant::now());
    }
}

impl Service {
    async fn start() -> (Arc<Self>, u16) {
        let service = Arc::new(Self::default());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let router = axum::Router::new().route("/attendre/{ms}", get(Self::wait)).with_state(service.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (service, port)
    }

    async fn wait(State(service): State<Arc<Self>>, Path(ms): Path<u64>) -> Response {
        locked(&service.starts).push(Instant::now());
        if service.down.load(Ordering::SeqCst) {
            locked(&service.ends).push(Instant::now());
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        let now = service.waiting.fetch_add(1, Ordering::SeqCst) + 1;
        let _waiting = Waiting(service.clone());
        service.peak.fetch_max(now, Ordering::SeqCst);
        if locked(&service.inbox).is_empty() {
            let _ = tokio::time::timeout(Duration::from_millis(ms), service.arrived.notified()).await;
        }
        let received = std::mem::take(&mut *locked(&service.inbox));
        Json(json!({ "recus": received })).into_response()
    }

    fn send(&self, text: &str) {
        locked(&self.inbox).push(text.to_string());
        self.arrived.notify_waiters();
    }

    fn polls(&self) -> usize {
        locked(&self.starts).len()
    }
}

/// Attend que `ready` soit vrai, 20 s au plus.
async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < seconds(20), "{what} : pas arrivé en 20 s");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

type Seen = Arc<Mutex<Vec<(String, Value)>>>;

struct Desk {
    state: Arc<AppState>,
    space: Space,
    service: Arc<Service>,
    port: u16,
    seen: Seen,
    _dir: tempfile::TempDir,
}

impl Desk {
    /// Un module « boite » : `ecouter` (bash) attend le service `ms`, `noter` rend ce qu’elle reçoit.
    async fn new(ms: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let (service, port) = Service::start().await;
        let mut manifest = ModuleManifest { id: "boite".into(), name: "Boîte".into(), ..Default::default() };
        for (id, runtime) in [("ecouter", Runtime::Bash), ("noter", Runtime::Bash), ("page", Runtime::Ts)] {
            manifest.functions.push(FunctionDecl { id: id.into(), runtime, ..Default::default() });
        }
        space.write_module(&manifest).unwrap();
        let functions = space.module_dir("boite").join("functions");
        std::fs::create_dir_all(&functions).unwrap();
        let pid = dir.path().join("pid");
        let listen = format!(
            "cat >/dev/null\necho $$ > '{}'\nrecu=$(curl -sf http://127.0.0.1:{port}/attendre/{ms}) || {{ echo 'service injoignable' >&2; exit 7; }}\n\
             if [ \"$recu\" = '{{\"recus\":[]}}' ]; then echo '{{\"idle\":true}}'; else echo \"$recu\"; fi\n",
            pid.display()
        );
        std::fs::write(functions.join("ecouter.sh"), listen).unwrap();
        std::fs::write(functions.join("noter.sh"), "printf '{\"note\":%s}' \"$(cat)\"\n").unwrap();
        std::fs::write(functions.join("page.ts"), "export default async () => ({ idle: true });\n").unwrap();
        state.set_space(Some(space.clone()));
        let seen: Seen = Seen::default();
        let (mut events, kept) = (state.events.subscribe(), seen.clone());
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                locked(&kept).push((event.name, event.payload));
            }
        });
        super::super::start(state.clone());
        Self { state, space, service, port, seen, _dir: dir }
    }

    async fn call(&self, command: &str, args: Value) -> Value {
        handle(&self.state, command, &args).await.unwrap().unwrap_or_else(|error| panic!("{command} : {}", error.message))
    }

    async fn listen(&self, action: Value) -> String {
        let made = self.call("automations.save", json!({ "name": "Écoute", "trigger": { "kind": "continuous" }, "action": action })).await;
        made["id"].as_str().unwrap().to_string()
    }

    async fn line(&self) -> Value {
        self.call("automations.list", Value::Null).await["automations"][0].clone()
    }

    fn journal(&self) -> Vec<Value> {
        let db = self.state.app_db.lock().unwrap();
        crate::kernel::app_db::read_journal(&db, &self.space.key(), None, 200).unwrap()
    }

    fn of_kind(&self, kind: &str) -> Vec<Value> {
        self.journal().into_iter().filter(|line| line["kind"] == kind).collect()
    }

    fn reports(&self) -> i64 {
        let db = lock_db(&self.state).unwrap();
        db.query_row("SELECT COUNT(*) FROM automation_reports", [], |row| row.get(0)).unwrap_or(0)
    }

    fn alerts(&self, kind: &str) -> usize {
        locked(&self.seen).iter().filter(|(name, payload)| name == "automation:alert" && payload["kind"] == kind).count()
    }

    /// Le script qui attend, et son `curl`, vivent-ils encore ?
    fn waits(&self) -> bool {
        self.service.waiting.load(Ordering::SeqCst) > 0
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // Une écoute ne survit pas à son essai.
        for (listener, _) in locked(&self.state.listening.all()).values() {
            listener.end(&self.state);
        }
        self.state.listening.closing.store(true, Ordering::SeqCst);
    }
}

fn script(name: &str) -> Value {
    json!({ "kind": "script", "function": name })
}

/// Vide, l’écoute ne laisse aucune trace ; un message arrive, le passage s’écrit comme un autre, et l’écoute repart.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_pass_leaves_no_trace_and_a_message_is_written() {
    let desk = Desk::new(1_100).await;
    desk.listen(script("boite/ecouter")).await;
    until("trois attentes", || desk.service.polls() >= 3).await;
    assert_eq!(desk.journal(), Vec::<Value>::new());
    assert_eq!(desk.reports(), 0);
    let line = desk.line().await;
    assert!(line["listeningSince"].is_string() && line["running"] == false && line["lastRunAt"].is_null() && line["lastStatus"].is_null(), "{line}");
    let changes = locked(&desk.seen).iter().filter(|(name, _)| name == "automations:changed" || name == "journal:changed").count();
    assert!(changes <= 2, "une écoute au repos ne fait rien relire : {changes}");

    desk.service.send("bonjour");
    until("le passage écrit", || desk.of_kind("automation").len() == 1).await;
    let written = desk.of_kind("automation").remove(0);
    assert_eq!(written["summary"], "en continu → script boite/ecouter — Aucun agent lancé.", "{written}");
    assert_eq!(written["detail"]["output"]["recus"], json!(["bonjour"]));
    assert_eq!((desk.of_kind("function").len(), desk.reports()), (1, 1));
    let polls = desk.service.polls();
    until("l’écoute repart", || desk.service.polls() > polls).await;
    let line = desk.line().await;
    assert!(line["lastStatus"] == "ok" && line["lastRunAt"].is_string() && line["listeningSince"].is_string(), "{line}");
    assert_eq!(desk.service.peak.load(Ordering::SeqCst), 1, "jamais deux passages à la fois");
}

/// A-36 : en continu aussi, `launch` fait partir l’agent, et l’écoute attend sa fin.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_listening_script_launches_an_agent_and_waits_for_it() {
    let desk = Desk::new(300).await;
    let listen = format!(
        "cat >/dev/null\nrecu=$(curl -sf http://127.0.0.1:{}/attendre/300) || exit 7\n\
         if [ \"$recu\" = '{{\"recus\":[]}}' ]; then echo '{{\"idle\":true}}'; else \
         printf '{{\"why\":\"Un message.\",\"launch\":{{\"instruction\":\"Réponds.\",\"context\":%s}}}}' \"$recu\"; fi\n",
        desk.port
    );
    std::fs::write(desk.space.module_dir("boite").join("functions/ecouter.sh"), listen).unwrap();
    desk.listen(script("boite/ecouter")).await;
    desk.service.send("bonjour");
    let asked = || locked(&desk.seen).iter().find(|(name, _)| name == "automation:agent").map(|(_, payload)| payload.clone());
    until("l’agent demandé", || asked().is_some()).await;
    let request = asked().unwrap();
    assert_eq!(request["context"], json!({ "recus": ["bonjour"] }));
    let polls = desk.service.polls();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(desk.service.polls(), polls, "l’écoute attend la fin de l’agent");
    desk.state.resolve_ui(request["requestId"].as_str().unwrap(), Ok(json!({ "status": "done", "text": "Répondu." }))).unwrap();
    until("l’écoute repart", || desk.service.polls() > polls).await;
    let written = desk.of_kind("automation").remove(0);
    assert_eq!(written["detail"]["agent"], "Agent lancé (Alfred) : Un message.", "{written}");
}

/// Une panne s’écrit une fois, se montre si elle dure, et la reprise s’écrit une fois.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_outage_is_said_once_and_so_is_its_end() {
    let desk = Desk::new(400).await;
    desk.service.down.store(true, Ordering::SeqCst);
    desk.listen(script("boite/ecouter")).await;
    until("l’alerte", || desk.alerts("failure") == 1).await;
    let line = desk.line().await;
    assert!(line["listeningSince"].is_null() && line["lastStatus"] == "error" && line["unseenFailure"] == true, "{line}");
    let polls = desk.service.polls();
    until("un essai de plus", || desk.service.polls() > polls).await;
    assert_eq!((desk.of_kind("automation").len(), desk.alerts("failure"), desk.reports()), (1, 1, 1), "la même cause ne se réécrit pas");

    desk.service.down.store(false, Ordering::SeqCst);
    desk.state.listening.wake();
    until("la reprise", || desk.alerts("recovered") == 1).await;
    let lines = desk.of_kind("automation");
    assert_eq!((lines.len(), lines[0]["summary"].as_str()), (2, Some("en continu → script boite/ecouter : l’écoute a repris")), "{lines:?}");
    until("l’écoute dure", || desk.service.polls() > polls + 3).await;
    let line = desk.line().await;
    assert!(line["listeningSince"].is_string() && line["lastStatus"] == "ok" && line["lastError"].is_null(), "{line}");
    assert_eq!(desk.of_kind("automation").len(), 2);
}

/// Pause, « Arrêter », retrait, autre espace, fermeture : l’écoute finit, et le programme qui attend avec elle.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn whatever_ends_a_listening_ends_its_program() {
    let desk = Desk::new(50_000).await;
    let id = desk.listen(script("boite/ecouter")).await;
    let enable = |on: bool| desk.call("automations.setEnabled", json!({ "id": id, "enabled": on }));
    until("l’attente", || desk.waits()).await;
    enable(false).await;
    until("la pause", || !desk.waits()).await;
    assert!(desk.line().await["listeningSince"].is_null());

    enable(true).await;
    until("la reprise", || desk.waits()).await;
    let stopped = desk.call("automations.stop", json!({ "id": id })).await;
    assert_eq!(stopped, json!({ "stopped": true, "paused": true }));
    until("« Arrêter »", || !desk.waits()).await;
    assert_eq!(desk.line().await["status"], "paused");

    // Modifiée, elle repart avec la nouvelle version, sans deux passages à la fois.
    enable(true).await;
    until("la reprise", || desk.waits()).await;
    let polls = desk.service.polls();
    desk.call("automations.save", json!({ "id": id, "action": { "kind": "script", "function": "boite/ecouter", "input": { "v": 2 } } })).await;
    until("la nouvelle version", || desk.service.polls() > polls && desk.waits()).await;

    desk.state.set_space(None);
    until("l’espace fermé", || !desk.waits()).await;
    desk.state.set_space(Some(desk.space.clone()));
    until("l’espace rouvert", || desk.waits()).await;
    desk.call("automations.remove", json!({ "id": id })).await;
    until("le retrait", || !desk.waits()).await;

    desk.listen(script("boite/ecouter")).await;
    until("la dernière", || desk.waits()).await;
    let started = Instant::now();
    crate::kernel::blocking::run(|| super::super::shutdown(&desk.state));
    assert!(started.elapsed() < seconds(10), "{:?}", started.elapsed());
    until("la fermeture", || !desk.waits()).await;
    assert_eq!(desk.service.peak.load(Ordering::SeqCst), 1);
    assert_eq!(desk.journal(), Vec::<Value>::new(), "coupée en pleine attente, elle n’avait rien fait");
}

/// Des étapes : la première n’a rien reçu, les autres ne partent pas ; elle a reçu, elles suivent.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn steps_go_on_only_when_something_came() {
    let desk = Desk::new(300).await;
    let steps = json!([{ "function": "boite/ecouter" }, { "function": "boite/noter", "input": { "recus": "$prev.recus" } }]);
    let id = desk.listen(json!({ "kind": "steps", "steps": steps })).await;
    until("deux attentes", || desk.service.polls() >= 2).await;
    assert_eq!(desk.journal(), Vec::<Value>::new());
    desk.service.send("à noter");
    until("le passage", || desk.of_kind("automation").iter().any(|line| line["detail"]["output"]["note"]["recus"] == json!(["à noter"]))).await;
    assert_eq!(desk.of_kind("function").len(), 2);

    // En pause, un passage lancé à la main a lieu une fois, et s’écrit même vide.
    desk.call("automations.stop", json!({ "id": id })).await;
    let before = desk.of_kind("automation").len();
    assert_eq!(desk.call("automations.runNow", json!({ "id": id })).await["output"], json!({ "idle": true }));
    assert!(desk.of_kind("automation").len() > before);
}

/// Le chemin du script Telegram : un programme attend, le script confie ce qui arrive à son agent, et l’écoute repart
/// sans attendre sa réponse. Rien de ce que le script lance ne s’écrit quand il n’a rien reçu.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_kept_script_hands_over_and_listens_again() {
    let desk = Desk::new(700).await;
    // « Ne jamais demander » : `api.run` lance `curl`, comme dans le terminal de l’agent.
    crate::kernel::app_db::set_setting(&desk.state.app_db.lock().unwrap(), "agents.defaults", &json!({ "autonomy": "auto" })).unwrap();
    crate::skills::code_mode::testing::host(&desk.state);
    crate::agents::agent_roster::save_by_user(&desk.state, &json!({ "id": "courrier", "name": "Courrier", "mission": "Répond.", "skills": [], "capabilities": ["automations"] })).unwrap();
    crate::agents::agent_roster::bind(&desk.state, "fil-courrier", "courrier").unwrap();
    let code = format!(
        "const recu = await api.run(\"curl\", [\"-sf\", \"http://127.0.0.1:{}/attendre/700\"]);\n\
         if (recu.code !== 0) throw new Error(\"Le service est injoignable.\");\n\
         if (!recu.json.recus.length) return {{ idle: true }};\n\
         await api.alfred.tell_agent({{ agent: \"alfred\", text: \"Message reçu : \" + recu.json.recus.join() }});\n\
         return {{ recus: recu.json.recus.length }};",
        desk.port
    );
    let tool = |name: &'static str, args: Value| {
        let state = desk.state.clone();
        async move { crate::entry::agent_tools::run_tool(&state, "fil-courrier", name, &args).await.unwrap_or_else(|error| panic!("{name} : {}", error.message)) }
    };
    tool("notebook_write", json!({ "path": "scripts/ecoute.ts", "text": code })).await;
    let made = tool("create_automation", json!({ "id": "ecouter", "name": "Écouter", "trigger": { "kind": "continuous" }, "action": script("scripts/ecoute.ts") })).await;
    assert!(made["status"] == "active" && made["hint"].is_null(), "{made}");
    let kept = desk.journal().len();
    until("trois attentes", || desk.service.polls() >= 3).await;
    assert_eq!(desk.journal().len(), kept, "{:?}", desk.journal());

    desk.service.send("salut");
    until("le passage écrit", || desk.of_kind("automation").len() == 1).await;
    let subjects: Vec<String> = desk.journal().iter().filter_map(|line| line["subject"].as_str().map(str::to_string)).collect();
    for expected in ["skill:curl", "alfred tell_agent", "alfred run", "ecouter"] {
        assert!(subjects.iter().any(|subject| subject == expected), "{expected} : {subjects:?}");
    }
    let told = crate::agents::agent_roster::deliver_lateral_for_test(&desk.state);
    assert!(told.to_string().contains("salut"), "{told}");
    let polls = desk.service.polls();
    until("l’écoute repart", || desk.service.polls() > polls).await;

    // En pleine attente, la pause emporte le programme lancé par le script.
    until("l’attente", || desk.waits()).await;
    desk.call("automations.stop", json!({ "id": "ecouter" })).await;
    until("le programme arrêté", || !desk.waits()).await;
}

/// Une fonction TypeScript tourne dans la coquille : ses lignes suivent le passage, et la pause ferme son cadre.
#[tokio::test(flavor = "multi_thread")]
async fn a_typescript_function_follows_its_pass() {
    let desk = Desk::new(300).await;
    let id = desk.listen(script("boite/page")).await;
    let asked = |after: usize| locked(&desk.seen).iter().filter(|(name, _)| name == "function:call").nth(after).map(|(_, payload)| payload.clone());
    until("l’appel", || asked(0).is_some()).await;
    let request = asked(0).unwrap();
    let passage = request["passage"].as_str().unwrap().to_string();
    let record = json!({ "kind": "function", "subject": "boite/page", "ok": true, "summary": "Appelée", "passage": passage });
    crate::entry::dispatch::dispatch(desk.state.clone(), "journal.record", record.clone()).await.unwrap();
    desk.state.resolve_ui(request["requestId"].as_str().unwrap(), Ok(json!({ "idle": true }))).unwrap();
    until("l’appel suivant", || asked(1).is_some()).await;
    assert_eq!(desk.journal(), Vec::<Value>::new());

    let request = asked(1).unwrap();
    assert_eq!(request["passage"], json!(passage), "le même cadre d’un passage à l’autre");
    crate::entry::dispatch::dispatch(desk.state.clone(), "journal.record", record).await.unwrap();
    desk.state.resolve_ui(request["requestId"].as_str().unwrap(), Ok(json!({ "recus": 1 }))).unwrap();
    until("l’appel d’après", || asked(2).is_some()).await;
    assert_eq!((desk.of_kind("function").len(), desk.of_kind("automation").len()), (1, 1));
    desk.call("automations.setEnabled", json!({ "id": id, "enabled": false })).await;
    until("le cadre fermé", || locked(&desk.seen).iter().any(|(name, payload)| name == "function:cancel" && payload["passage"] == json!(passage))).await;
}

/// Créée par un agent, une écoute est active, quelle que soit son action. La réponse dit ce qui la rendrait bavarde.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_creates_it_freely_and_is_told_what_matters() {
    let desk = Desk::new(300).await;
    let create = |name: &str, action: Value| save_from(&desk.state, "alfred", &json!({ "name": name, "trigger": { "kind": "continuous" }, "action": action })).unwrap();
    let noisy = create("Bavarde", script("boite/noter"));
    assert!(noisy["status"] == "active" && noisy["hint"].as_str().unwrap().contains("idle: true"), "{noisy}");
    assert!(create("Muette", script("boite/ecouter"))["hint"].is_null());
    let listed = agent_list(&desk.state).unwrap();
    assert_eq!(listed[0]["trigger"], json!({ "kind": "continuous" }));
}

/// AP-185 : le passage d’une écoute attend la pastille pour toujours. Il est libéré, une écoute neuve la remplace, et
/// l’ancienne, réveillée, ne fait plus rien.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listening_stuck_on_the_pill_is_replaced() {
    if crate::kernel::held::ran_alone("automations::listening::tests::a_listening_stuck_on_the_pill_is_replaced") {
        return;
    }
    let desk = Desk::new(300).await;
    let listen = json!({ "kind": "steps", "steps": [
        { "function": "boite/ecouter" },
        { "capability": "shell.notify", "input": { "title": "Reçu" } },
    ] });
    let id = desk.listen(listen).await;
    until("l’écoute attend", || desk.service.polls() >= 1).await;
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (held, taken) = std::sync::mpsc::channel();
    let frozen = std::thread::spawn(move || {
        let _pill = crate::pill::hold_for_test();
        held.send(()).unwrap();
        let _ = released.recv();
    });
    taken.recv().unwrap();
    let key = desk.space.key();
    desk.service.send("bonjour");
    until("le passage a lu le message", || locked(&desk.service.inbox).is_empty()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let first = locked(&desk.state.listening.all()).values().next().unwrap().0.id.clone();
    let polls = desk.service.polls();

    let buried = super::super::net::reap_where(&desk.state, crate::kernel::awake::now() + seconds(3_600), |passage| passage.starts_with(&key));
    assert_eq!(buried.len(), 1);
    until("une écoute neuve attend le service", || desk.service.polls() > polls + 1).await;
    let now = locked(&desk.state.listening.all()).values().next().unwrap().0.id.clone();
    assert_ne!(first, now);
    until("dit une fois", || desk.alerts("stuck") == 1).await;

    release.send(()).unwrap();
    frozen.join().unwrap();
    for handle in buried {
        handle.join().unwrap();
    }
    assert_eq!(desk.service.peak.load(Ordering::SeqCst), 1, "jamais deux écoutes à la fois");
    until("l’écoute a repris", || desk.alerts("recovered") == 1).await;
    assert_eq!(desk.line().await["lastStatus"], "ok");
    assert!(!desk.waits() || desk.line().await["listeningSince"].is_string());
    drop(id);
}

#[test]
fn a_pass_that_failed_while_the_mac_slept_is_not_an_outage() {
    // La nuit du 28 au 29 décembre : 13 s d’éveil, un quart d’heure à l’horloge.
    assert!(slept(seconds(750), seconds(13)));
    assert!(!slept(seconds(14), seconds(13)), "sans veille, c’est une panne");
    assert!(!slept(seconds(13), seconds(14)), "une horloge reculée n’est pas une veille");
}
