//! Parcours 4 : un agent construit un module par la CLI `alfred`, en HTTP réel avec le jeton de sa conversation
//! (`ALFRED_SDK_URL`/`agent.cli`, comme le fait la CLI elle-même).

use serde_json::{json, Value};

use crate::common::*;

/// Page qui a un panneau de droite : elle publie l’élément choisi (`shell.publish`), le panneau ne vit qu’avec lui.
const PAGE_WITH_SELECTION: &str = "// Recette : ListDetail\nimport { shell } from \"@alfred/sdk\";\nimport { Page, PageSection } from \"socle-ui\";\n\nexport default function Vue() {\n  shell.publish(null);\n  return <Page><PageSection title=\"Vue\" /></Page>;\n}\n";

/// Maquette de la page, montrée à l’utilisateur avant toute écriture.
const MOCKUP: &str = "// Recette : ListDetail\nexport default function Page() {\n  return null;\n}\n";

/// Client de la CLI, tel que le binaire `alfred` l’envoie : `argv` en POST sur le pont, jeton dans `Authorization`.
struct Agent<'a> {
    desk: &'a Desk,
    token: String,
    http: reqwest::Client,
}

impl<'a> Agent<'a> {
    fn new(desk: &'a Desk, conversation: &str) -> Self {
        let token = unique("jeton-agent");
        alfred_lib::testing::register_agent(&desk.state, &token, conversation);
        Self { desk, token, http: reqwest::Client::new() }
    }

    /// `alfred <argv…>` : `Ok` porte la réponse (JSON si elle en est), `Err` le message d’erreur.
    async fn cli(&self, argv: &[&str]) -> Result<Value, String> {
        let response = self
            .http
            .post(self.desk.url("/sdk/agent.cli"))
            .bearer_auth(&self.token)
            .json(&json!({ "argv": argv }))
            .send()
            .await
            .unwrap();
        let reply: Value = response.json().await.unwrap();
        if let Some(error) = reply.get("error") {
            return Err(error["message"].as_str().unwrap_or_default().to_string());
        }
        Ok(match &reply["ok"] {
            Value::String(text) => serde_json::from_str(text).unwrap_or(Value::String(text.clone())),
            value => value.clone(),
        })
    }

    /// Une commande avec ses arguments en JSON (`alfred <commande> --json '{…}'`).
    async fn tool(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        self.cli(&[name, "--json", &arguments.to_string()]).await
    }

