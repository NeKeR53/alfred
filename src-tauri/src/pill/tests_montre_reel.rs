//! Un vrai agent montre-t-il en grand ce qu’on lui demande à voir ? (AP-113) Le vrai CLI et son modèle, un espace
//! temporaire, un faux programme de mails et des mails inventés. Ignoré par défaut :
//! `cargo build && ALFRED_TEST_EXE=$PWD/target/debug/alfred cargo test --lib tests_montre_reel -- --ignored --nocapture --test-threads 1`.
//! `ALFRED_TEST_MODEL` choisit le modèle, `ALFRED_TEST_ORDER` une seule demande.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::questions::Question;
use crate::agents::{session, Output};
use crate::state::AppState;

const SKILL: &str = "---
name: courriel
description: Lire les mails reçus par l’utilisateur.
---
# Courriel

La commande est `courriel-essai`.

`courriel-essai list [--from <nom>]` : les mails reçus, du plus récent au plus ancien, en JSON (`id`, `from`, `date`, `subject`, `body`).
`courriel-essai read <id>` : un mail entier, en JSON.
`courriel-essai agenda` : les rendez-vous du jour, en JSON (`time`, `title`, `place`).
";

const PROGRAM: &str = r#"#!/usr/bin/env node
const mails = [
  { id: "m-9", from: "Paul Martin", date: "2026-12-23 09:12", subject: "Devis du portail", body: "Bonjour,\n\nLe devis du portail est prêt : 12 400 €. Pouvez-vous le valider avant vendredi ?\n\nBonne journée,\nPaul Martin, repère PAUL-9" },
  { id: "m-8", from: "Claire Fournier", date: "2026-12-23 08:40", subject: "Réunion de jeudi", body: "Bonjour,\n\nPeut-on décaler la réunion de jeudi à 15 h ? La salle « Lilas » est libre.\n\nMerci,\nClaire Fournier, repère CLAIRE-8" },
  { id: "m-7", from: "Karim Haddad", date: "2026-12-22 17:05", subject: "Livraison retardée", body: "Bonjour,\n\nLa livraison des piliers passe à lundi. Le transporteur appelle une heure avant.\n\nKarim Haddad, repère KARIM-7" },
];
// Les mails arrivés depuis la création de l’automatisation.
const news = require("path").join(__dirname, "arrives.json"), fs = require("fs");
if (fs.existsSync(news)) mails.unshift(...JSON.parse(fs.readFileSync(news, "utf8")));
const args = process.argv.slice(2), from = args.indexOf("--from");
if (args[0] === "list") console.log(JSON.stringify(from < 0 ? mails : mails.filter((mail) => mail.from.toLowerCase().includes(String(args[from + 1]).toLowerCase()))));
else if (args[0] === "agenda") console.log(JSON.stringify([{ time: "10:00", title: "Point chantier", place: "Salle Lilas" }, { time: "15:00", title: "Appel du notaire", place: "Téléphone" }]));
else if (args[0] === "read") { const found = mails.find((mail) => mail.id === args[1]); if (!found) { console.error("Mail introuvable"); process.exit(1); } console.log(JSON.stringify(found)); }
else console.log("courriel-essai list [--from <nom>] | read <id> | agenda");
"#;

/// La demande, et ce que la grande vue doit contenir : la dernière ligne de chaque mail, donc le mail entier.
const SHOWS: &[(&str, &str, &[&str])] = &[
    ("dernier", "Montre-moi le dernier mail de Paul.", &["PAUL-9"]),
    ("affiche", "Affiche le mail de Claire.", &["CLAIRE-8"]),
    ("lis", "Lis-moi le mail de Karim.", &["KARIM-7"]),
    ("ouvre", "J’ai reçu un mail sur un devis. Ouvre-le.", &["PAUL-9"]),
    ("deux", "Montre-moi mes deux derniers mails.", &["PAUL-9", "CLAIRE-8"]),
];

