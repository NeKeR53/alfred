//! Un script montre un contenu à l’utilisateur (AP-113, `docs/agents-et-pastille.md`) : dans un fil, chez un délégué, dans
//! un passage d’automatisation, par `api.alfred` comme par `api.run("alfred", …)`. Le cadre invisible est joué par le test.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::accounts::clients::testing::test_state;
use crate::pill::questions::Question;
use crate::kernel::state::AppState;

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
    crate::agents::agent_roster::save_by_user(&state, &sheet).unwrap();
    crate::agents::agent_roster::bind(&state, conversation, "outlook").unwrap();
    crate::skills::code_mode::testing::host(&state);
    (state, dir)
}

fn mails(state: &AppState, mails: Value) {
    std::fs::write(state.space().unwrap().root.join("skills/outlook/scripts/mails.json"), mails.to_string()).unwrap();
}

async fn keep(state: &Arc<AppState>, conversation: &str, name: &str, code: &str) {
    crate::entry::agent_tools::run_tool(state, conversation, "notebook_write", &json!({ "path": format!("scripts/{name}.ts"), "text": code })).await.unwrap();
}

async fn run(state: &Arc<AppState>, conversation: &str, name: &str, input: Value) -> Value {
    let argv = json!(["run", format!("scripts/{name}.ts"), "--input", input.to_string()]);
    let ran = crate::entry::agent_cli::handle(state, conversation, &json!({ "argv": argv })).await;
    ran.unwrap_or_else(|error| panic!("{conversation}, {name} : {} {:?}", error.message, error.detail))["result"].clone()
}

/// Pose le script gardé en automatisation, comme l’agent, et rend de quoi le lancer.
async fn automate(state: &Arc<AppState>, conversation: &str, name: &str, script: &str, input: Value) -> Value {
    let action = json!({ "kind": "script", "function": format!("scripts/{script}.ts"), "input": input });
    let args = json!({ "name": name, "trigger": { "kind": "webhook" }, "action": action });
    let made = crate::entry::agent_tools::run_tool(state, conversation, "create_automation", &args).await.unwrap_or_else(|error| panic!("{name} : {}", error.message));
    json!({ "id": made["id"] })
}

async fn pass(state: &Arc<AppState>, id: &Value) -> Value {
    crate::automations::handle(state, "automations.runNow", id).await.unwrap().unwrap()
}

/// Le contenu que la notification de `answer` annonce : rien n’est ouvert, rien n’attend dans la file.
fn announced(answer: &Value) -> Question {
    assert_eq!((&answer["shown"], &answer["opened"]), (&json!(true), &json!(false)), "{answer}");
    let id = answer["asked"].as_str().unwrap_or_else(|| panic!("rien de montré : {answer}"));
    assert!(crate::pill::queued(id).is_none(), "{answer}");
    crate::pill::announced_content(id).unwrap()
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
    crate::agents::agent_roster::bind_delegate(&state, "montre-delegue", "outlook").unwrap();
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
        // Trois gestes, cinq contenus, tous derrière « Ouvrir ». Réunis en une annonce, sauf si la pastille groupe déjà
        // la première avec celles d’un autre travail (`pill/news.rs` essaie les deux).
        let mut told = ["un", "lance", "plusieurs"].map(|way| announced(&shown[way])).to_vec();
        told.dedup_by(|next, known| next.id == known.id);
        let bodies: Vec<&str> = told.iter().flat_map(|question| (0..question.items.len()).map(|rank| body(question, rank))).collect();
        assert_eq!(bodies, [BODY, BODY, BODY, BODY, "Le dernier"], "{place}");
        assert!(told.iter().all(|question| question.agent == "Outlook"), "{place}");
        assert!(shown["un"]["next"].as_str().unwrap().contains("Rien à attendre"), "{place} : {shown}");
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
    for (known, expected, told) in [(vec!["a", "b"], 2, vec!["Devis a", "Devis b"]), (vec!["a", "b"], 0, vec!["Devis a", "Devis b"]), (vec!["a", "b", "c"], 1, vec!["Devis c"])] {
        mails(&state, known.iter().map(|id| mail(id)).collect());
        let done = pass(&state, &id).await;
        assert_eq!((&done["ok"], &done["output"]["montres"]), (&json!(true), &json!(expected)), "{done}");
        // Chaque passage annonce ses nouveaux mails, ensemble, même si l’annonce d’avant attend encore ; sans rien de neuf,
        // aucune annonce de plus.
        let shown = crate::pill::announced_as("Nouveaux mails de Paul du guide").expect("une notification");
        assert_eq!(shown.items.iter().map(|item| item.title.as_str()).collect::<Vec<_>>(), told);
        assert_eq!(body(&shown, told.len() - 1), BODY);
    }
    // Service en panne : le passage échoue avec sa cause, au lieu de se taire.
    std::fs::remove_file(state.space().unwrap().root.join("skills/outlook/scripts/mails.json")).unwrap();
    let failed = pass(&state, &id).await;
    assert!(failed["ok"] == false && failed["error"].as_str().unwrap().contains("boîte fermée"), "{failed}");
}

