//! Un script montre un contenu à l’utilisateur (AP-113, `docs/agents-et-pastille.md`) : dans un fil, chez un délégué, dans
//! un passage d’automatisation, par `api.alfred` comme par `api.run("alfred", …)`. Le cadre invisible est joué par le test.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::clients::testing::test_state;
use crate::pill::questions::Question;
use crate::state::AppState;

/// Ce qu’un terminal abîme : chemin Windows, accents, guillemets, retours à la ligne, signes de cmd et de PowerShell.
const BODY: &str = "Bonjour Éloïse,\n\nLe « devis » \"urgent\" est dans C:\\Users\\Éloïse\\Mes documents\\devis n°3.pdf : 100 % & <prêt> $total `ici`.\r\n\r\nPaul";

/// Agent « outlook », son skill (`scripts/outlook.py`, qui rend `mails.json`), et le cadre joué par Node.
fn desk(conversation: &str) -> (Arc<AppState>, tempfile::TempDir) {
    let (state, dir) = test_state();
    let skill = state.space().unwrap().root.join("skills/outlook");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: outlook\ndescription: Mails.\n---\n`outlook list`.\n").unwrap();
    std::fs::write(
        skill.join("scripts/outlook.py"),
        "import json, os, sys\nfile = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'mails.json')\nif not os.path.exists(file):\n    sys.exit('boîte fermée')\nprint(json.dumps(json.load(open(file, encoding='utf-8')), ensure_ascii=False))\n",
    )
    .unwrap();
    let sheet = json!({ "id": "outlook", "name": "Outlook", "mission": "Lit les mails.", "skills": ["outlook"], "capabilities": ["automations"] });
    crate::agent_roster::save_by_user(&state, &sheet).unwrap();
    crate::agent_roster::bind(&state, conversation, "outlook").unwrap();
    crate::code_mode::testing::host(&state);
    (state, dir)
}

fn mails(state: &AppState, mails: Value) {
    std::fs::write(state.space().unwrap().root.join("skills/outlook/scripts/mails.json"), mails.to_string()).unwrap();
}

async fn keep(state: &Arc<AppState>, conversation: &str, name: &str, code: &str) {
    crate::agent_tools::run_tool(state, conversation, "notebook_write", &json!({ "path": format!("scripts/{name}.ts"), "text": code })).await.unwrap();
}

async fn run(state: &Arc<AppState>, conversation: &str, name: &str, input: Value) -> Value {
    let argv = json!(["run", format!("scripts/{name}.ts"), "--input", input.to_string()]);
    let ran = crate::agent_cli::handle(state, conversation, &json!({ "argv": argv })).await;
    ran.unwrap_or_else(|error| panic!("{conversation}, {name} : {} {:?}", error.message, error.detail))["result"].clone()
}

/// Pose le script gardé en automatisation, comme l’agent, et rend de quoi le lancer.
async fn automate(state: &Arc<AppState>, conversation: &str, name: &str, script: &str, input: Value) -> Value {
    let action = json!({ "kind": "script", "function": format!("scripts/{script}.ts"), "input": input });
    let args = json!({ "name": name, "trigger": { "kind": "webhook" }, "action": action });
    let made = crate::agent_tools::run_tool(state, conversation, "create_automation", &args).await.unwrap_or_else(|error| panic!("{name} : {}", error.message));
    json!({ "id": made["id"] })
}

async fn pass(state: &Arc<AppState>, id: &Value) -> Value {
    crate::automations::handle(state, "automations.runNow", id).await.unwrap().unwrap()
}

fn asked(answer: &Value) -> Question {
    crate::pill::queued(answer["asked"].as_str().unwrap_or_else(|| panic!("rien de montré : {answer}"))).unwrap()
}

fn body(question: &Question, rank: usize) -> &str {
    &question.items[rank].show.as_ref().expect("un contenu").body
}

const SHOWS: &str = "
const show = { label: 'Devis', caption: 'Paul, hier', body: input.body };
const un = await api.alfred.ask_user({ question: 'Mail de Paul', show });
const lance = await api.run('alfred', ['ask_user', 'Mail de Paul', '--show', input.body]);
if (lance.code !== 0) throw new Error(lance.stderr);
const plusieurs = await api.alfred.askUser({ question: 'Trois mails', show: [show, { ...show, label: 'Suite' }, 'Le dernier'] });
return { un, lance: lance.json, plusieurs };";