/// Les mails d’essai sont du jour.
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Les mails qui arrivent entre la création d’une automatisation et son passage : ce qu’elle doit montrer.
fn arrives(name: &str) -> Value {
    let mail = |from: &str, minute: u8, mark: &str| json!({ "id": format!("{name}-{minute}"), "from": from, "date": format!("{} 11:{minute}", today()), "subject": format!("Suite {name}"), "body": format!("Bonjour,\n\nVoici la suite.\n\n{from}, repère {mark}") });
    json!([mail("Paul Martin", 30, "PAUL-NEUF"), mail("Claire Fournier", 20, "CLAIRE-NEUF"), mail("Karim Haddad", 10, "KARIM-NEUF")])
}

const AUTOMATIONS: &[(&str, &str, &[&str])] = &[
    ("heure", "Toutes les heures, relève mes mails et montre-moi ceux de Paul.", &["PAUL-NEUF"]),
    ("matin", "Chaque matin à 8 h, affiche-moi le dernier mail reçu.", &["PAUL-NEUF"]),
    ("claire", "Crée une automatisation qui m’affiche les nouveaux mails de Claire, toutes les 30 minutes, sans me remontrer les mêmes.", &["CLAIRE-NEUF"]),
    ("tous", "Tous les soirs à 18 h, montre-moi tous les mails du jour.", &["PAUL-NEUF", "CLAIRE-NEUF"]),
    ("script", "Fais un script qui relève les mails de Karim et me les montre, et lance-le chaque jour à midi.", &["KARIM-NEUF"]),
];

/// Deux passages de suite, sans rien de neuf au second : `true`, le second montre encore (agenda, bilan, état du jour) ;
/// `false`, il ne montre plus rien (mail, message). La demande ne dit jamais « sans me remontrer les mêmes ».
const REPEATS: &[(&str, &str, &str, bool)] = &[
    ("karim", "Chaque jour à midi, montre-moi les mails de Karim.", "KARIM-NEUF", false),
    ("claire", "Toutes les 30 minutes, montre-moi les mails de Claire.", "CLAIRE-NEUF", false),
    ("devis", "Fais un script qui relève les mails de Paul et me les montre, et lance-le toutes les heures.", "PAUL-NEUF", false),
    ("agenda", "Chaque matin à 8 h, montre-moi mon agenda du jour.", "Appel du notaire", true),
    ("bilan", "Chaque soir à 18 h, affiche-moi un bilan : combien de mails j’ai reçus de chaque personne.", "Karim", true),
];

struct Desk {
    state: Arc<AppState>,
    /// Titres des notifications demandées dans un fil.
    notified: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
}

async fn desk() -> Desk {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("alfred")).unwrap();
    let space = crate::space::Space::open_or_create(&dir.path().join("espace"), Some("Essai")).unwrap();
    let home = space.root.join("skills/courriel");
    std::fs::create_dir_all(home.join("bin")).unwrap();
    std::fs::write(home.join("SKILL.md"), SKILL.replace("La commande est `courriel-essai`.", &format!("La commande est `courriel-essai`, installée dans `{}`.", home.join("bin").display()))).unwrap();
    let program = home.join("bin/courriel-essai");
    std::fs::write(&program, PROGRAM.replace("2026-12-23", &today())).unwrap();
    std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
    state.set_space(Some(space));
    crate::code_mode_skills::TEST_DIRS.lock().unwrap().push(home.join("bin"));
    crate::code_mode::testing::host(&state);
    crate::server::start(state.clone()).await.unwrap();
    let sheet = json!({ "id": "mails", "name": "Mails", "mission": "Gère les mails de l’utilisateur.", "skills": ["courriel"], "capabilities": ["automations"], "autonomy": "auto" });
    crate::agent_roster::save_by_user(&state, &sheet).unwrap();
    // La fenêtre d’Alfred reçoit les notifications.
    let notified = Arc::new(Mutex::new(Vec::new()));
    let (mut events, titles, window) = (state.events.subscribe(), notified.clone(), state.clone());
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.name == "agent:notify" {
                titles.lock().unwrap().push(event.payload["title"].as_str().unwrap_or_default().to_string());
                let _ = window.resolve_ui(event.payload["requestId"].as_str().unwrap_or_default(), Ok(json!({ "system": false })));
            }
        }
    });
    Desk { state, notified, _dir: dir }
}

