//! Code Mode des agents : au lieu d’un outil par fonction, l’agent lit les types TypeScript des fonctions de lecture
//! (`alfred api`, générés depuis `module.json`) et écrit un petit programme qui les enchaîne (`alfred run`). Le code
//! est transpilé (`transpile.rs`) et tourne dans un cadre invisible, isolé comme une fonction TypeScript : ni réseau
//! ni disque. Il ne parle qu’au cœur, par deux requêtes : appeler une fonction (`agentCode.call`) et lire un état
//! partagé (`agentCode.state`). Chaque appel passe par `functions::call_in` avec l’appelant « agent-code », qui
//! l’inscrit au Journal.
//!
//! Lectures libres ; écritures libres aussi, sauf en « Accord à chaque action » (2026-12-22, `docs/garde-fous.md`). Dans
//! ce mode, une fonction qui n’est pas `effect: read` demande l’accord de l’utilisateur : une carte dans le tour en cours de la conversation (fonction, description, entrée), « Autoriser »
//! (cette fois), « Autoriser pour cette conversation » (cette fonction, cette conversation, jamais au-delà) ou
//! « Refuser ». Sans réponse en 90 s, ou sans conversation ouverte, rien n’est écrit. Le temps d’attente ne compte
//! pas dans la durée de l’exécution. Une conversation lancée par une page n’écrit que par les fonctions que la page
//! lui offre (accordées par l’utilisateur), sans carte ; elle ne demande rien de plus.

pub use crate::skills::api::ALFRED_CALL;
#[cfg(test)]
pub use crate::skills::api::TEST_ANSWERS;

mod arguments;
mod calls;
mod catalog;
mod commands;
mod consent;
mod execution;
mod launch;
mod names;
mod output;

#[cfg(test)]
pub use calls::call_as_agent;
pub use calls::{call_of, handle_command};
pub use commands::handle;
pub(crate) use consent::approve_reference;
pub(crate) use execution::pause;
pub use execution::{frame_key, script};
pub use launch::execute_for_agent;
pub use launch::execute;
#[cfg(test)]
pub use launch::TEST_SHORT;
pub use names::ident;

