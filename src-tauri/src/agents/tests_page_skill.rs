//! Les marches « script » et « page-skill », jouées mot pour mot (`docs/espace/marches/`). « page-skill » : un agent fait déjà un travail avec
//! un skill, un script gardé et une automatisation ; l’utilisateur veut une page. Chaque commande de l’exemple passe par la
//! CLI, puis la page, l’agent et l’automatisation passent par le module, qui lance le script du skill. Le cadre invisible
//! (Code Mode et fonctions TypeScript) est joué par Node.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::accounts::clients::testing::{invoke, test_state};
use crate::kernel::state::AppState;

const SCRIPT: &str = "import argparse, json, os\np = argparse.ArgumentParser(description='Suit les colis.')\np.add_argument('--jours', type=int, default=7)\nargs = p.parse_args()\nprint(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'colis.json'), encoding='utf-8').read())\n";

/// Joue une fonction TypeScript d’un module : `functions.call` et `db` seulement, par les commandes que la coquille emploie.
const HOST: &str = r#"
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const say = (message) => process.stdout.write(JSON.stringify(message) + "\n");
globalThis.ask = async (command, args) => { say({ command, args }); const { ok, error } = JSON.parse((await lines.next()).value); if (error !== undefined) throw new Error(error); return ok; };
const { file, input } = JSON.parse((await lines.next()).value);
try { const { default: run } = await import(pathToFileURL(file)); say({ result: (await run(input)) ?? null }); } catch (error) { say({ failed: error.message }); }
process.exit(0);
"#;
const SDK: &str = r#"
export const functions = { call: (reference, input) => ask("functions.call", { function: reference, input }) };
export const db = { query: (sql, params = []) => ask("frame.db.query", { sql, params }), execute: (sql, params = []) => ask("frame.db.execute", { sql, params }) };
export const states = {};
"#;

fn host_functions(state: &Arc<AppState>) {
    let (mut events, weak) = (state.events.subscribe(), Arc::downgrade(state));
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            let Some(state) = weak.upgrade() else { break };
            if event.name == "agent:notify" {
                let _ = state.resolve_ui(event.payload["requestId"].as_str().unwrap_or_default(), Ok(json!({ "system": false })));
            }
            if event.name == "function:call" {
                tokio::spawn(async move {
                    let id = event.payload["requestId"].as_str().unwrap_or_default().to_string();
                    let played = play(&state, event.payload["function"].as_str().unwrap_or_default(), &event.payload["input"]).await;
                    let _ = state.resolve_ui(&id, played);
                });
            }
        }
    });
}

