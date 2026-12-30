//! Un script gardé (`scripts/<nom>.ts`, AP-84) lancé par une automatisation, et les refus qu’il rencontrait (AP-97,
//! `docs/agents-et-pastille.md`). Le cadre invisible est joué par le test : il fait les appels du script au cœur.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::accounts::clients::testing::test_state;
use crate::kernel::state::AppState;

/// Agent « outlook » : un skill dont la commande est `command`, et la liste de capacités donnée.
fn agent(state: &AppState, conversation: &str, command: &str, capabilities: Value) {
    let skill = state.space().unwrap().root.join("skills").join(command);
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), format!("---\nname: {command}\ndescription: Mails.\n---\n`{command} list`.\n")).unwrap();
    crate::agents::agent_roster::save_by_user(
        state,
        &json!({ "id": "outlook", "name": "Outlook", "mission": "Lit les mails.", "skills": [command], "capabilities": capabilities }),
    )
    .unwrap();
    crate::agents::agent_roster::bind(state, conversation, "outlook").unwrap();
}

async fn keep(state: &Arc<AppState>, conversation: &str, name: &str, code: &str) {
    crate::entry::agent_tools::run_tool(state, conversation, "notebook_write", &json!({ "path": format!("scripts/{name}.ts"), "text": code })).await.unwrap();
}

/// Refus 1 : `create_automation` n’accepte qu’une fonction de module.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_puts_its_kept_script_in_an_automation() {
    let (state, _dir) = test_state();
    agent(&state, "garde-cree", "olkcree", json!(["automations"]));
    keep(&state, "garde-cree", "releve", "// relève\nreturn { total: 1 };").await;
    for (name, action) in [
        ("Script", json!({ "kind": "script", "function": "scripts/releve.ts" })),
        ("Étapes", json!({ "kind": "steps", "steps": [
            { "function": "scripts/releve.ts" },
            { "capability": "shell.notify", "input": { "title": "Relève" }, "when": "$prev.total > 0" }
        ] })),
    ] {
        let made = crate::entry::agent_tools::run_tool(
            &state,
            "garde-cree",
            "create_automation",
            &json!({ "name": name, "trigger": { "kind": "cron", "cron": "0 8 * * *" }, "action": action }),
        )
        .await
        .unwrap_or_else(|error| panic!("{name} : {}", error.message));
        assert_eq!(made["status"], "active", "{name} : {made}");
    }
}

/// Refus 2 : un agent dont la fiche n’a pas « Services en ligne » garde un script, mais ne peut pas le lancer.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_runs_its_kept_script_whatever_its_sheet() {
    let (state, _dir) = test_state();
    agent(&state, "garde-lance", "olklance", json!(["automations"]));
    keep(&state, "garde-lance", "releve", "// relève\nreturn 1;").await;
    // Sans interface, l’exécution n’aboutit pas : seul le refus compte ici. `--input` illisible s’arrête avant le cadre.
    let refused = crate::entry::agent_cli::handle(&state, "garde-lance", &json!({ "argv": ["run", "-", "--input", "{"], "stdin": "return 1;" })).await.unwrap_err();
    assert!(refused.message.contains("attend du JSON"), "{}", refused.message);

    // Par son nom court, d’où que parte la commande ; l’entrée arrive de PowerShell sans guillemets, coupée aux espaces.
    crate::skills::code_mode::testing::host(&state);
    keep(&state, "garde-lance", "double", "return { total: input.n * 2, depuis: input.depuis };").await;
    let elsewhere = tempfile::tempdir().unwrap();
    for argv in [
        json!(["run", "scripts/double.ts", "--input", "{\"n\": 3, \"depuis\": \"hier\"}"]),
        json!(["run", "scripts/double.ts", "--input", "{n:", "3,", "depuis:", "hier}"]),
        json!(["run", "scripts\\double.ts", "--input", "{n:3,depuis:hier}"]),
    ] {
        let ran = crate::entry::agent_cli::handle(&state, "garde-lance", &json!({ "argv": argv, "cwd": elsewhere.path() })).await;
        let ran = ran.unwrap_or_else(|error| panic!("{argv} : {}", error.message));
        assert_eq!(ran["result"], json!({ "total": 6, "depuis": "hier" }), "{argv} : {ran}");
    }
    let absent = crate::entry::agent_cli::handle(&state, "garde-lance", &json!({ "argv": ["run", "scripts/absent.ts"], "cwd": elsewhere.path() })).await.unwrap_err();
    assert!(absent.message.contains("scripts/double.ts"), "{}", absent.message);
}