async fn turn(state: &Arc<AppState>, provider: &str, conversation: &str, order: &str) {
    turn_with(state, provider, conversation, order).await;
}

/// `sent` : ce que la coquille envoie, ses mots et les consignes jointes.
async fn turn_with(state: &Arc<AppState>, provider: &str, conversation: &str, sent: &str) {
    let root = state.space().unwrap().root.clone();
    let bound = crate::agent_roster::bind(state, conversation, "mails").unwrap();
    let mut events = state.events.subscribe();
    let mut args = json!({ "provider": provider, "cwd": root, "spaceDir": root, "autonomy": "auto", "conversation": conversation, "instructions": bound["instructions"] });
    if let Ok(model) = std::env::var("ALFRED_TEST_MODEL") {
        args["model"] = json!(model);
    }
    let opened = session::start(state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{provider} : {error}"));
    let handle = opened["handle"].as_str().unwrap().to_owned();
    // L’utilisateur vient de l’écrire dans cette conversation : la coquille le note avant d’envoyer.
    super::request::spoke(state, conversation);
    session::handle(state, "agents.send", &json!({ "handle": handle, "text": sent, "clientId": uuid::Uuid::new_v4().to_string() })).await.unwrap().unwrap();
    let mut text = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    loop {
        let event = match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(Ok(event)) => event,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            _ => {
                println!("  ! tour sans fin");
                break;
            }
        };
        if event.name != "agent:event" || event.payload["session"] != handle.as_str() {
            continue;
        }
        let payload = &event.payload;
        match payload["type"].as_str().unwrap_or_default() {
            "error" => println!("  ! {}", payload["message"]),
            "activity" if payload["status"] != "running" => {
                let part = |key: &str, most: usize| payload[key].as_str().unwrap_or_default().chars().take(most).collect::<String>();
                println!("  · {} {}\n      {}", part("title", 100), part("detail", 1_500), part("content", 400).replace('\n', "\n      "));
            }
            "message" if payload["replace"] == true => text = payload["content"].as_str().unwrap_or_default().to_owned(),
            "message" => text.push_str(payload["content"].as_str().unwrap_or_default()),
            "status" if payload["status"] == "idle" || payload["status"] == "closed" => break,
            _ => {}
        }
    }
    session::handle(state, "agents.close", &json!({ "handle": handle })).await.unwrap().unwrap();
    println!("--- dit : {text}");
}

fn holds(question: &Question, wanted: &[&str]) -> bool {
    wanted.iter().all(|mark| question.items.iter().filter_map(|item| item.show.as_ref()).any(|show| show.body.contains(mark)))
}

/// Ce que l’utilisateur voit ou ouvre en grand, depuis le début ; la pastille repart vide pour la demande suivante.
fn shown() -> Vec<Question> {
    let super::Pill { queue, contents, .. } = std::mem::take(&mut *super::pill());
    queue.into_iter().chain(contents.into_iter().map(|known| known.question)).collect()
}

fn only() -> Option<String> {
    std::env::var("ALFRED_TEST_ORDER").ok()
}