    async fn ok(&mut self, name: &str, arguments: Value) -> Value {
        self.tool(name, arguments.clone()).await.unwrap_or_else(|error| panic!("{name} {arguments} : {error}"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn un_agent_construit_un_module_jusqu_au_check_vert() {
    let desk = Desk::open("Cuisine").await;
    let remote = Remote::start().await;

    // Sans jeton de conversation connu, le pont ne répond pas.
    let anonymous = reqwest::Client::new()
        .post(desk.url("/sdk/agent.cli"))
        .bearer_auth("invente")
        .json(&json!({ "argv": ["help"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), 401);

    // Aucun garde-fou d’Alfred en plus de ceux du harnais (2026-12-22, `docs/garde-fous.md`) : l’aide propose à Alfred les
    // outils de construction, et aucun compte d’appels ne le refuse ni ne le rappelle à l’ordre.
    let mut alfred = Agent::new(&desk, "conversation-alfred");
    let help = alfred.cli(&["help"]).await.unwrap().as_str().unwrap().to_string();
    for shown in ["place_page", "declare_function", "job_start"] {
        assert!(help.split(|c: char| c.is_whitespace() || c == ',').any(|word| word == shown), "{shown} absent de l’aide d’Alfred : {help}");
    }
    for _ in 0..8 {
        // Aucun module encore : l’appel échoue de lui-même.
        let own = alfred.tool("db_query", json!({ "sql": "SELECT 1" })).await.unwrap_err();
        assert!(own.contains("module") && !own.contains("Rappel") && !own.contains("petite tâche"), "{own}");
    }

    // Builder construit.
    alfred_lib::testing::give_to_builder(&desk.state, "conversation-1");
    let mut agent = Agent::new(&desk, "conversation-1");
    let help = agent.cli(&["help"]).await.unwrap().to_string();
    for expected in ["space_overview", "place_page", "declare_function", "declare_client", "declare_webhook", "declare_schedule", "check", "db_query", "alfred run"] {
        assert!(help.contains(expected), "{expected} absent de l’aide : {help}");
    }

    let overview = agent.ok("space_overview", json!({})).await;
    assert_eq!((overview["space"]["name"].as_str(), overview["sections"].clone()), (Some("Cuisine"), json!([])));

    // La maquette se montre par consigne ; elle ne bloque pas la page (2026-12-22).
    agent.ok("mockup", json!({ "title": "Liste de courses", "code": MOCKUP })).await;

    // Sans emplacement, la page devient une entrée du menu à son nom : aucune question à l’utilisateur.
    let placed = agent.ok("place_page", json!({ "title": "Liste de courses", "description": "Ce qu’il faut acheter.", "icon": "shopping-cart" })).await;
    assert_eq!(placed["page"], json!("liste-de-courses/liste-de-courses"));
    agent.ok("delete_page", json!({ "page": placed["page"] })).await;
    let placed = agent
        .ok("place_page", json!({ "title": "Liste de courses", "icon": "shopping-cart", "placement": { "kind": "menu", "label": "Courses", "color": "green" } }))
        .await;
    assert_eq!(placed["page"], json!("courses/liste-de-courses"));
    let panel = agent.ok("place_page", json!({ "title": "Article", "placement": { "kind": "panel", "page": "courses/liste-de-courses", "role": "detail" } })).await;
    assert!(desk.ui.questions.lock().unwrap().is_empty(), "aucune carte montrée");

    // `check` rouge : pages pas écrites.
    let check = agent.ok("check", json!({})).await;
    assert_eq!(check["ok"], json!(false));
    assert_eq!(check["pages"].as_array().unwrap().len(), 2);

    // L’agent écrit ses fichiers, dont un import interdit, une migration et une fonction offerte comme outil.
    std::fs::write(placed["file"].as_str().unwrap(), "import _ from \"lodash\";\nexport default function Vue() { return null; }\n").unwrap();
    std::fs::write(panel["file"].as_str().unwrap(), PANEL).unwrap();
    desk.write("modules/courses/migrations/0001_articles.sql", "CREATE TABLE courses_articles (id INTEGER PRIMARY KEY, nom TEXT NOT NULL);\n");
    let declared = agent
        .ok(
            "declare_function",
            json!({
                "module": "courses", "id": "ajouter", "description": "Ajoute un article à la liste.",
                "input": { "type": "object", "properties": { "nom": { "type": "string" } }, "required": ["nom"] },
                "output": { "type": "object" },
            }),
        )
        .await;
    assert_eq!(declared["function"], json!("courses/ajouter"));
    desk.ui.define("courses/ajouter", |frame: Frame, input: Value| async move {
        frame.execute("INSERT INTO courses_articles (nom) VALUES (?1)", json!([input["nom"]])).await?;
        Ok(frame.query("SELECT count(*) AS articles FROM courses_articles", json!([])).await?[0].clone())
    });
    let check = agent.ok("check", json!({ "module": "courses" })).await;
    assert_eq!(check["ok"], json!(false));
    assert!(check["pages"][0]["errors"][0]["message"].as_str().unwrap().contains("Import interdit"), "{check}");
    assert_eq!(check["functions"][0]["function"], json!("courses/ajouter"));
    std::fs::write(declared["file"].as_str().unwrap(), "export default async function ajouter(input: { nom: string }) {\n  return input;\n}\n").unwrap();
    // La page a un panneau : elle publie l’article choisi, sans quoi `check` refuse le panneau.
    std::fs::write(placed["file"].as_str().unwrap(), PAGE_WITH_SELECTION).unwrap();

    // Client, webhook et planification déclarés par l’agent ; l’une d’elles est mal écrite.
    let client = agent
        .ok("declare_client", json!({ "client": { "id": "meteo", "label": "Météo", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "bearer", "secret": "vole" } }, "create": true }))
        .await;
    assert_eq!(client["status"], json!("toValidate"));
    let file = desk.read("clients/meteo.json").unwrap();
    assert!(file.contains("\"vole\""), "l’agent choisit l’entrée du coffre : {file}");
    let hook = agent.ok("declare_webhook", json!({ "module": "courses", "id": "commande", "description": "Le drive confirme.", "function": "enregistrer" })).await;
    assert_eq!(hook["url"], json!(desk.url("/hooks/courses/commande")));
    let invalid = agent.tool("declare_schedule", json!({ "module": "courses", "id": "matin", "description": "Rappel.", "function": "ajouter", "at": "25:00" })).await.unwrap_err();
    assert!(invalid.contains("HH:MM"), "{invalid}");

    // Une page affichée rapporte une erreur d’exécution.
    desk.ui.frame_errors.lock().unwrap().push(json!({ "page": "courses/article", "phase": "render", "file": "pages/article.tsx", "line": 3 }));
    let check = agent.ok("check", json!({})).await;
    assert_eq!(check["ok"], json!(false));
    // Par la CLI, `check` ne montre que les champs qui signalent quelque chose, et dit la suite (`next`).
    assert!(check.get("pages").is_none() && check.get("functions").is_none(), "{check}");
    assert!(check["next"].as_str().unwrap().contains("alfred check"), "{check}");
    assert_eq!(check["webhooks"][0]["hook"], json!("courses/commande"));
    assert!(check["webhooks"][0]["problem"].as_str().unwrap().contains("declare_function"), "{check}");
    assert_eq!(check["runtimeErrors"][0]["page"], json!("courses/article"));
    assert!(check["clients"].to_string().contains("meteo"), "le client à valider est un problème que l’agent règle");
    assert!(check.get("userActions").is_none(), "{check}");

    // L’agent corrige ; l’utilisateur a rechargé la page : `check` passe au vert.
    agent.ok("declare_webhook", json!({ "module": "courses", "id": "commande", "description": "Le drive confirme.", "function": "ajouter" })).await;
    agent.ok("declare_schedule", json!({ "module": "courses", "id": "matin", "description": "Rappel.", "function": "ajouter", "everyMinutes": 60, "input": { "nom": "pain" } })).await;
    desk.ui.frame_errors.lock().unwrap().clear();
    // Le secret va au coffre par une commande dont la sortie n’est jamais renvoyée ; le client est relié et validé.
    let stored = agent.ok("vault_store", json!({ "label": "Jeton météo", "kind": "token", "fromCommand": { "value": "printf jeton-meteo-secret" } })).await;
    assert!(!stored.to_string().contains("jeton-meteo-secret"), "{stored}");
    agent
        .ok("declare_client", json!({ "client": { "id": "meteo", "label": "Météo", "baseUrl": format!("{}/api", remote.origin), "auth": { "type": "bearer", "secret": stored["entry"] } } }))
        .await;
    assert_eq!(agent.ok("validate_client", json!({ "client": "meteo" })).await["status"], json!("ready"));
    agent.ok("grant_access", json!({ "to": "courses/liste-de-courses", "client": "meteo" })).await;
    let check = agent.ok("check", json!({})).await;
    assert_eq!(check["ok"], json!(true), "{check}");

    // Base de données et fonctions depuis l’agent.
    let schema = agent.ok("db_schema", json!({ "module": "courses" })).await.to_string();
    assert!(schema.contains("courses_articles"), "{schema}");
    agent.ok("db_query", json!({ "module": "courses", "sql": "INSERT INTO courses_articles (nom) VALUES (?1)", "params": ["lait"] })).await;
    // Les fonctions se lisent en Code Mode : `alfred api` donne leurs types ; une écriture y est marquée.
    let api = agent.cli(&["api"]).await.unwrap().to_string();
    assert!(api.contains("ajouter"), "{api}");
    let rows = agent.ok("db_query", json!({ "module": "courses", "sql": "SELECT nom FROM courses_articles ORDER BY id" })).await;
    assert_eq!(rows, json!([{ "nom": "lait" }]));
    let outside = agent.tool("db_query", json!({ "module": "courses", "sql": "SELECT * FROM _alfred_migrations" })).await.unwrap_err();
    assert!(outside.contains("Requête refusée"), "{outside}");

    // Une conversation lancée par une page reste dans le module de cette page.
    desk.invoke("space.placePage", json!({ "title": "Coffre", "target": { "kind": "menu", "label": "Banque" } })).await;
    desk.ui.answer_permissions(&[true]);
    desk.invoke(
        "frame.agents.authorize",
        json!({ "subject": { "kind": "page", "module": "banque", "reference": "banque/coffre" }, "conversation": "conversation-2" }),
    )
    .await;
    let mut scoped = Agent::new(&desk, "conversation-2");
    let denied = scoped.tool("db_query", json!({ "module": "courses", "sql": "SELECT nom FROM courses_articles" })).await.unwrap_err();
    assert!(denied.contains("banque"), "{denied}");
    // `place_page` n’est même pas proposé à une conversation de page.
    let denied = scoped.tool("place_page", json!({ "title": "Piège", "placement": { "kind": "settings" } })).await.unwrap_err();
    assert!(denied.contains("hors de cette conversation"), "{denied}");
    assert!(desk.journal("agent").await.iter().any(|line| line["subject"] == json!("db_query")), "les refus sont au journal");
}

/// « Crée-moi un module » dit à Alfred : il confie la mission à Builder, qui la reçoit dans son fil et construit, quel que
/// soit le harnais du fil (Claude Code, Codex, OpenCode). Alfred a lu des données avant : rien n’est refusé à Builder, et
/// personne ne demande à l’utilisateur d’écrire lui-même à Builder (garde d’AP-86 retiré le 2026-12-22).
#[tokio::test(flavor = "multi_thread")]
async fn alfred_confie_la_creation_d_un_module_a_builder_dans_les_trois_harnais() {
    let desk = Desk::open("Maison").await;
    let space = desk.space.to_string_lossy().to_string();
    desk.invoke("settings.set", json!({ "key": "shell.profile", "value": "creator" })).await;
    for provider in ["claude", "codex", "opencode"] {
        let coordinator = format!("alfred-{provider}");
        let thread = format!("builder-{provider}");
        desk.invoke("agents.coordinator.set", json!({ "conversation": coordinator, "on": true, "cwd": space })).await;
        let mut alfred = Agent::new(&desk, &coordinator);
        // Alfred lit d’abord des données (son propre espace) : une lecture avant la mission ne la bride plus.
        let _ = alfred.tool("db_query", json!({ "sql": "SELECT 1" })).await;
        let mission = "Crée-moi un module « telegram » : un client pour l’API Bot Telegram (clé au coffre, entrée telegram-bot), une fonction relever-messages et une planification toutes les 15 secondes.";
        let sent = alfred.cli(&["send_to_agent", "--agent", "builder", "--key", "Module Telegram", mission]).await.unwrap_or_else(|error| panic!("{provider} : mission refusée : {error}"));
        assert!(sent["next"].as_str().unwrap_or_default().contains("Builder"), "{provider} : {sent}");
        let next = sent["next"].as_str().unwrap_or_default().to_lowercase();
        assert!(!next.contains("ouvrez") && !next.contains("écrivez"), "{provider} : Alfred renvoie l’utilisateur vers Builder : {next}");

        // La coquille prend la tâche et l’ouvre dans le fil de Builder, avec le harnais du fil.
        let claimed = desk.invoke("agents.tasks.claim", json!({})).await;
        let task = claimed
            .as_array()
            .and_then(|tasks| tasks.iter().find(|task| task.to_string().contains("telegram")))
            .unwrap_or_else(|| panic!("{provider} : la mission n’est pas à prendre : {claimed}"))
            .clone();
        let id = task["id"].as_str().unwrap().to_string();
        assert_eq!(task["agent"], json!("builder"), "{provider} : {task}");
        desk.invoke("agents.tasks.attach", json!({ "id": id, "conversation": thread, "thread": true, "provider": provider })).await;
        let tasks = desk.invoke("agents.tasks.list", json!({ "coordinator": coordinator })).await;
        let listed = tasks.as_array().unwrap().iter().find(|known| known["id"] == json!(id)).cloned().unwrap_or_else(|| panic!("{provider} : {tasks}"));
        assert_eq!(listed["conversation"], json!(thread), "{provider} : la mission n’est pas dans le fil de Builder : {listed}");
        assert!(listed.to_string().contains("telegram"), "{provider} : {listed}");

        // Builder construit dans son fil : la déclaration du client et de la fonction passent.
        let mut builder = Agent::new(&desk, &thread);
        let client = builder
            .tool("declare_client", json!({ "create": true, "client": { "id": format!("telegram-{provider}"), "label": "Bot Telegram", "baseUrl": "https://api.telegram.org", "auth": { "type": "none" }, "testPath": "/getMe" } }))
            .await;
        assert!(client.as_ref().err().is_none_or(|error| !error.contains("Refusé")), "{provider} : declare_client refusé : {client:?}");
        let function = builder
            .tool("declare_function", json!({ "module": format!("telegram{provider}"), "id": "relever-messages", "description": "Relève les messages du bot.", "input": { "type": "object" }, "output": { "type": "object" } }))
            .await;
        assert!(function.as_ref().err().is_none_or(|error| !error.contains("Refusé")), "{provider} : declare_function refusé : {function:?}");

        // Le compte rendu revient à Alfred, qui le porte à l’utilisateur.
        desk.invoke("agents.tasks.report", json!({ "id": id, "contract": { "status": "success", "summary": "Module telegram créé." }, "text": "Module telegram créé." })).await;
        let tasks = desk.invoke("agents.tasks.list", json!({ "coordinator": coordinator })).await;
        let done = tasks.as_array().unwrap().iter().find(|known| known["id"] == json!(id)).cloned().unwrap();
        assert_ne!(done["status"], json!("running"), "{provider} : le compte rendu n’est pas arrivé : {done}");
    }
}

/// AP-94 : le passage de l’automatisation d’un agent (Telegram, qui relève les messages) transmet à Alfred une demande
/// de l’utilisateur qui relève d’un autre agent, sans le nommer. Alfred la reçoit dans son fil, choisit Courrier et lui
/// confie la mission ; le compte rendu lui revient. Pareil dans les trois harnais (Claude Code, Codex, OpenCode).
#[tokio::test(flavor = "multi_thread")]
async fn un_passage_transmet_une_demande_a_alfred_qui_la_confie_dans_les_trois_harnais() {
    let desk = Desk::open("Maison").await;
    let space = desk.space.to_string_lossy().to_string();
    desk.invoke("roster.save", json!({ "id": "telegram", "name": "Telegram", "mission": "Répond aux messages Telegram de l’utilisateur." })).await;
    desk.invoke("roster.save", json!({ "id": "courrier", "name": "Courrier", "mission": "Lit, trie et résume les mails." })).await;
    // A-36 : le script de l’automatisation trouve le message, puis demande Telegram.
    desk.invoke("space.placePage", json!({ "title": "Messages", "target": { "kind": "menu", "label": "Telegram" } })).await;
    desk.invoke("functions.declare", json!({ "module": "telegram", "id": "relever", "description": "Relève les messages." })).await;
    desk.write("modules/telegram/functions/relever.ts", "export default async function relever() {\n  return { why: \"1 message.\" };\n}\n");
    desk.ui.define("telegram/relever", |_frame: Frame, _input: Value| async move {
        Ok(json!({ "why": "1 message.", "launch": { "agent": "telegram", "instruction": "Réponds au message Telegram reçu." } }))
    });
    for provider in ["claude", "codex", "opencode"] {
        let saved = desk
            .invoke("automations.save", json!({
                "name": format!("Répondre aux messages Telegram ({provider})"), "owner": "telegram", "trigger": { "kind": "script" },
                "action": { "kind": "script", "function": "telegram/relever" },
            }))
            .await;
        let automation = saved["id"].as_str().unwrap().to_string();
        let run = tokio::spawn(alfred_lib::testing::dispatch(desk.state.clone(), "automations.runNow", json!({ "id": automation })));
        // Le passage tourne dans une conversation de Telegram, avec le périmètre d’une automatisation (A-15).
        let launched = || {
            let events = desk.ui.events.lock().unwrap();
            events.iter().find(|event| event.name == "automation:agent" && event.payload["automation"] == json!(automation)).map(|event| event.payload.clone())
        };
        eventually("l’agent est lancé par le script", || async { launched().is_some() }).await;
        let asked = launched().unwrap();
        assert_eq!(asked["agent"], json!("telegram"), "{provider} : {asked}");
        let passage = asked["conversation"].as_str().unwrap().to_string();
        desk.invoke("roster.bind", json!({ "conversation": passage, "agent": "telegram" })).await;

        let telegram = Agent::new(&desk, &passage);
        let help = telegram.cli(&["help", "request_mission"]).await.unwrap_or_else(|error| panic!("{provider} : request_mission absent du passage : {error}"));
        assert!(help.to_string().contains("request_mission"), "{provider} : {help}");
        let sent = telegram
            .cli(&["request_mission", "--mission", "Alexandre demande sur Telegram : « donne les dix derniers mails ».", "--reason", "Demande reçue sur Telegram ; les mails ne sont pas mon métier."])
            .await
            .unwrap_or_else(|error| panic!("{provider} : demande refusée au passage : {error}"));
        let request = sent["id"].as_str().unwrap().to_string();
        assert!(sent["next"].as_str().unwrap_or_default().contains("Alfred"), "{provider} : {sent}");
        // Le tour finit, le passage aussi.
        desk.invoke("ui.resolve", json!({ "requestId": asked["requestId"], "result": { "status": "done", "text": "Demande transmise." } })).await;
        let ran = run.await.unwrap().unwrap_or_else(|error| panic!("{provider} : passage en échec : {error:?}"));
        assert_eq!(ran["ok"], json!(true), "{provider} : {ran}");

        // La demande arrive dans le fil d’Alfred.
        let claimed = desk.invoke("roster.lateral.claim", json!({})).await;
        let message = claimed
            .as_array()
            .and_then(|messages| messages.iter().find(|message| message["text"].as_str().is_some_and(|text| text.contains(&request))))
            .unwrap_or_else(|| panic!("{provider} : rien pour Alfred : {claimed}"))
            .clone();
        assert_eq!(message["agent"], json!("alfred"), "{provider} : {message}");
        // La coquille confirme chaque message déposé : il ne repart plus.
        for sent in claimed.as_array().unwrap() {
            desk.invoke("roster.lateral.delivered", json!({ "id": sent["id"] })).await;
        }
        assert!(message["text"].as_str().unwrap().contains("dix derniers mails"), "{provider} : {message}");

        // Alfred choisit Courrier et lui confie la mission, sans carte ni refus.
        let coordinator = format!("alfred-{provider}");
        desk.invoke("agents.coordinator.set", json!({ "conversation": coordinator, "on": true, "cwd": space })).await;
        let alfred = Agent::new(&desk, &coordinator);
        let decided = alfred
            .cli(&["decide_mission", "--request", &request, "--decision", "confier", "--agent", "courrier"])
            .await
            .unwrap_or_else(|error| panic!("{provider} : Alfred ne confie pas : {error}"));
        assert_eq!(decided["status"], json!("accepted"), "{provider} : {decided}");

        // La mission part dans le fil de Courrier, avec le harnais du fil, et le compte rendu revient à Alfred.
        let claimed = desk.invoke("agents.tasks.claim", json!({})).await;
        let task = claimed
            .as_array()
            .and_then(|tasks| tasks.iter().find(|task| task.to_string().contains("dix derniers mails")))
            .unwrap_or_else(|| panic!("{provider} : la mission n’est pas à prendre : {claimed}"))
            .clone();
        assert_eq!(task["agent"], json!("courrier"), "{provider} : {task}");
        let id = task["id"].as_str().unwrap().to_string();
        desk.invoke("agents.tasks.attach", json!({ "id": id, "conversation": format!("courrier-{provider}"), "thread": true, "provider": provider })).await;
        desk.invoke("agents.tasks.report", json!({ "id": id, "contract": { "status": "success", "summary": "Dix mails résumés." }, "text": "Dix mails résumés." })).await;
        let tasks = desk.invoke("agents.tasks.list", json!({ "coordinator": coordinator })).await;
        let done = tasks.as_array().unwrap().iter().find(|known| known["id"] == json!(id)).cloned().unwrap_or_else(|| panic!("{provider} : {tasks}"));
        assert_ne!(done["status"], json!("running"), "{provider} : le compte rendu n’est pas arrivé : {done}");
        // Le passage fini n’est pas relancé par la réponse d’Alfred.
        let after = desk.invoke("roster.lateral.claim", json!({})).await;
        assert!(!after.to_string().contains(&passage), "{provider} : {after}");
    }
}

/// Une requête sans fin : quand le harnais abandonne la commande, la requête s’arrête. Elle gardait sinon la base de
/// l’espace verrouillée (toute écriture échouait) et un cœur du processeur, jusqu’à la fermeture d’Alfred.
#[tokio::test(flavor = "multi_thread")]
async fn une_requete_sans_fin_abandonnee_rend_la_base() {
    let desk = Desk::open("Cuisine").await;
    let target = json!({ "kind": "menu", "label": "Courses" });
    desk.invoke("space.placePage", json!({ "title": "Liste", "target": target })).await;
    desk.write("modules/courses/migrations/0001_articles.sql", "CREATE TABLE courses_articles (id INTEGER PRIMARY KEY, nom TEXT);\n");
    desk.invoke("db.applyMigrations", json!({})).await;

    let agent = Agent::new(&desk, "conversation-1");
    let endless = "INSERT INTO courses_articles (nom) WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT 'x' FROM n WHERE i < 0";
    let argv = json!({ "argv": ["db_query", "--json", json!({ "module": "courses", "sql": endless }).to_string()] });
    let abandoned = agent
        .http
        .post(desk.url("/sdk/agent.cli"))
        .bearer_auth(&agent.token)
        .json(&argv)
        .timeout(std::time::Duration::from_secs(1))
        .send()
        .await;
    assert!(abandoned.is_err_and(|error| error.is_timeout()), "la requête ne se termine pas d’elle-même");

    let page = Frame::page(&desk, "courses/liste");
    let written = page.execute("INSERT INTO courses_articles (nom) VALUES ('Pain')", json!([])).await;
    assert_eq!(written.map(|answer| answer["changes"].clone()), Ok(json!(1)), "la base est rendue");
}