/// Pose une automatisation comme l’agent, puis lance un passage comme la page Activité.
async fn automate(state: &Arc<AppState>, conversation: &str, name: &str, action: Value) -> Value {
    let args = json!({ "name": name, "trigger": { "kind": "webhook" }, "action": action });
    let made = crate::entry::agent_tools::run_tool(state, conversation, "create_automation", &args).await.unwrap_or_else(|error| panic!("{name} : {}", error.message));
    assert_eq!(made["status"], "active", "{made}");
    json!({ "id": made["id"] })
}

async fn pass(state: &Arc<AppState>, id: &Value) -> Value {
    crate::automations::handle(state, "automations.runNow", id).await.unwrap().unwrap()
}

async fn listed(state: &Arc<AppState>, id: &Value) -> Value {
    let all = crate::automations::handle(state, "automations.list", &Value::Null).await.unwrap().unwrap();
    all["automations"].as_array().unwrap().iter().find(|line| line["id"] == id["id"]).unwrap().clone()
}

/// Espace, agent sans « Services en ligne », et le cadre joué par Node.
fn desk(conversation: &str, command: &str) -> (Arc<AppState>, tempfile::TempDir) {
    let (state, dir) = test_state();
    agent(&state, conversation, command, json!(["automations"]));
    crate::skills::code_mode::testing::host(&state);
    (state, dir)
}

/// Le script tourne avec son entrée, `$prev` lit sa sortie, `when` et `stopIf` la jugent.
#[tokio::test(flavor = "multi_thread")]
async fn steps_read_the_output_of_a_kept_script() {
    let (state, _dir) = desk("garde-suite", "olksuite");
    keep(&state, "garde-suite", "releve", "// relève\nreturn { total: input.n, vu: input.event ?? null };").await;
    let steps = |n: u32, stop: &str| {
        json!({ "kind": "steps", "steps": [
            { "function": "scripts/releve.ts", "input": { "n": n }, "stopIf": stop },
            { "function": "scripts/releve.ts", "input": { "n": "$prev.total" }, "when": "$prev.total > 0" }
        ] })
    };
    let runs = automate(&state, "garde-suite", "Tourne", steps(2, "$prev.total == 0")).await;
    let done = pass(&state, &runs).await;
    assert_eq!((&done["ok"], &done["output"]["total"]), (&json!(true), &json!(2)), "{done}");
    let stops = automate(&state, "garde-suite", "Arrête", steps(0, "$prev.total == 0")).await;
    assert_eq!(pass(&state, &stops).await["output"]["total"], 0);
    let skipped = automate(&state, "garde-suite", "Passe", steps(0, "$prev.total > 9")).await;
    assert_eq!(pass(&state, &skipped).await["output"]["total"], 0, "la deuxième étape ne part pas");

    // La page montre le script avec l’affichage des fonctions ; son agent répond de l’automatisation.
    let line = listed(&state, &runs).await;
    assert_eq!(line["action"]["steps"][0]["function"], "outlook/scripts/releve.ts");
    assert_eq!(line["owner"], "outlook");
    let all = crate::automations::handle(&state, "automations.list", &Value::Null).await.unwrap().unwrap();
    let offered = all["functions"].as_array().unwrap().iter().find(|line| line["reference"] == "outlook/scripts/releve.ts").unwrap().clone();
    assert_eq!((&offered["moduleName"], &offered["description"]), (&json!("Outlook"), &json!("relève")));

    // `kind: script`, nommé par le chemin complet que donnent les consignes de l’agent.
    let full = crate::agents::agent_roster::notebook_dir(&state.space().unwrap(), "outlook").join("scripts").join("releve.ts");
    let whole = automate(&state, "garde-suite", "Entier", json!({ "kind": "script", "function": full.to_string_lossy(), "input": { "n": 7 } })).await;
    let done = pass(&state, &whole).await;
    assert_eq!(done["output"]["total"], 7, "{done}");
    assert!(listed(&state, &whole).await["scriptFile"].as_str().unwrap().ends_with("releve.ts"));
}