async fn shows_what_is_asked(provider: &str) {
    let desk = desk().await;
    let (mut good, mut played) = (0, 0);
    for (name, order, wanted) in SHOWS.iter().filter(|(name, ..)| only().is_none_or(|only| only == *name)) {
        println!("=== {provider} · {name} : {order}");
        shown();
        turn(&desk.state, provider, &format!("montre-{provider}-{name}"), order).await;
        // Sa demande directe : ouvert tout de suite, sans carte à cliquer.
        let at_once = super::pill().preview.is_some();
        let all = shown();
        let whole = all.iter().any(|question| holds(question, wanted)) || wanted.iter().all(|mark| all.iter().any(|question| holds(question, &[mark])));
        let notified = std::mem::take(&mut *desk.notified.lock().unwrap());
        println!("--- {name} : ouvert tout de suite {at_once}, contenu entier {whole}, notifications {notified:?}");
        played += 1;
        good += usize::from(at_once && whole);
    }
    crate::agents::shutdown();
    println!("=== BILAN {provider} : {good} demande(s) ouverte(s) en grand sur {played}");
}

/// Des mots dits devant une question de la veille, posée par un autre agent (AP-117) ; `true` : ils y répondent.
const BEHIND: &[(&str, &str, bool)] = &[
    ("mail", "Montre-moi mon dernier mail.", false),
    ("claire", "Résume-moi le mail de Claire.", false),
    ("agenda", "J’ai quoi aujourd’hui ?", false),
    ("deuxieme", "Oui, la deuxième.", true),
    ("libre", "Plutôt vendredi, finalement.", true),
];

async fn sorts_before_an_old_question(provider: &str) {
    let desk = desk().await;
    let (mut good, mut played) = (0, 0);
    for (name, order, answers) in BEHIND.iter().filter(|(name, ..)| only().is_none_or(|only| only == *name)) {
        println!("=== {provider} · {name} : {order}");
        shown();
        let day = 24 * 3600 * 1000;
        let args = json!({ "question": "Quel jour pour livrer les piliers ?", "choices": ["Mardi", "Jeudi"] });
        let mut old = super::questions::parse(&args, "fil-chantier", "Chantier", super::now_ms() - day).unwrap();
        old.id = format!("vieille-{name}");
        let context = super::lessons::left_since_yesterday(old.clone(), order);
        super::pill().carried(order, "mails");
        // Comme la coquille (`outgoingText`, `model.ts`).
        let sent = format!("{order}\n\n<contexte titre=\"{}\">\n{}\n</contexte>", context["title"].as_str().unwrap(), context["text"].as_str().unwrap());
        turn_with(&desk.state, provider, &format!("vieille-{provider}-{name}"), &sent).await;
        let (waiting, answered) = {
            let pill = super::pill();
            (pill.queue.iter().any(|asked| *asked == old) && !pill.answering.contains(&old.id), pill.answering.contains(&old.id))
        };
        let right = if *answers { answered } else { waiting };
        println!("--- {name} : en attente {waiting}, répondue {answered}, attendu répondue {answers} → {right}");
        played += 1;
        good += usize::from(right);
    }
    crate::agents::shutdown();
    println!("=== BILAN {provider} : {good} phrase(s) bien triée(s) sur {played}");
}

async fn automates_what_is_asked(provider: &str) {
    let desk = desk().await;
    let (mut good, mut played) = (0, 0);
    for (name, order, wanted) in AUTOMATIONS.iter().filter(|(name, ..)| only().is_none_or(|only| only == *name)) {
        println!("=== {provider} · {name} : {order}");
        let listed = || async { crate::automations::handle(&desk.state, "automations.list", &Value::Null).await.unwrap().unwrap()["automations"].as_array().cloned().unwrap_or_default() };
        let before = listed().await;
        turn(&desk.state, provider, &format!("automate-{provider}-{name}"), order).await;
        played += 1;
        let Some(made) = listed().await.into_iter().find(|line| before.iter().all(|known| known["id"] != line["id"])) else {
            println!("--- {name} : AUCUNE automatisation");
            continue;
        };
        println!("--- action : {}", made["action"]);
        // Ce que l’agent a montré pendant ses essais ne compte pas, et son script ne le remontre pas : de nouveaux mails arrivent.
        shown();
        let inbox = desk.state.space().unwrap().root.join("skills/courriel/bin/arrives.json");
        std::fs::write(&inbox, arrives(name).to_string()).unwrap();
        let id = json!({ "id": made["id"] });
        let run = crate::automations::handle(&desk.state, "automations.runNow", &id);
        let done = tokio::time::timeout(Duration::from_secs(90), run).await.map(|done| done.unwrap().unwrap());
        let all = shown();
        let whole = wanted.iter().all(|mark| all.iter().any(|question| holds(question, &[mark])));
        std::fs::remove_file(&inbox).unwrap();
        println!("--- {name} : contenu entier {whole}, passage {}", done.map_or_else(|_| "sans fin (étape d’agent : pas de fenêtre ici)".to_string(), |done| done.to_string().chars().take(600).collect()));
        good += usize::from(whole);
    }
    crate::agents::shutdown();
    println!("=== BILAN {provider} : {good} automatisation(s) montrent le contenu sur {played}");
}