/// Le même script montre les mêmes contenus partout, mot pour mot, et n’attend personne.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_shows_a_content_everywhere_without_waiting() {
    let (state, _dir) = desk("montre-fil");
    super::delegation::test_entrust(&state, "montre-fil", "montre-delegue");
    crate::agent_roster::bind_delegate(&state, "montre-delegue", "outlook").unwrap();
    keep(&state, "montre-fil", "montre", SHOWS).await;
    let id = automate(&state, "montre-fil", "Montre", "montre", json!({ "body": BODY })).await;
    let passed = pass(&state, &id).await;
    assert_eq!(passed["ok"], true, "{passed}");
    let input = json!({ "body": BODY });
    for (place, shown) in [
        ("fil", run(&state, "montre-fil", "montre", input.clone()).await),
        ("délégué", run(&state, "montre-delegue", "montre", input.clone()).await),
        ("passage", passed["output"].clone()),
    ] {
        let (one, by_run, many) = (asked(&shown["un"]), asked(&shown["lance"]), asked(&shown["plusieurs"]));
        assert_eq!((one.question.as_str(), body(&one, 0), one.agent.as_str()), ("Mail de Paul", BODY, "Outlook"), "{place}");
        assert_eq!(body(&by_run, 0), BODY, "{place}, api.run");
        assert_eq!((many.items.len(), body(&many, 1), body(&many, 2)), (3, BODY, "Le dernier"), "{place}");
        assert!(!one.awaits() && !many.awaits(), "{place} : personne n’a à répondre");
        if place == "passage" {
            assert_eq!(shown["un"]["shown"], true, "{shown}");
            assert!(shown["un"]["next"].as_str().unwrap().contains("Rien à attendre"), "{shown}");
        }
    }
}

/// Le script de la marche « automatiser », copié mot pour mot : il montre chaque mail une fois, et dit sa panne.
#[tokio::test(flavor = "multi_thread")]
async fn the_script_of_the_guide_shows_each_mail_once() {
    let (state, _dir) = desk("montre-guide");
    let guide = include_str!("../../../docs/espace/marches/automatiser.md").replace("\r\n", "\n");
    let code = guide.split("```ts\n").nth(1).and_then(|rest| rest.split("```").next()).expect("le script de la marche");
    keep(&state, "montre-guide", "mails-de-paul", code).await;
    let id = automate(&state, "montre-guide", "Mails de Paul", "mails-de-paul", json!({ "de": "Paul du guide" })).await;
    let mail = |id: &str| json!({ "id": id, "subject": format!("Devis {id}"), "from": "Paul", "date": "hier", "body": BODY });
    for (known, expected) in [(vec!["a", "b"], 2), (vec!["a", "b"], 0), (vec!["a", "b", "c"], 1)] {
        mails(&state, known.iter().map(|id| mail(id)).collect());
        let done = pass(&state, &id).await;
        assert_eq!((&done["ok"], &done["output"]["montres"]), (&json!(true), &json!(expected)), "{done}");
        let shown = crate::pill::queued_as("Nouveaux mails de Paul du guide");
        assert_eq!(shown.iter().map(|question| question.items.len()).sum::<usize>(), expected);
        for question in &shown {
            assert_eq!(body(question, 0), BODY);
        }
    }
    // Service en panne : le passage échoue avec sa cause, au lieu de se taire.
    std::fs::remove_file(state.space().unwrap().root.join("skills/outlook/scripts/mails.json")).unwrap();
    let failed = pass(&state, &id).await;
    assert!(failed["ok"] == false && failed["error"].as_str().unwrap().contains("boîte fermée"), "{failed}");
}

/// `openNow` ne couvre ni un appel, ni « Ne pas déranger », ni un plein écran : la carte attend.
#[tokio::test(flavor = "multi_thread")]
async fn a_content_waits_behind_its_card_during_a_call_or_a_full_screen() {
    use crate::pill::stage::pretend_full_screen;
    use crate::voice::elsewhere::tests::{pretend, pretend_call, pretend_quiet, ONE};
    let _one = ONE.lock().await;
    // La réunion qu’un autre essai enregistre occupe aussi l’utilisateur.
    let _recording = crate::meetings::ONE_RECORDING.lock().await;
    let (state, _dir) = desk("montre-appel");
    keep(&state, "montre-appel", "ouvre", "return await api.alfred.ask_user({ question: 'Mail ouvert', show: 'Bonjour', openNow: true });").await;
    let id = automate(&state, "montre-appel", "Ouvre", "ouvre", json!({})).await;
    for busy in ["appel", "silence", "plein écran"] {
        match busy {
            "appel" => pretend_call(),
            "silence" => pretend_quiet(),
            _ => {
                pretend(false, false);
                pretend_full_screen(true);
            }
        }
        let done = pass(&state, &id).await;
        assert_eq!((&done["output"]["shown"], &done["output"]["opened"]), (&json!(true), &json!(false)), "{busy} : {done}");
        asked(&done["output"]);
        assert!(crate::pill::system_is_busy().await, "{busy}");
    }
    pretend_full_screen(false);
    assert!(!crate::pill::system_is_busy().await);
}