/// Le script change : la version actuelle tourne. Il est renommé, son agent est supprimé : l’erreur le dit, dans la page
/// et au passage.
#[tokio::test(flavor = "multi_thread")]
async fn the_current_version_runs_and_a_missing_script_says_so() {
    let (state, _dir) = desk("garde-change", "olkchange");
    keep(&state, "garde-change", "releve", "return { total: 1 };").await;
    let id = automate(&state, "garde-change", "Relève", json!({ "kind": "script", "function": "scripts/releve.ts" })).await;
    assert_eq!(pass(&state, &id).await["output"]["total"], 1);
    keep(&state, "garde-change", "releve", "return { total: 2 };").await;
    assert_eq!(listed(&state, &id).await["status"], "active");
    assert_eq!(pass(&state, &id).await["output"]["total"], 2);

    let scripts = crate::agents::agent_roster::notebook_dir(&state.space().unwrap(), "outlook").join("scripts");
    std::fs::rename(scripts.join("releve.ts"), scripts.join("autre.ts")).unwrap();
    let line = listed(&state, &id).await;
    assert_eq!(line["status"], "invalid");
    assert!(line["problem"].as_str().unwrap().contains("retiré, renommé") && line["problem"].as_str().unwrap().contains("scripts/autre.ts"), "{line}");
    let failed = pass(&state, &id).await;
    assert!(failed["ok"] == false && failed["error"].as_str().unwrap().contains("introuvable dans le carnet"), "{failed}");
    let refused = crate::entry::agent_tools::run_tool(
        &state,
        "garde-change",
        "create_automation",
        &json!({ "name": "Absent", "trigger": { "kind": "webhook" }, "function": "scripts/absent.ts" }),
    )
    .await
    .unwrap_err();
    assert!(refused.message.contains("scripts/absent.ts"), "{}", refused.message);

    std::fs::rename(scripts.join("autre.ts"), scripts.join("releve.ts")).unwrap();
    assert_eq!(listed(&state, &id).await["status"], "active");
    crate::agents::agent_roster::remove(&state, "outlook").unwrap();
    let line = listed(&state, &id).await;
    assert!(line["status"] == "invalid" && line["problem"].as_str().unwrap().contains("n’existe plus"), "{line}");
    assert!(pass(&state, &id).await["error"].as_str().unwrap().contains("n’existe plus"));
}

/// Texte au lieu d’un objet, rien, code en panne : le passage échoue et dit pourquoi. Une condition n’est jamais fausse en
/// silence. Un texte JSON, lui, se lit.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_without_a_readable_output_fails_loudly() {
    let (state, _dir) = desk("garde-texte", "olktexte");
    for (name, code, expected) in [
        ("texte", "return 'trois mails';", "pas un objet JSON"),
        ("rien", "await null;", "n’a rien rendu"),
        ("panne", "throw new Error('boîte fermée');", "boîte fermée"),
        ("syntaxe", "return (;", "ne se compile pas"),
    ] {
        keep(&state, "garde-texte", name, code).await;
        let file = format!("scripts/{name}.ts");
        let id = automate(&state, "garde-texte", name, json!({ "kind": "steps", "steps": [
            { "function": file },
            { "function": file, "when": "$prev.total > 0" }
        ] }))
        .await;
        let failed = pass(&state, &id).await;
        assert!(failed["ok"] == false && failed["error"].as_str().unwrap().contains(expected), "{name} : {failed}");
    }
    keep(&state, "garde-texte", "json", "return '{\"total\": 4}\\n';").await;
    let id = automate(&state, "garde-texte", "json", json!({ "kind": "steps", "steps": [{ "function": "scripts/json.ts", "stopIf": "$prev.total > 3" }] })).await;
    assert_eq!(pass(&state, &id).await["output"]["total"], 4);
}

/// Un script qui ne finit pas s’arrête à la durée maximale, et le passage le dit.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_that_never_ends_stops_at_the_deadline() {
    let (state, _dir) = desk("garde-lent", "olklent");
    keep(&state, "garde-lent", "lent", "await new Promise((done) => setTimeout(done, 120000));").await;
    let id = automate(&state, "garde-lent", "Lent", json!({ "kind": "script", "function": "scripts/lent.ts" })).await;
    crate::skills::code_mode::TEST_SHORT.lock().unwrap().push("automatisation:lent".into());
    let failed = pass(&state, &id).await;
    assert!(failed["ok"] == false && failed["error"].as_str().unwrap().contains("Durée maximale dépassée"), "{failed}");
}