async fn play(state: &Arc<AppState>, reference: &str, input: &Value) -> Result<Value, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (module, id) = reference.split_once('/').unwrap();
    let source = std::fs::read_to_string(state.space().unwrap().function_file(module, id)).unwrap();
    let code = crate::studio::transpile::transpile(&source, &format!("{id}.ts")).map_err(|errors| errors[0].message.clone())?;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("host.mjs"), HOST).unwrap();
    std::fs::create_dir_all(dir.path().join("node_modules/@alfred/sdk")).unwrap();
    std::fs::write(dir.path().join("node_modules/@alfred/sdk/package.json"), r#"{"type":"module","main":"index.js"}"#).unwrap();
    std::fs::write(dir.path().join("node_modules/@alfred/sdk/index.js"), SDK).unwrap();
    let file = dir.path().join("function.mjs");
    std::fs::write(&file, code).unwrap();
    let mut child = tokio::process::Command::new(crate::agents::resolve_program("node").expect("node"))
        .arg(dir.path().join("host.mjs"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    stdin.write_all(format!("{}\n", json!({ "file": file, "input": input })).as_bytes()).await.unwrap();
    while let Some(line) = lines.next_line().await.unwrap() {
        let message: Value = serde_json::from_str(&line).unwrap();
        if let Some(result) = message.get("result") {
            return Ok(result.clone());
        }
        if let Some(error) = message["failed"].as_str() {
            return Err(error.to_string());
        }
        let mut args = message["args"].clone();
        args["subject"] = json!({ "kind": "function", "module": module, "reference": reference });
        args["caller"] = json!(reference);
        let answer = match invoke(state, message["command"].as_str().unwrap(), args).await {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": error.message }),
        };
        stdin.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
    }
    Err("arrêtée sans réponse".into())
}

/// Lance un bloc de la marche dans un vrai shell, où `alfred` rend ses arguments : la CLI les reçoit tels quels.
async fn shell(state: &Arc<AppState>, conversation: &str, block: &str) -> Value {
    let root = state.space().unwrap().root.clone();
    let shim = "alfred() { python3 -c 'import json, sys; print(json.dumps({\"argv\": sys.argv[1:], \"stdin\": \"\" if sys.stdin.isatty() else sys.stdin.read()}))' \"$@\"; }\n";
    let output = std::process::Command::new("sh").arg("-c").arg(format!("{shim}{block}")).stdin(std::process::Stdio::null()).output().unwrap();
    let mut call: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{block}\n{error}\n{}", String::from_utf8_lossy(&output.stderr)));
    call["cwd"] = json!(root);
    crate::entry::agent_cli::handle(state, conversation, &call).await.unwrap_or_else(|error| panic!("{block}\n→ {} {:?}", error.message, error.detail))
}

/// Écrit les fichiers `.alfred/…` de la marche, comme l’agent avec l’outil de son harnais : « `chemin` : » puis le bloc.
fn write_files(state: &Arc<AppState>, guide: &str) -> usize {
    let root = state.space().unwrap().root.clone();
    let mut written = 0;
    for part in guide.split("\n`.alfred/").skip(1) {
        let (name, rest) = part.split_once("` :\n\n```").unwrap();
        let body = rest.split_once('\n').unwrap().1.split("\n```").next().unwrap();
        let path = root.join(".alfred").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
        written += 1;
    }
    written
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_takes_over_the_work_of_an_agent_as_the_guide_says() {
    let (state, _dir) = test_state();
    let root = state.space().unwrap().root.clone();
    let skill = root.join("skills/colis");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: colis\ndescription: Suit les colis.\n---\n`scripts/suivre.py --jours 7`.\n").unwrap();
    std::fs::write(skill.join("scripts/suivre.py"), SCRIPT).unwrap();
    let arrive = |all: Value| std::fs::write(skill.join("scripts/colis.json"), all.to_string()).unwrap();
    arrive(json!([{ "numero": "A1", "etat": "en route" }]));
    crate::skills::code_mode::testing::host(&state);
    host_functions(&state);

    // Avant : l’agent, son skill, son script gardé et son automatisation, sans module.
    let sheet = json!({ "id": "colis", "name": "Colis", "mission": "Suit les colis.", "instructions": "Lance scripts/releve.ts.", "skills": ["colis"], "modules": [] });
    crate::agents::agent_roster::save_by_user(&state, &sheet).unwrap();
    crate::agents::agent_roster::bind(&state, "fil-colis", "colis").unwrap();
    let kept = "// Relève les colis. input : { jours }\nconst colis = (await api.skills.suivre([\"--jours\", String(input.jours)])).json;\nreturn { total: colis.length };";
    let tool = |conversation: &'static str, name: &'static str, args: Value| {
        let state = state.clone();
        async move { crate::entry::agent_tools::run_tool(&state, conversation, name, &args).await.unwrap_or_else(|error| panic!("{name} : {}", error.message)) }
    };
    tool("fil-colis", "notebook_write", json!({ "path": "scripts/releve.ts", "text": kept })).await;
    let made = tool("fil-colis", "create_automation", json!({
        "name": "Relevé des colis", "trigger": { "kind": "cron", "cron": "0 8 * * *" },
        "action": { "kind": "script", "function": "scripts/releve.ts", "input": { "jours": 7 } }
    }))
    .await;
    let pass = || async { invoke(&state, "automations.runNow", json!({ "id": made["id"] })).await.unwrap() };
    let before = pass().await;
    assert_eq!(before["output"]["total"], 1, "{before}");
    assert!(state.space().unwrap().module_ids().is_empty(), "un travail d’agent n’a pas de module");

    // La marche, par Builder.
    crate::agents::agent_roster::bind_for_test(&state, "fil-builder", crate::agents::agent_roster::BUILDER);
    let guide = include_str!("../../../docs/espace/marches/page-skill.md").replace("\r\n", "\n");
    let example = guide.split("## Exemple complet").nth(1).unwrap();
    assert_eq!(write_files(&state, example), 3);
    let block = |fence: &str, rank: usize| -> String {
        example.split(&format!("\n```{fence}\n")).skip(1).filter_map(|rest| rest.split("\n```").next()).filter(|text| if fence.is_empty() { text.starts_with("alfred ") } else { !text.contains("api.") }).nth(rank).unwrap().to_string()
    };
    let placed = shell(&state, "fil-builder", &block("", 0)).await;
    assert_eq!(placed["page"], "colis/colis", "{placed}");
    let migration = example.split("0001_colis.sql` : `").nth(1).unwrap().split('`').next().unwrap();
    std::fs::create_dir_all(root.join("modules/colis/migrations")).unwrap();
    std::fs::write(root.join("modules/colis/migrations/0001_colis.sql"), migration).unwrap();
    let ran = shell(&state, "fil-builder", &block("", 1)).await;
    assert_eq!((&ran["result"]["total"], &ran["saved"]["status"]), (&json!(1), &json!("accepted")), "{ran}");
    let file = root.join("modules/colis/functions/relever.ts");
    let saved = std::fs::read_to_string(&file).unwrap();
    let edited = format!("import {{ db }} from \"@alfred/sdk\";\n{}", saved.replacen("  return {", &format!("{}\n  return {{", block("ts", 0)), 1));
    std::fs::write(&file, edited).unwrap();
    std::fs::write(root.join("modules/colis/pages/colis.tsx"), block("tsx", 0)).unwrap();
    let checked = shell(&state, "fil-builder", "alfred check --module colis").await;
    assert_eq!(checked["ok"], true, "{checked}");
    let sheet = shell(&state, "fil-builder", &block("", 2)).await;
    assert_eq!(sheet["status"], "active", "{sheet}");
    let changed = shell(&state, "fil-builder", &block("", 3)).await;
    assert_eq!(changed["id"], made["id"], "la même automatisation, pas une deuxième : {changed}");

    // Après : l’automatisation, l’agent et la page passent par le module, qui lance le script du skill.
    arrive(json!([{ "numero": "A1", "etat": "livré" }, { "numero": "B2", "etat": "en route" }]));
    let after = pass().await;
    assert_eq!((&after["ok"], &after["error"]), (&json!(true), &Value::Null), "{after}");
    let rows = invoke(&state, "frame.db.query", json!({ "subject": { "kind": "page", "module": "colis", "reference": "colis/colis" }, "sql": "SELECT numero, etat FROM colis_colis ORDER BY numero", "params": [] })).await.unwrap();
    assert_eq!(rows, json!([{ "numero": "A1", "etat": "livré" }, { "numero": "B2", "etat": "en route" }]));
    let called = shell(&state, "fil-colis", "alfred call colis/relever").await;
    assert!(called.to_string().contains("\"nouveaux\":0") && called.to_string().contains("\"total\":2"), "{called}");
    let journal = shell(&state, "fil-builder", "alfred read_journal --kind function").await;
    let journal = journal.to_string();
    assert!(journal.contains("colis/relever") && journal.contains("colis/suivre"), "{journal}");
    let agent = crate::agents::agent_roster::find(&state, "colis").unwrap().unwrap().definition;
    assert_eq!((agent.skills, agent.modules), (Vec::<String>::new(), vec!["colis".to_string()]));
    let automations = tool("fil-builder", "list_automations", json!({})).await;
    let listed = automations.to_string();
    assert_eq!(listed.matches("releve-des-colis").count(), 1, "{listed}");
    assert!(listed.contains("\"owner\":\"colis\""), "{listed}");
}

/// La marche « script » : le script gardé annonce une livraison une seule fois, puis part seul chaque matin, sans module.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_is_kept_and_scheduled_as_the_guide_says() {
    let (state, _dir) = test_state();
    let skill = state.space().unwrap().root.join("skills/colis");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: colis\ndescription: Suit les colis.\n---\n`scripts/suivre.py --jours 7`.\n").unwrap();
    std::fs::write(skill.join("scripts/suivre.py"), SCRIPT).unwrap();
    std::fs::write(skill.join("scripts/colis.json"), json!([{ "numero": "A1", "etat": "en route" }, { "numero": "B2", "etat": "livré" }]).to_string()).unwrap();
    crate::skills::code_mode::testing::host(&state);
    host_functions(&state);
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "colis", "name": "Colis", "mission": "Suit les colis.", "skills": ["colis"] })).unwrap();
    crate::agents::agent_roster::bind(&state, "fil-script", "colis").unwrap();
    let guide = include_str!("../../../docs/espace/marches/script.md").replace("\r\n", "\n");
    let blocks: Vec<&str> = guide.split("\n```\n").filter(|text| text.starts_with("alfred ")).collect();
    assert_eq!(write_files(&state, &guide), 2, "le script, puis l’automatisation");
    let [run, automate] = blocks.as_slice() else { panic!("{blocks:?}") };
    // `alfred run` lance un skill depuis la session ouverte d’un agent, absente ici : les passages jouent le script.
    assert_eq!(*run, "alfred run scripts/colis-livres.ts --input '{\"jours\": 7}'");
    let made = shell(&state, "fil-script", automate).await;
    for (expected, told) in [(1, "la livraison s’annonce"), (0, "un colis annoncé ne revient pas")] {
        let passed = invoke(&state, "automations.runNow", json!({ "id": made["id"] })).await.unwrap();
        assert_eq!((&passed["ok"], &passed["output"]["livres"]), (&json!(true), &json!(expected)), "{told} : {passed}");
    }
    assert!(state.space().unwrap().module_ids().is_empty());
}