/// Un script qui se relance garde l’échéance du premier : il s’arrête, et le dit.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_that_launches_itself_stops_at_the_first_deadline() {
    let (state, _dir) = desk("montre-boucle");
    keep(&state, "montre-boucle", "boucle", "return await api.alfred.run(['scripts/boucle.ts']);").await;
    let id = automate(&state, "montre-boucle", "Montre boucle", "boucle", json!({})).await;
    crate::code_mode::TEST_SHORT.lock().unwrap().push(format!("automatisation:{}", id["id"].as_str().unwrap()));
    let started = std::time::Instant::now();
    let failed = pass(&state, &id).await;
    assert!(failed["ok"] == false && failed["error"].as_str().unwrap().contains("Durée maximale dépassée"), "{failed}");
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
}

/// Une commande inconnue ou mal écrite lève une erreur qui dit le fait ; `api.run` la rend comme un programme.
#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_command_says_what_is_wrong() {
    let (state, _dir) = desk("montre-erreur");
    let code = "
const lance = await api.run('alfred', ['montre-tout']);
let leve = '';
try { await api.alfred.ask_user({}); } catch (error) { leve = error.message; }
return { lance, leve };";
    keep(&state, "montre-erreur", "erreur", code).await;
    let shown = run(&state, "montre-erreur", "erreur", json!({})).await;
    assert_eq!(shown["lance"]["code"], 1, "{shown}");
    assert!(shown["lance"]["stderr"].as_str().unwrap().contains("montre"), "{shown}");
    assert!(shown["leve"].as_str().unwrap().contains("question"), "{shown}");
}

/// Une annonce d’un passage garde son contenu entier, que l’agent l’ait joint ou non.
#[tokio::test(flavor = "multi_thread")]
async fn a_passage_announces_a_content_whole() {
    let (state, _dir) = desk("montre-annonce");
    let mut events = state.events.subscribe();
    let code = "
await api.alfred.notify({ title: 'Mail joint', body: 'Paul attend.', show: { label: 'Devis', body: input.body } });
await api.alfred.notify({ title: 'Mail long', body: input.body });
await api.alfred.notify({ title: 'Relevé fait', body: 'Rien de neuf.' });
return {};";
    keep(&state, "montre-annonce", "annonce", code).await;
    let id = automate(&state, "montre-annonce", "Annonce", "annonce", json!({ "body": BODY })).await;
    let done = pass(&state, &id).await;
    assert_eq!(done["ok"], true, "{done}");
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        if event.name == crate::pill::tell::TOLD_EVENT {
            told.push(event.payload.clone());
        }
    }
    let content = |title: &str| told.iter().find(|line| line["title"] == title).unwrap_or_else(|| panic!("{title} : {told:?}"))["content"].as_str();
    for title in ["Mail joint", "Mail long"] {
        let known = crate::pill::announced_content(content(title).expect("un contenu")).unwrap();
        assert_eq!(body(&known, 0), BODY.trim(), "{title}");
    }
    assert_eq!(content("Relevé fait"), None, "un fait court mène au fil");
}

/// Dans un terminal, `--show @fichier` : UTF-8 avec ou sans marque, UTF-16 de PowerShell 5, JSON, chemin à espaces.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_shown_whatever_its_encoding() {
    let (state, dir) = desk("montre-fichier");
    let folder = dir.path().join("Mes mails é");
    std::fs::create_dir_all(&folder).unwrap();
    let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain(BODY.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    for (name, bytes) in [
        ("simple.txt", BODY.as_bytes().to_vec()),
        ("marque.txt", [&[0xef, 0xbb, 0xbf], BODY.as_bytes()].concat()),
        ("powershell.txt", wide),
        ("objet.json", json!({ "label": "Devis", "body": BODY }).to_string().into_bytes()),
    ] {
        std::fs::write(folder.join(name), bytes).unwrap();
        let argv = json!(["ask_user", "Mail de Paul", "--show", format!("@{name}")]);
        let shown = crate::agent_cli::handle(&state, "montre-fichier", &json!({ "argv": argv, "cwd": folder })).await;
        let shown = shown.unwrap_or_else(|error| panic!("{name} : {}", error.message));
        assert_eq!(body(&asked(&shown), 0), BODY, "{name}");
    }
    let argv = json!(["ask_user", "Mail de Paul", "--show", "@absent.txt"]);
    let error = crate::agent_cli::handle(&state, "montre-fichier", &json!({ "argv": argv, "cwd": folder })).await.unwrap_err();
    assert!(error.message.contains("absent.txt"), "{}", error.message);
}