/// Dans un passage, sans session ouverte, le script lance la commande d’un skill coché, et rien d’autre. Un skill fait de
/// scripts, sans commande installée, marche aussi (macOS et Windows).
#[tokio::test(flavor = "multi_thread")]
async fn a_passage_runs_the_skills_of_the_agent_and_no_other() {
    let (state, _dir) = desk("garde-skill", "olkskill");
    let scripts = state.space().unwrap().root.join("skills/olkskill/scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("liregarde.py"), "import json, sys\nprint(json.dumps({'total': len(sys.argv) - 1, 'mot': sys.argv[1]}, ensure_ascii=False))\n").unwrap();
    keep(&state, "garde-skill", "mails", "const vu = await api.skills.liregarde(['déjà vu', '2']);\nif (vu.code !== 0) throw new Error(vu.stderr);\nreturn vu.json;").await;
    let id = automate(&state, "garde-skill", "Mails", json!({ "kind": "script", "function": "scripts/mails.ts" })).await;
    let done = pass(&state, &id).await;
    assert_eq!(done["output"], json!({ "total": 2, "mot": "déjà vu" }), "{done}");

    // Un skill non coché, ou retiré de la fiche ensuite : refusé.
    let other = state.space().unwrap().root.join("skills/atlsgarde");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("SKILL.md"), "---\nname: atlsgarde\ndescription: Tickets.\n---\n").unwrap();
    keep(&state, "garde-skill", "tickets", "return await api.skills.atlsgarde(['get']);").await;
    let id = automate(&state, "garde-skill", "Tickets", json!({ "kind": "script", "function": "scripts/tickets.ts" })).await;
    let refused = pass(&state, &id).await;
    assert!(refused["ok"] == false && refused["error"].as_str().unwrap().contains("introuvable"), "{refused}");
}

/// Les modules sont ouverts à tout agent, quelle que soit sa fiche (AP-101), en conversation comme en passage. Un module
/// secret reste fermé à un modèle public.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_reaches_every_module_but_a_secret_one() {
    use crate::space::{Effect, FunctionDecl, ModuleManifest};
    let (state, _dir) = desk("garde-module", "olkmodule");
    let space = state.space().unwrap();
    let mut manifest = ModuleManifest { id: "notes".into(), name: "Notes".into(), ..Default::default() };
    for (id, effect) in [("lire", Effect::Read), ("ecrire", Effect::Write)] {
        manifest.functions.push(FunctionDecl { id: id.into(), runtime: crate::functions::scripts::Runtime::Python, effect: Some(effect), ..Default::default() });
    }
    manifest.functions[0].state = Some("total".into());
    manifest.states.push(crate::space::StateDecl { id: "total".into(), schema: json!({ "type": "object" }), ..Default::default() });
    space.write_module(&manifest).unwrap();
    std::fs::create_dir_all(space.module_dir("notes").join("functions")).unwrap();
    for id in ["lire", "ecrire"] {
        std::fs::write(space.function_file("notes", id), "print('{\"total\": 3}')\n").unwrap();
    }
    keep(&state, "garde-module", "notes", "await api.notes.ecrire({});\nreturn await api.notes.lire({});").await;
    let id = automate(&state, "garde-module", "Notes", json!({ "kind": "script", "function": "scripts/notes.ts" })).await;
    let run = json!({ "argv": ["run", "-"], "stdin": "return await api.notes.lire({});" });
    let done = pass(&state, &id).await;
    assert_eq!(done["output"]["total"], 3, "{done}");
    assert_eq!(crate::entry::agent_cli::handle(&state, "garde-module", &run).await.unwrap()["result"]["total"], 3);

    // Un passage lit aussi un état partagé, comme le fil de l’agent : l’appel d’avant l’a rempli.
    keep(&state, "garde-module", "etat", "return { vu: await api.states.get('notes/total') };").await;
    let read = automate(&state, "garde-module", "État", json!({ "kind": "script", "function": "scripts/etat.ts" })).await;
    let done = pass(&state, &read).await;
    assert!(done["ok"] == true && done["output"]["vu"].to_string().contains('3'), "{done}");

    crate::kernel::app_db::set_setting(&state.app_db.lock().unwrap(), "ai.secret.module.notes", &json!(true)).unwrap();
    assert!(pass(&state, &id).await["error"].as_str().unwrap().contains("secret"));
}