/// Commandes de Code Mode : nom, usage, description.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "api",
        "alfred api [module | module/fonction | --cherche \"mots\"]",
        "Types TypeScript des fonctions et des états partagés, pour `alfred run`. Sans valeur : une ligne par fonction, ou une ligne par module au-delà de 150 fonctions. `--cherche \"factures en retard\"` : les 15 fonctions les plus proches, tous modules confondus. Avec un module : ses déclarations. Avec une fonction : son détail (entrée, sortie, description).",
    ),
    (
        "run",
        "alfred run <fichier.ts | scripts/nom.ts | -> [--input '{…}' | @fichier] [--examples] [--again <id>] [--save module/nom] [--description …] [--params '[…]'] [--new]",
        "Lance un script TypeScript. Il enchaîne des lectures : `await api.module.fonction(entrée)`, `await api.call(\"module/fonction\", entrée)`, `await api.states.get(\"module/etat\", { params })`, `await api.skills.<commande>([\"arg\", …], { stdin })` (la commande d’un de tes skills, lancée depuis le dossier du skill ; rend `{ code, stdout, stderr, json }` ; `secrets: { VARIABLE: \"cle\" }` y met une clé du coffre reliée à ce skill, sans te la montrer), `await api.run(\"python\", [\"-m\", \"paquet\", …], { cwd, stdin })` (une commande de ton shell : le programme et ses arguments à part, sans ligne de shell ; `cwd` au choix, inutile pour le paquet d’un skill ; même résultat ; en « Ne jamais demander », n’importe quelle commande, sinon celles de tes skills), `await api.alfred.<commande>({ … })` (une commande `alfred`, avec tes droits, dans un fil comme dans une automatisation : `await api.alfred.ask_user({ question: \"<titre>\", show: { label, caption, body } })` montre un contenu en grand sans rien attendre, `api.alfred.notify({ title, body, show })` annonce, `api.alfred.notebook_read()` et `notebook_write` retiennent ce qui est déjà montré ; `api.run(\"alfred\", […])` marche aussi). Un `code` non nul est une erreur du programme : lis `stderr`. Le code est le corps d’une fonction asynchrone : `await`, `return` et `console.log` permis, `input` vaut `--input` (sous PowerShell, qui retire les guillemets d’un JSON : `--input @fichier.json`), pas d’import. `scripts/<nom>.ts` : un script de ton carnet, d’où que tu lances la commande. Il tourne sans réseau ni disque. Rend `result` (la valeur rendue), `logs` et `calls`. Une lecture part tout de suite ; une écriture (fonction qui n’est pas `effect: read`) part aussi tout de suite, sauf en « Accord à chaque action » : là, elle attend l’accord de l’utilisateur, par une carte dans la conversation (90 s au plus, sinon rien n’est écrit) ; il peut l’accorder pour toute la conversation. Si tes consignes ou tes règles disent de demander avant un envoi, suis-les : Alfred ne le fait pas pour toi. Limites : 60 s, 20 000 caractères de sortie. `--examples` : les fonctions de connecteur rendent leurs données d’exemple, sans joindre le service. Écrire le code dans un fichier, ou `alfred run - <<'EOF'` … `EOF` (une commande `alfred` seule passe sans demande d’accord). Chaque exécution est gardée 7 jours (`alfred runs`) : `--again <id>` la relance (avec son entrée, ou `--input`). `--save module/nom` garde une exécution réussie comme vraie fonction du module (une écriture si elle a écrit) (`--save nom` : dans le module le plus appelé, sinon `mes-scripts`) ; acceptée tout de suite ; en « Accord à chaque action », une écriture attend une fois l’accord de l’utilisateur. Avant de garder, généraliser : chaque valeur en dur (identifiant, date, seuil, nom de projet, filtre) devient un paramètre lu dans `input`, déclaré par `--params '[{\"id\":\"equipe\",\"description\":\"Équipe suivie\",\"default\":\"Data\",\"example\":\"Ventes\"}]'` : description et défaut obligatoires (le défaut vaut quand l’appelant ne le donne pas). Un script proche d’un script gardé (mêmes appels, code voisin) est refusé : généraliser celui-là et le garder sous son nom. `--save` sur un nom déjà gardé met la fonction à jour : ses paramètres restent, un nouveau champ d’entrée a un défaut, ses anciens tests restent et doivent passer, un test s’ajoute pour les nouveaux paramètres. `--new` : garder à part un script vraiment différent.",
    ),
    (
        "call",
        "alfred call <module/fonction> [--champ valeur …] [--json '{…}']",
        "Appelle une seule fonction et rend sa sortie. Une option par champ de l’entrée (`--mot \"ACME\"`), d’après son schéma (`alfred api module/fonction`). Aucun document en ligne ni guillemet JSON : la même commande vaut sous sh, PowerShell et cmd. Mêmes règles que `alfred run` : périmètre, entrées imposées, carte pour une écriture en « Accord à chaque action » seulement.",
    ),
    ("runs", "alfred runs [--limit n]", "Exécutions d’`alfred run` gardées 7 jours : id, date, réussite, nombre d’appels, début du code."),
];

#[cfg(test)]
pub mod testing {
    //! Le cadre invisible, joué par Node dans les tests : le vrai code tourne, ses requêtes vont au cœur.

    use std::sync::Arc;

    use serde_json::{json, Value};

    use super::calls::handle_command;
    use super::execution::script;
    use crate::kernel::state::AppState;