/// L’exemple complet de la marche (A-36), copié mot pour mot à l’agent près : rien de neuf, aucun agent ; sinon l’agent
/// reçoit les mails ; ce qu’il marque ne revient pas, ce qu’il n’a pas marqué revient.
#[tokio::test(flavor = "multi_thread")]
async fn the_mail_relay_of_the_guide_never_takes_a_mail_twice() {
    let (state, _dir) = desk("releve-guide");
    let guide = include_str!("../../../docs/espace/marches/automatiser.md").replace("\r\n", "\n");
    let code = guide.split("```js\n").nth(1).and_then(|rest| rest.split("```").next()).expect("l’exemple des mails");
    keep(&state, "releve-guide", "nouveaux-mails", &code.replace("agent: \"mails\"", "agent: \"outlook\"")).await;
    let id = automate(&state, "releve-guide", "Brouillons", "nouveaux-mails", json!({})).await;

    // Le faux agent : il marque les mails de `handled`, puis finit comme dit `status`.
    let plan = Arc::new(std::sync::Mutex::new((Vec::<&str>::new(), "done")));
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Vec<String>>::new()));
    let mut events = state.events.subscribe();
    tokio::spawn({
        let (state, plan, asked) = (state.clone(), plan.clone(), asked.clone());
        async move {
            while let Ok(event) = events.recv().await {
                if event.name != "automation:agent" {
                    continue;
                }
                let given = event.payload["context"]["mails"].as_array().unwrap();
                asked.lock().unwrap().push(given.iter().map(|mail| mail["id"].as_str().unwrap().to_string()).collect());
                let (handled, status) = plan.lock().unwrap().clone();
                let conversation = event.payload["conversation"].as_str().unwrap();
                // Comme la coquille : la conversation du passage est celle de l’agent demandé.
                crate::agents::agent_roster::bind(&state, conversation, event.payload["agent"].as_str().unwrap()).unwrap();
                for mail in handled {
                    let note = json!({ "path": "mails-traites.md", "text": mail, "append": true });
                    crate::entry::agent_tools::run_tool(&state, conversation, "notebook_write", &note).await.unwrap();
                }
                let request = event.payload["requestId"].as_str().unwrap();
                let _ = state.resolve_ui(request, Ok(json!({ "status": status, "text": "Fait." })));
            }
        }
    });
    let mail = |id: &str| json!({ "id": id, "subject": "Devis", "from": "Paul", "date": "hier", "body": "Bonjour" });
    mails(&state, json!([mail("a"), mail("b")]));
    for (handled, status, ok) in [(vec![], "timeout", false), (vec!["a"], "done", true), (vec!["b"], "done", true), (vec![], "done", true)] {
        *plan.lock().unwrap() = (handled, status);
        let done = pass(&state, &id).await;
        assert_eq!(done["ok"], ok, "{done}");
    }
    assert_eq!(*asked.lock().unwrap(), [vec!["a", "b"], vec!["a", "b"], vec!["b"]], "puis plus aucun agent");
}