/// Le cas d’Alexandre (AP-99) : un skill `outlook` qui dit seulement `python -m olk`, un paquet à imports relatifs, rien
/// d’installé, un chemin avec espace. Seul le skill est coché.
fn outlook(conversation: &str, inside: &str, more: &[(&str, &str)]) -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&dir.path().join("mon espace"), Some("Essai")).unwrap();
    let skill = space.root.join("skills/outlook");
    state.set_space(Some(space));
    let package = skill.join(inside).join("olk");
    std::fs::create_dir_all(&package).unwrap();
    for (name, text) in [
        ("__init__.py", ""),
        ("boite.py", "MAILS = 5\n"),
        ("cli.py", "import json, os, sys\nfrom .boite import MAILS\n\ndef main():\n    if sys.argv[1:2] == ['panne']:\n        sys.exit('boîte fermée')\n    print(json.dumps({'total': MAILS, 'mots': sys.argv[1:], 'depuis': os.path.basename(os.getcwd()), 'python': sys.prefix}, ensure_ascii=False))\n\nif __name__ == '__main__':\n    main()\n"),
        ("__main__.py", "from .cli import main\nmain()\n"),
    ] {
        std::fs::write(package.join(name), text).unwrap();
    }
    std::fs::write(skill.join("SKILL.md"), "---\nname: outlook\ndescription: Mails.\n---\nDepuis ce dossier : `python -m olk releve --max 5`.\n").unwrap();
    for (name, text) in more {
        std::fs::write(skill.join(name), text).unwrap();
    }
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "outlook", "name": "Outlook", "mission": "Lit les mails.", "skills": ["outlook"], "capabilities": ["automations"] })).unwrap();
    crate::agents::agent_roster::bind(&state, conversation, "outlook").unwrap();
    crate::skills::code_mode::testing::host(&state);
    (state, dir)
}

/// Mode de tout agent, comme le réglage de la coquille l’écrit.
fn mode(state: &AppState, autonomy: &str) {
    crate::kernel::app_db::set_setting(&state.app_db.lock().unwrap(), "agents.defaults", &json!({ "autonomy": autonomy })).unwrap();
}

const OLK: &str = "const vu = await api.CALL;\nif (vu.code !== 0) throw new Error(vu.stderr);\nreturn vu.json;";

/// Chaque façon d’écrire la commande marche, dans chaque mode, jusqu’à l’automatisation active et son passage planifié.
#[tokio::test(flavor = "multi_thread")]
async fn the_module_of_a_skill_runs_from_a_script_and_an_automation() {
    let (state, _dir) = outlook("garde-olk", ".", &[]);
    let home = state.space().unwrap().root.join("skills/outlook").to_string_lossy().replace('\\', "/");
    let calls = [
        "skills.outlook(['déjà vu', '--max', '5'])".to_string(),
        "skills.olk(['déjà vu', '--max', '5'])".into(),
        "skills.cli(['déjà vu', '--max', '5'])".into(),
        "run('python', ['-m', 'olk', 'déjà vu', '--max', '5'])".into(),
        format!("run('python', ['-X', 'utf8', '-m', 'olk', 'déjà vu', '--max', '5'], {{ cwd: '{home}' }})"),
        "run('olk', ['déjà vu', '--max', '5'])".into(),
    ];
    for autonomy in ["auto", "ask"] {
        mode(&state, autonomy);
        for (index, call) in calls.iter().enumerate() {
            keep(&state, "garde-olk", "olk", &OLK.replace("CALL", call)).await;
            let id = automate(&state, "garde-olk", &format!("Olk {autonomy} {index}"), json!({ "kind": "steps", "steps": [
                { "function": "scripts/olk.ts" },
                { "function": "scripts/olk.ts", "when": "$prev.total > 0" }
            ] })).await;
            let done = pass(&state, &id).await;
            assert!(done["output"]["total"] == 5 && done["output"]["mots"] == json!(["déjà vu", "--max", "5"]), "{autonomy}, {call} : {done}");
            assert_eq!(done["output"]["depuis"], "outlook", "{autonomy}, {call}");
        }
    }
}