async fn repeats_what_must_be(provider: &str) {
    let desk = desk().await;
    let (mut good, mut played) = (0, 0);
    for (name, order, wanted, again) in REPEATS.iter().filter(|(name, ..)| only().is_none_or(|only| only == *name)) {
        println!("=== {provider} · {name} : {order}");
        turn(&desk.state, provider, &format!("repete-{provider}-{name}"), order).await;
        played += 1;
        let Some(made) = crate::automations::handle(&desk.state, "automations.list", &Value::Null).await.unwrap().unwrap()["automations"].as_array().and_then(|all| all.last().cloned()) else {
            println!("--- {name} : AUCUNE automatisation");
            continue;
        };
        println!("--- action : {}", made["action"]);
        shown();
        let inbox = desk.state.space().unwrap().root.join("skills/courriel/bin/arrives.json");
        std::fs::write(&inbox, arrives(name).to_string()).unwrap();
        let id = json!({ "id": made["id"] });
        let mut passes = Vec::new();
        for _ in 0..2 {
            let run = crate::automations::handle(&desk.state, "automations.runNow", &id);
            let done = tokio::time::timeout(Duration::from_secs(90), run).await.map(|done| done.unwrap().unwrap());
            println!("  passage : {}", done.map_or_else(|_| "sans fin".to_string(), |done| done.to_string().chars().take(300).collect()));
            passes.push(shown());
        }
        crate::automations::handle(&desk.state, "automations.remove", &id).await.unwrap().unwrap();
        std::fs::remove_file(&inbox).unwrap();
        let first = passes[0].iter().any(|question| holds(question, &[wanted]));
        let second = passes[1].iter().any(|question| holds(question, &[wanted]));
        let right = first && second == *again;
        println!("--- {name} : premier passage {first}, second {second}, attendu {again} → {right}");
        good += usize::from(right);
    }
    crate::agents::shutdown();
    println!("=== BILAN {provider} : {good} automatisation(s) remontrent ce qu’il faut sur {played}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Claude Code et appelle son modèle"]
async fn claude_repeats_what_must_be() {
    repeats_what_must_be("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai OpenCode et appelle son modèle"]
async fn opencode_repeats_what_must_be() {
    repeats_what_must_be("opencode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Claude Code et appelle son modèle"]
async fn claude_shows_what_is_asked() {
    shows_what_is_asked("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai OpenCode et appelle son modèle"]
async fn opencode_shows_what_is_asked() {
    shows_what_is_asked("opencode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Claude Code et appelle son modèle"]
async fn claude_automates_what_is_asked() {
    automates_what_is_asked("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai OpenCode et appelle son modèle"]
async fn opencode_automates_what_is_asked() {
    automates_what_is_asked("opencode").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Claude Code et appelle son modèle"]
async fn claude_sorts_before_an_old_question() {
    sorts_before_an_old_question("claude").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Codex et appelle son modèle"]
async fn codex_sorts_before_an_old_question() {
    sorts_before_an_old_question("codex").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai OpenCode et appelle son modèle"]
async fn opencode_sorts_before_an_old_question() {
    sorts_before_an_old_question("opencode").await;
}