    const HOST: &str = r#"
import { createInterface } from "node:readline";
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const say = (message) => process.stdout.write(JSON.stringify(message) + "\n");
const { file, input } = JSON.parse((await lines.next()).value);
const waiting = new Map();
let next = 0;
const ask = (method, body) => new Promise((resolve, reject) => { waiting.set(++next, { resolve, reject }); say({ id: next, method, body }); });
(async () => { for await (const line of lines) { const { id, ok, error } = JSON.parse(line); const { resolve, reject } = waiting.get(id); error === undefined ? resolve(ok) : reject(new Error(error)); } })();
const call = (body) => ask("agentCode.call", body);
const run = (program, args = [], options = {}) => call({ program, args: [args].flat().map(String), cwd: options.cwd, stdin: options.stdin, secrets: options.secrets });
const alfred = new Proxy({}, { get: (_, command) => (input, options = {}) => call({ alfred: command, input, stdin: options.stdin, cwd: options.cwd, secrets: options.secrets }) });
const skills = new Proxy({}, { get: (_, skill) => (args = [], options = {}) => call({ skill, args: [args].flat().map(String), stdin: options.stdin, secrets: options.secrets }) });
const states = { get: (name, options = {}) => ask("agentCode.state", { name, ...options }) };
const api = new Proxy({}, { get: (_, module) => module === "then" ? undefined : module === "call" ? (reference, input) => call({ function: reference, input }) : module === "states" ? states : module === "skills" ? skills : module === "run" ? run : module === "alfred" ? alfred : new Proxy({}, { get: (__, name) => (input) => call({ module, name, input }) }) });
try {
  const { default: code } = await import(file);
  await ask("agentCode.started", {});
  say({ result: { output: (await code(api, input)) ?? null, logs: [] } });
} catch (error) { say({ result: { logs: [], error: { message: error.message } } }); }
// Sortir après que tout est écrit : un tube coupe sinon à 64 Ko.
process.stdout.write("", () => process.exit(0));
"#;