/// `src/`, `[project.scripts]` sans installation, uv absent ou présent mais non demandé, environnement du skill.
#[tokio::test(flavor = "multi_thread")]
async fn the_other_layouts_of_a_python_skill_run() {
    let project = "[project]\nname = 'olk'\nversion = '1'\n[project.scripts]\nreleve-olk = \"olk.cli:main\"\n";
    let (state, _dir) = outlook("garde-src", "src", &[("pyproject.toml", project)]);
    mode(&state, "ask");
    for call in ["skills.outlook(['x'])", "skills['releve-olk'](['x'])", "run('python', ['-m', 'olk', 'x'])"] {
        keep(&state, "garde-src", "olk", &OLK.replace("CALL", call)).await;
        let id = automate(&state, "garde-src", call, json!({ "kind": "script", "function": "scripts/olk.ts" })).await;
        let done = pass(&state, &id).await;
        assert!(done["output"]["mots"] == json!(["x"]) && done["output"]["depuis"] == "src", "{call} : {done}");
    }
    // Le `.venv` du skill passe devant le Python du poste.
    let skill = state.space().unwrap().root.join("skills/outlook");
    let (python, before) = crate::skills::skill_python::host("python").unwrap();
    let made = std::process::Command::new(python).args(before).args(["-m", "venv", "--without-pip"]).arg(skill.join(".venv")).status().unwrap();
    assert!(made.success());
    keep(&state, "garde-src", "olk", &OLK.replace("CALL", "skills.olk(['x'])")).await;
    let id = automate(&state, "garde-src", "venv", json!({ "kind": "script", "function": "scripts/olk.ts" })).await;
    let done = pass(&state, &id).await;
    assert!(done["output"]["python"].as_str().unwrap().contains(".venv"), "{done}");
}

/// Une erreur du programme reste la sienne ; un nom inconnu donne la ligne à écrire, sans parler de droits.
#[tokio::test(flavor = "multi_thread")]
async fn errors_say_what_failed() {
    let (state, _dir) = outlook("garde-erreur", ".", &[]);
    for autonomy in ["auto", "ask"] {
        mode(&state, autonomy);
        for (call, expected) in [("skills.olk(['panne'])", "boîte fermée"), ("skills.courrier(['x'])", "api.skills.olk("), ("run('courrier', ['x'])", "api.skills.olk(")] {
            keep(&state, "garde-erreur", "olk", &OLK.replace("CALL", call)).await;
            let id = automate(&state, "garde-erreur", &format!("{autonomy} {call}"), json!({ "kind": "script", "function": "scripts/olk.ts" })).await;
            let failed = pass(&state, &id).await;
            let error = failed["error"].as_str().unwrap();
            assert!(error.contains(expected) && !error.contains("permis"), "{autonomy}, {call} : {failed}");
        }
    }
}

/// « Ne jamais demander » : une commande hors des skills passe aussi, avec son dossier. Le fil de l’agent suffit à donner ce
/// mode au passage ; dans un mode limité, elle ne sort pas du bac à sable.
#[tokio::test(flavor = "multi_thread")]
async fn the_free_mode_opens_any_command_to_a_passage() {
    let (state, dir) = outlook("garde-libre", ".", &[]);
    mode(&state, "ask");
    let cwd = dir.path().join("mon espace").to_string_lossy().replace('\\', "/");
    let call = format!("run('node', ['-p', 'JSON.stringify(process.cwd().endsWith(\"mon espace\"))'], {{ cwd: '{cwd}' }})");
    keep(&state, "garde-libre", "node", &format!("const vu = await api.{call};\nreturn {{ vu: vu.json }};")).await;
    let id = automate(&state, "garde-libre", "Node", json!({ "kind": "script", "function": "scripts/node.ts" })).await;
    let refused = pass(&state, &id).await;
    assert!(refused["error"].as_str().unwrap().contains("bac à sable"), "{refused}");
    let data = json!({ "id": "fil-outlook", "title": "Outlook", "agent": "outlook", "thread": true, "autonomy": "auto" });
    state.app_db.lock().unwrap().execute(
        "INSERT INTO conversations (id, space, data, updated_at) VALUES ('fil-outlook', ?1, ?2, '2026')",
        [state.space().unwrap().root.to_string_lossy().to_string(), data.to_string()],
    ).unwrap();
    let done = pass(&state, &id).await;
    assert_eq!(done["output"]["vu"], true, "{done}");
}