/// Un contenu ne s’ouvre jamais seul (AP-125) : ni pour la demande de l’instant, ni en arrière-plan, ni avec `openNow`. Il
/// s’annonce, entier, et l’agent n’a pas d’erreur.
#[tokio::test(flavor = "multi_thread")]
async fn a_content_never_opens_alone() {
    let (state, _dir) = desk("montre-origine");
    super::delegation::test_entrust(&state, "montre-origine", "montre-origine-delegue");
    crate::agents::agent_roster::bind_delegate(&state, "montre-origine-delegue", "outlook").unwrap();
    keep(&state, "montre-origine", "ouvre", "return await api.alfred.ask_user({ question: 'Mail ouvert', show: 'Bonjour', openNow: true });").await;
    // L’agent de la conversation, celui qui répond à la pastille, puis un délégué.
    for conversation in ["montre-origine", "montre-origine-delegue"] {
        for open_now in [true, false] {
            let show = json!({ "question": "Mail de Paul", "show": BODY, "openNow": open_now });
            let told = crate::entry::agent_tools::run_tool(&state, conversation, "ask_user", &show).await.unwrap();
            assert_eq!((&told["announced"], told["next"].as_str().unwrap().starts_with("Annoncé")), (&json!(true), true), "{told}");
            assert_eq!(body(&announced(&told), 0), BODY);
        }
    }
    // Un passage d’automatisation.
    let id = automate(&state, "montre-origine", "Ouvre", "ouvre", json!({})).await;
    announced(&pass(&state, &id).await["output"]);
    // Un brouillon à valider garde sa carte.
    let told = crate::entry::agent_tools::run_tool(&state, "montre-origine", "ask_user", &json!({ "question": "Je l’envoie ?", "show": { "label": "Réponse", "body": "D’accord.", "action": { "label": "Envoyer", "irreversible": true } } })).await.unwrap();
    assert_eq!((told["opened"].as_bool(), crate::pill::queued(told["asked"].as_str().unwrap()).is_some()), (None, true), "{told}");
}

/// Un script qui se relance garde l’échéance du premier : il s’arrête, et le dit.
#[tokio::test(flavor = "multi_thread")]
async fn a_script_that_launches_itself_stops_at_the_first_deadline() {
    let (state, _dir) = desk("montre-boucle");
    keep(&state, "montre-boucle", "boucle", "return await api.alfred.run(['scripts/boucle.ts']);").await;
    let id = automate(&state, "montre-boucle", "Montre boucle", "boucle", json!({})).await;
    crate::skills::code_mode::TEST_SHORT.lock().unwrap().push(format!("automatisation:{}", id["id"].as_str().unwrap()));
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
    // Une annonce par travail (AP-116) : le second contenu est derrière le même « Ouvrir », ou derrière le sien si la
    // première nouvelle a quitté la pastille entre-temps (elle est commune à tous les essais).
    assert!(content("Mail joint").is_some(), "{told:?}");
    // La même ligne de la cloche, avec son nouveau titre : un seul contenu.
    let ids: std::collections::BTreeSet<&str> = told.iter().filter_map(|line| line["content"].as_str()).collect();
    let opened: Vec<Question> = ids.into_iter().map(|id| crate::pill::announced_content(id).unwrap()).collect();
    let bodies: Vec<&str> = opened.iter().flat_map(|known| (0..known.items.len()).map(|item| body(known, item))).collect();
    assert_eq!(bodies, [BODY.trim(), BODY.trim()], "les deux contenus, entiers");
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
        let shown = crate::entry::agent_cli::handle(&state, "montre-fichier", &json!({ "argv": argv, "cwd": folder })).await;
        let shown = shown.unwrap_or_else(|error| panic!("{name} : {}", error.message));
        let whole = announced(&shown);
        assert_eq!(body(&whole, whole.items.len() - 1), BODY, "{name}");
    }
    let argv = json!(["ask_user", "Mail de Paul", "--show", "@absent.txt"]);
    let error = crate::entry::agent_cli::handle(&state, "montre-fichier", &json!({ "argv": argv, "cwd": folder })).await.unwrap_err();
    assert!(error.message.contains("absent.txt"), "{}", error.message);
}