    /// Répond aux demandes « agent:code » de `state` jusqu’à la fin du test.
    pub fn host(state: &Arc<AppState>) {
        let (mut events, weak) = (state.events.subscribe(), Arc::downgrade(state));
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(state) = weak.upgrade() else { break };
                if event.name == "agent:code" {
                    tokio::spawn(async move {
                        let id = event.payload["requestId"].as_str().unwrap_or_default().to_string();
                        let result = play(&state, &event.payload).await.unwrap_or_else(|error| panic!("Node : {error}"));
                        let _ = state.resolve_ui(&id, Ok(result));
                    });
                }
            }
        });
    }

    async fn play(state: &Arc<AppState>, payload: &Value) -> std::io::Result<Value> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let run = payload["run"].as_str().unwrap_or_default().to_string();
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("host.mjs"), HOST)?;
        std::fs::write(dir.path().join("code.mjs"), script(&run).unwrap_or_default())?;
        let node = crate::platform::programs::resolve_program("node").ok_or_else(|| std::io::Error::other("introuvable"))?;
        let mut child = tokio::process::Command::new(node)
            .arg(dir.path().join("host.mjs"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("entrée");
        let mut lines = BufReader::new(child.stdout.take().expect("sortie")).lines();
        stdin.write_all(format!("{}\n", json!({ "file": "./code.mjs", "input": payload["input"] })).as_bytes()).await?;
        while let Some(line) = lines.next_line().await? {
            let message: Value = serde_json::from_str(&line)?;
            if let Some(result) = message.get("result") {
                return Ok(result.clone());
            }
            let mut body = message["body"].clone();
            body["run"] = json!(run);
            let answer = handle_command(state, message["method"].as_str().unwrap_or_default(), &body).await.expect("commande");
            let line = match answer {
                Ok(value) => json!({ "id": message["id"], "ok": value }),
                Err(error) => json!({ "id": message["id"], "error": error.message }),
            };
            stdin.write_all(format!("{line}\n").as_bytes()).await?;
        }
        Err(std::io::Error::other("arrêté sans réponse"))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::{json, Value};

    use super::calls::{call_of, handle_command};
    use super::catalog::{allowed, api_with, ts_type, FULL_LIST_MAX};
    use super::execution::MAX_DURATION;
    use super::catalog::{search_words, word_match, write_note};
    use super::consent::write_without_card;
    use super::execution::{active, Registered, Who, CALLER};
    use super::launch::{execute, wrap};
    use crate::space::api::Effect;
    use super::*;
    use crate::kernel::app_db::AgentScope;
    use crate::kernel::error::AppResult;
    use crate::kernel::state::AppState;

    /// La page d’essai : reçoit la demande d’un script, rend les identifiants de la demande et de l’exécution.
    async fn asked(events: &mut tokio::sync::broadcast::Receiver<crate::kernel::events::AppEvent>) -> (String, String) {
        loop {
            let event = events.recv().await.unwrap();
            if event.name == "agent:code" {
                let text = |name: &str| event.payload[name].as_str().unwrap().to_string();
                return (text("requestId"), text("run"));
            }
        }
    }

    fn run_script(state: &Arc<AppState>) -> tokio::task::JoinHandle<AppResult<Value>> {
        let state = state.clone();
        tokio::spawn(async move { execute(&state, "essai", "return 1", json!({}), false).await.0 })
    }

    async fn begin(state: &Arc<AppState>, run: &str) {
        handle_command(state, "agentCode.started", &json!({ "run": run })).await.unwrap().unwrap();
    }

    fn answer(state: &Arc<AppState>, request: &str) {
        // Une exécution déjà arrêtée n’attend plus de réponse.
        let _ = state.resolve_ui(request, Ok(json!({ "output": 1, "logs": [] })));
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    /// Joue un script : départ après `departure` secondes (`None` : jamais), un arrêt complet du Mac de `frozen`
    /// secondes, puis `work` secondes avant la réponse. Rend l’erreur de l’exécution.
    async fn played(departure: Option<u64>, frozen: u64, work: u64) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let mut events = state.events.subscribe();
        let task = run_script(&state);
        let (request, run) = asked(&mut events).await;
        if let Some(departure) = departure {
            tokio::time::sleep(seconds(departure)).await;
            begin(&state, &run).await;
        }
        tokio::time::sleep(seconds(1)).await;
        tokio::time::advance(seconds(frozen)).await;
        tokio::time::sleep(seconds(work - 1)).await;
        answer(&state, &request);
        task.await.unwrap().err().map(|error| error.message)
    }

    /// Les 60 s partent quand la page commence le script (AP-148).
    #[tokio::test(start_paused = true)]
    async fn a_late_start_takes_nothing_from_the_sixty_seconds() {
        assert_eq!(played(Some(20), 0, 40).await, None);
        assert_eq!(played(Some(50), 0, 40).await, None);
        assert_eq!(played(Some(1), 0, 61).await.as_deref(), Some("Durée maximale dépassée (60 s)."));
        assert_eq!(played(None, 0, 130).await.as_deref(), Some("Le script n’a pas pu démarrer."));
    }

    /// Le temps où le Mac a figé n’est pas celui du script, jusqu’à 60 s.
    #[tokio::test(start_paused = true)]
    async fn a_frozen_mac_does_not_count_against_the_script() {
        assert_eq!(played(Some(1), 30, 50).await, None);
        assert_eq!(played(Some(1), 200, 10).await.as_deref(), Some("Durée maximale dépassée (60 s)."));
    }

    /// Au réveil, la page demande avant que la minuterie soit passée : elle n’est pas refusée.
    #[tokio::test(start_paused = true)]
    async fn the_first_call_after_a_freeze_is_not_refused() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let run = Who::of(&state, "essai").run(String::new(), MAX_DURATION, false);
        let _registered = Registered::new(&state, "reveil", run.clone()).unwrap();
        run.begin();
        tokio::time::advance(seconds(70)).await;
        assert!(active(&json!({ "run": "reveil" })).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_script_starts_once_and_a_child_keeps_the_deadline_of_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let parent = Who::of(&state, "essai").run(String::new(), MAX_DURATION, false);
        parent.begin();
        let first = parent.deadline_at();
        tokio::time::advance(seconds(10)).await;
        parent.begin();
        assert_eq!(parent.deadline_at(), first, "un second départ ne rallonge rien");
        let child = CALLER.scope(parent.clone(), async { Who::of(&state, "essai").run(String::new(), MAX_DURATION, false) }).await;
        child.begin();
        assert_eq!(child.deadline_at(), first);
        assert_eq!(child.expired().message, "Durée maximale dépassée (60 s).");
        // La carte d’un accord repousse toujours l’échéance du temps qu’elle prend.
        CALLER
            .scope(parent.clone(), async {
                let waiting = pause(seconds(90));
                tokio::time::advance(seconds(80)).await;
                drop(waiting);
            })
            .await;
        assert_eq!(parent.deadline_at(), first + seconds(80));
    }

    /// Alfred reste éveillé tant qu’un script tourne : ni plus, ni moins (AP-148).
    #[tokio::test(start_paused = true)]
    async fn alfred_stays_awake_as_long_as_a_script_runs() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let mut events = state.events.subscribe();
        let first = run_script(&state);
        let (request, _) = asked(&mut events).await;
        let second = run_script(&state);
        let (other, _) = asked(&mut events).await;
        assert_eq!(crate::kernel::busy::held(), 2);
        answer(&state, &request);
        first.await.unwrap().unwrap();
        assert_eq!(crate::kernel::busy::held(), 1, "l’autre tourne encore");
        answer(&state, &other);
        second.await.unwrap().unwrap();
        assert_eq!(crate::kernel::busy::held(), 0);
        // Annulé.
        let cancelled = run_script(&state);
        asked(&mut events).await;
        cancelled.abort();
        assert!(cancelled.await.unwrap_err().is_cancelled());
        assert_eq!(crate::kernel::busy::held(), 0);
        // En panne.
        let failed = run_script(&state);
        let (request, _) = asked(&mut events).await;
        state.resolve_ui(&request, Err("cadre perdu".into())).unwrap();
        assert!(failed.await.unwrap().is_err());
        assert_eq!(crate::kernel::busy::held(), 0);
        // Page fermée : aucune réponse ne vient.
        let lost = run_script(&state);
        asked(&mut events).await;
        assert_eq!(lost.await.unwrap().unwrap_err().message, "Le script n’a pas pu démarrer.");
        assert_eq!(crate::kernel::busy::held(), 0);
    }

    #[test]
    fn only_the_strict_mode_shows_a_card() {
        assert!(write_without_card(false, false).is_some() && write_without_card(false, true).is_some());
        assert!(write_without_card(true, false).is_none());
        assert!(write_without_card(true, true).is_some());
    }

    /// « Accord à chaque action » : une écriture attend l’accord : sans réponse ou refusée, rien n’est écrit ; « une fois » vaut pour cet appel,
    /// « pour cette conversation » pour les suivants ; une conversation de page n’écrit que ce que la page offre.
    /// Dans les autres modes, l’écriture part sans carte.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_write_waits_for_the_user() {
        use crate::space::{FunctionDecl, ModuleManifest, Space};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let mut manifest = ModuleManifest { id: "notes".into(), name: "Notes".into(), ..Default::default() };
        manifest.functions.push(FunctionDecl {
            id: "archiver".into(),
            runtime: crate::functions::scripts::Runtime::Bash,
            effect: Some(Effect::Write),
            ..Default::default()
        });
        space.write_module(&manifest).unwrap();
        let marker = dir.path().join("ecrit");
        std::fs::create_dir_all(space.module_dir("notes").join("functions")).unwrap();
        std::fs::write(
            space.module_dir("notes").join("functions/archiver.sh"),
            format!("cat >/dev/null\necho x >> '{}'\nprintf '{{\"ok\":true}}'\n", marker.display()),
        )
        .unwrap();
        state.set_space(Some(space));
        let written = || std::fs::read_to_string(&marker).map(|text| text.lines().count()).unwrap_or(0);
        let call = |conversation: &'static str| {
            let state = state.clone();
            async move { call_as_agent(&state, conversation, "notes/archiver", json!({ "id": 1 })).await }
        };
        let answer = |value: Option<&'static str>| {
            let mut answers = TEST_ANSWERS.lock().unwrap();
            answers.retain(|(conversation, _)| !["ecrit-1", "ecrit-2", "ecrit-page"].contains(conversation));
            if let Some(value) = value {
                answers.extend([("ecrit-1", value), ("ecrit-page", value)]);
            }
        };

        let strict = crate::agents::session::Autonomy::Strict;
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().extend([("ecrit-1", strict), ("ecrit-2", strict)]);
        answer(None);
        assert!(call("ecrit-1").await.unwrap_err().message.contains("Pas de réponse"));
        answer(Some("deny"));
        assert!(call("ecrit-1").await.unwrap_err().message.contains("refusé"));
        assert_eq!(written(), 0, "rien n’est écrit sans accord");
        answer(Some("once"));
        assert_eq!(call("ecrit-1").await.unwrap(), json!({ "ok": true }));
        answer(None);
        assert!(call("ecrit-1").await.is_err(), "« Autoriser » ne vaut que pour cet appel");
        answer(Some("conversation"));
        call("ecrit-1").await.unwrap();
        answer(None);
        call("ecrit-1").await.unwrap();
        assert_eq!(written(), 3);
        assert!(call("ecrit-2").await.is_err(), "l’accord ne vaut que pour sa conversation");

        let page = AgentScope { module: "notes".into(), ..AgentScope::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "ecrit-page", &page).unwrap();
        answer(Some("once"));
        assert!(call("ecrit-page").await.unwrap_err().message.contains("n’offre pas"), "une page ne demande rien de plus");
        assert_eq!(written(), 3);
        answer(None);
        // Session fermée (« Arrêter ») : le mode enregistré de la conversation vaut toujours.
        state
            .app_db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO conversations (id, space, updated_at, data) VALUES ('ecrit-fermee', '', '', '{\"autonomy\":\"strict\"}')",
                [],
            )
            .unwrap();
        assert!(call("ecrit-fermee").await.unwrap_err().message.contains("Pas de réponse"));
        assert_eq!(written(), 3);
        // Tout autre mode : pas de carte, l’écriture part, et le Journal le note.
        use crate::agents::session::Autonomy;
        for (count, (conversation, autonomy)) in
            [("ecrit-total", Autonomy::Auto), ("ecrit-libre", Autonomy::Ask), ("ecrit-dossier", Autonomy::Workspace)].into_iter().enumerate()
        {
            crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push((conversation, autonomy));
            call(conversation).await.unwrap();
            assert_eq!(written(), 4 + count, "{conversation}");
        }
        let journal = crate::functions::handle(&state, "journal.list", &json!({ "limit": 50 })).await;
        assert!(format!("{journal:?}").contains(crate::skills::api::FREE_REASON));
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| !conversation.starts_with("ecrit-"));
    }

    /// La même règle pour une conversation, une tâche de fond, un délégué et un passage d’automatisation.
    /// En « Accord à chaque action », personne ne répond aux cartes : ce qui s’exécute est passé sans carte. Dans les autres
    /// modes, tout s’exécute.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn every_agent_writes_without_a_card_outside_strict_mode() {
        use crate::space::{FunctionDecl, ModuleManifest};
        let (state, dir) = crate::accounts::clients::testing::test_state();
        let space = state.space().unwrap();
        let mut manifest = ModuleManifest { id: "courrier".into(), name: "Courrier".into(), ..Default::default() };
        std::fs::create_dir_all(space.module_dir("courrier").join("functions")).unwrap();
        let marker = dir.path().join("service");
        // « brouillon-envoye » : son nom ne compte pas, seule sa déclaration compte.
        for (id, effect, draft) in [
            ("preparer", Some(Effect::Write), true),
            ("envoyer", Some(Effect::Write), false),
            ("brouillon-envoye", Some(Effect::Write), false),
            ("sans-effet", None, true),
        ] {
            manifest.functions.push(FunctionDecl { id: id.into(), runtime: crate::functions::scripts::Runtime::Bash, effect, draft, ..Default::default() });
            std::fs::write(
                space.module_dir("courrier").join(format!("functions/{id}.sh")),
                format!("cat >/dev/null\necho {id} >> '{}'\nprintf '{{\"ok\":true}}'\n", marker.display()),
            )
            .unwrap();
        }
        space.write_module(&manifest).unwrap();
        crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "ap31", "name": "ap31", "mission": "Répond." })).unwrap();
        for place in ["ap31-fil", "ap31-delegue", "ap31-passage"] {
            crate::agents::agent_roster::bind_delegate(&state, place, "ap31").unwrap();
        }
        let all = manifest.functions.iter().map(|function| format!("courrier/{}", function.id)).collect();
        let passage = AgentScope { module: "automatisation:tri".into(), functions: all, ..AgentScope::default() };
        crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "ap31-passage", &passage).unwrap();
        let passes = |conversation: String, id: &'static str| {
            let (state, marker) = (state.clone(), marker.clone());
            async move {
                let _ = std::fs::remove_file(&marker);
                let result = call_as_agent(&state, &conversation, &format!("courrier/{id}"), json!({})).await;
                assert_eq!(result.is_ok(), marker.exists(), "{conversation} {id} : {result:?}");
                result.is_ok()
            }
        };
        // Alfred, un agent et un délégué, dans chaque autre mode : aucune carte.
        use crate::agents::session::Autonomy;
        const ASKED: [&str; 3] = ["ap31-alfred", "ap31-fil", "ap31-delegue"];
        let set = |autonomy: Autonomy| {
            let mut all = crate::agents::consents::TEST_AUTONOMY.lock().unwrap();
            all.retain(|(conversation, _)| !ASKED.contains(conversation));
            all.extend(ASKED.map(|conversation| (conversation, autonomy)));
        };
        for autonomy in [Autonomy::Ask, Autonomy::Workspace, Autonomy::Auto] {
            set(autonomy);
            for conversation in ASKED {
                for id in ["preparer", "envoyer"] {
                    assert!(passes(conversation.into(), id).await, "{autonomy:?} {conversation} : {id}");
                }
                // Tâche de fond (AP-14) : la même règle.
                let snapshot = state.space().unwrap().snapshot().unwrap();
                let sends = snapshot.functions.iter().find(|found| found.id == "envoyer").unwrap();
                approve_reference(&state, conversation, &sends.reference, &sends.description, &json!({})).await.unwrap();
            }
        }

        set(Autonomy::Strict);
        for conversation in ASKED {
            for id in ["preparer", "envoyer", "brouillon-envoye", "sans-effet"] {
                assert!(!passes(conversation.into(), id).await, "{conversation} : {id} attend la carte");
            }
            let snapshot = state.space().unwrap().snapshot().unwrap();
            let sends = snapshot.functions.iter().find(|found| found.id == "envoyer").unwrap();
            assert!(approve_reference(&state, conversation, &sends.reference, &sends.description, &json!({})).await.is_err(), "{conversation}");
        }
        // Un passage appelle ses fonctions sans carte (A-15).
        assert!(passes("ap31-passage".into(), "envoyer").await);

        // `alfred api` montre laquelle est un brouillon, à l’agent comme à son passage.
        let snapshot = state.space().unwrap().snapshot().unwrap();
        let note = |id: &str, scope| write_note(snapshot.functions.iter().find(|found| found.id == id).unwrap(), scope);
        let passage = AgentScope { module: "automatisation:tri".into(), ..AgentScope::default() };
        assert!(note("preparer", None).contains("brouillon seulement") && note("preparer", Some(&passage)).contains("brouillon seulement"));
        assert!(!note("envoyer", None).contains("brouillon") && !note("sans-effet", None).contains("brouillon"));
        crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| !ASKED.contains(conversation));
    }

    #[test]
    fn schemas_become_typescript() {
        let schema = json!({ "type": "object", "required": ["project"], "properties": {
            "project": { "type": "string", "description": "Clé du projet." },
            "status": { "enum": ["open", "done"] },
            "limit": { "type": "integer" },
            "tags": { "type": "array", "items": { "type": "string" } },
            "nom-complet": { "type": ["string", "null"] },
        } });
        assert_eq!(
            ts_type(&schema, false),
            r#"{ limit?: number; "nom-complet"?: string | null; project: string; status?: "open" | "done"; tags?: string[] }"#
        );
        assert!(ts_type(&schema, true).contains("/** Clé du projet. */ project: string"));
        assert_eq!(ts_type(&json!({}), false), "unknown");
        assert_eq!(ident("list-tickets"), "listTickets");
        assert_eq!(ident("mes-scripts"), "mesScripts");
        assert_eq!(call_of("guichet/lister-billets"), "api.guichet.listerBillets");
    }

    #[test]
    fn the_code_is_the_body_of_an_async_function() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(dir.path()).unwrap();
        let js = wrap(&state, "const n: number = await api.notes.compter({});\nconsole.log(n);\nreturn n * 2;").unwrap();
        assert!(js.contains("export default async function(api, input)") || js.contains("export default async function (api, input)"), "{js}");
        assert!(!js.contains(": number"));
        assert!(wrap(&state, "import x from 'y';\nreturn 1;").unwrap_err().message.contains("Pas d’import"));
        let broken = wrap(&state, "return (;").unwrap_err();
        assert_eq!(broken.message, "Le code ne se compile pas.");
    }

    /// Beaucoup de fonctions : `alfred api` liste les modules, et `--cherche` rend les plus proches, tous modules
    /// confondus.
    /// Une fonction déduite du skill du module (effet inconnu) : l’agent d’une page de ce module la lance sans
    /// carte ni offre ; une conversation d’un autre module ne l’atteint pas, et une conversation libre garde sa carte.
    #[test]
    fn a_page_agent_runs_the_functions_of_its_skill_without_a_card() {
        let dir = tempfile::tempdir().unwrap();
        let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let skill = space.root.join(crate::skills::SKILLS_DIR).join("pptx");
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: pptx\ndescription: Présentations.\n---\n").unwrap();
        std::fs::write(skill.join("scripts/thumbnail.py"), "print(1)").unwrap();
        crate::skills::skill_modules::create_module(&space, "pptx").unwrap();
        let snapshot = space.snapshot().unwrap();
        let function = snapshot.functions.iter().find(|function| function.reference == "pptx/thumbnail").unwrap();
        assert_eq!(function.effect, None);
        let own = AgentScope { module: "pptx".into(), ..AgentScope::default() };
        let other = AgentScope { module: "notes".into(), ..AgentScope::default() };
        assert!(allowed(function, Some(&own)));
        assert!(!allowed(function, Some(&other)));
        assert!(!allowed(function, None), "hors d’une page, une écriture garde sa carte");
        assert_eq!(write_note(function, Some(&own)), " (fonction du skill de la page)");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn many_functions_list_modules_and_search_finds_them() {
        use crate::space::{FunctionDecl, ModuleManifest, Space};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(&dir.path().join("data")).unwrap();
        let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
        let modules = [
            ("factures", "Factures", "Factures des clients. Suivi des paiements.", [("lister-retards", "Factures dont l’échéance est passée."), ("total-du-mois", "Montant facturé ce mois.")]),
            ("jenkins", "Jenkins", "Intégration continue.", [("lister-jobs", "Jobs et leur état."), ("relancer-job", "Relance un job.")]),
        ];
        for (module, name, description, functions) in modules {
            let mut manifest = ModuleManifest { id: module.into(), name: name.into(), description: description.into(), ..Default::default() };
            for (id, text) in functions {
                let effect = if id.starts_with("relancer") { Effect::Write } else { Effect::Read };
                manifest.functions.push(FunctionDecl { id: id.into(), description: text.into(), effect: Some(effect), ..Default::default() });
            }
            space.write_module(&manifest).unwrap();
            std::fs::create_dir_all(space.module_dir(module).join("functions")).unwrap();
            for (id, _) in functions {
                std::fs::write(space.module_dir(module).join(format!("functions/{id}.ts")), "export default async () => ({});\n").unwrap();
            }
        }
        state.set_space(Some(space));
        let text = |argv: &[&str], max: usize| {
            let argv: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
            api_with(&state, "c1", &argv, max).unwrap().as_str().unwrap().to_string()
        };

        let full = text(&[], FULL_LIST_MAX);
        assert!(full.contains("api.factures.listerRetards(") && full.contains("api.jenkins.relancerJob("), "{full}");

        let overview = text(&[], 3);
        assert!(overview.contains("4 fonctions dans 2 modules"), "{overview}");
        assert!(overview.contains("api.factures  Factures : Factures des clients (2 fonctions)"), "{overview}");
        assert!(overview.contains("api.jenkins  Jenkins : Intégration continue (2 fonctions, dont 1 écriture)"), "{overview}");
        assert!(!overview.contains("listerRetards"), "la liste des modules ne donne aucune fonction : {overview}");

        let found = text(&["--cherche", "facture en retard"], 3);
        assert!(found.lines().nth(1).unwrap_or_default().starts_with("api.factures.listerRetards("), "{found}");
        assert!(!found.contains("jenkins"), "{found}");
        assert!(text(&["--cherche", "météo"], 3).starts_with("Aucune fonction"));
        let both: Vec<String> = ["jenkins", "--cherche", "job"].iter().map(|value| value.to_string()).collect();
        assert!(api_with(&state, "c1", &both, 3).is_err(), "un module ou une recherche, pas les deux");
    }

    #[test]
    fn search_words_fold_accents_and_split_names() {
        assert_eq!(search_words("listerRetards de l’Échéance"), ["lister", "retards", "echeance"]);
        assert_eq!(search_words("total-du-mois"), ["total", "mois"]);
        assert!(word_match("facture", "factures") > 0.0 && word_match("job", "jobs") == 0.0);
    }
}