/// L’automatisation part à l’heure prévue, sans personne.
#[tokio::test(flavor = "multi_thread")]
async fn a_planned_passage_runs_the_skill() {
    let (state, _dir) = outlook("garde-heure", ".", &[]);
    keep(&state, "garde-heure", "olk", &OLK.replace("CALL", "skills.olk(['releve'])")).await;
    let args = json!({ "name": "Mails", "trigger": { "kind": "cron", "cron": "*/5 * * * *" }, "action": { "kind": "script", "function": "scripts/olk.ts" } });
    let made = crate::entry::agent_tools::run_tool(&state, "garde-heure", "create_automation", &args).await.unwrap();
    assert_eq!(made["status"], "active", "{made}");
    assert_eq!(crate::automations::testing_tick(&state, "2026-12-23 10:05"), vec![made["id"].as_str().unwrap().to_string()]);
    for _ in 0..200 {
        let line = listed(&state, &json!({ "id": made["id"] })).await;
        if line["lastStatus"] == "ok" {
            return assert_eq!(line["lastTrigger"], "planning", "{line}");
        }
        assert!(line["lastStatus"] != "error", "{line}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("aucun passage");
}

/// Le contournement donné pour la version d’avant : un `.cmd` qui porte le nom du skill, dossier avec espace.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_command_file_named_after_the_skill_runs() {
    let (state, dir) = outlook("garde-cmd", ".", &[]);
    mode(&state, "auto");
    let home = state.space().unwrap().root.join("skills/outlook");
    let file = dir.path().join("outlook.cmd");
    std::fs::write(&file, format!("@echo off\r\ncd /d \"{}\"\r\npython -m olk %*\r\n", home.display())).unwrap();
    keep(&state, "garde-cmd", "olk", &OLK.replace("CALL", &format!("run('{}', ['deux mots', '--max', '5'])", file.to_string_lossy().replace('\\', "/")))).await;
    let id = automate(&state, "garde-cmd", "Cmd", json!({ "kind": "script", "function": "scripts/olk.ts" })).await;
    let done = pass(&state, &id).await;
    assert_eq!(done["output"]["mots"], json!(["deux mots", "--max", "5"]), "{done}");
}

/// A-36 : un script gardé qui rend `launch` lance l’agent dans son automatisation. À l’essai, rien ne part et
/// `alfred run` le dit.
#[tokio::test(flavor = "multi_thread")]
async fn a_kept_script_launches_an_agent_only_in_an_automation() {
    let (state, _dir) = desk("garde-lancement", "olklancement");
    let mut events = state.events.subscribe();
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    tokio::spawn({
        let (state, asked) = (state.clone(), asked.clone());
        async move {
            while let Ok(event) = events.recv().await {
                if event.name != "automation:agent" {
                    continue;
                }
                asked.lock().unwrap().push(event.payload.clone());
                let id = event.payload["requestId"].as_str().unwrap().to_string();
                let _ = state.resolve_ui(&id, Ok(json!({ "status": "done", "text": "Fait." })));
            }
        }
    });
    keep(&state, "garde-lancement", "veille", "return { why: \"Un cas.\", launch: { instruction: \"Trie.\", context: { ids: [1, 2] } } };").await;

    let argv = json!({ "argv": ["run", "scripts/veille.ts"] });
    let tried = crate::entry::agent_cli::handle(&state, "garde-lancement", &argv).await.unwrap();
    assert_eq!(tried["result"]["why"], "Un cas.", "{tried}");
    assert_eq!(tried["hint"], "Essai : l’agent part seulement dans une automatisation.", "{tried}");
    assert!(asked.lock().unwrap().is_empty());

    let id = automate(&state, "garde-lancement", "Veille", json!({ "kind": "script", "function": "scripts/veille.ts" })).await;
    let done = pass(&state, &id).await;
    assert_eq!(done["ok"], true, "{done}");
    let requests = asked.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["context"], json!({ "ids": [1, 2] }));
}
