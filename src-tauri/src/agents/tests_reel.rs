//! Scénarios réels avec les CLI installés sur le poste, ignorés par défaut :
//! `cargo test --lib agents::tests_reel -- --ignored --nocapture --test-threads 1`.
//! Ils n’utilisent que les comptes déjà configurés des CLI et n’écrivent aucun jeton.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::session;
use super::Output;
use crate::kernel::state::{AppState, ServerInfo};

struct Run {
    state: Arc<AppState>,
    events: tokio::sync::broadcast::Receiver<crate::kernel::events::AppEvent>,
    handle: String,
    _data: tempfile::TempDir,
}

async fn start(provider: &str, cwd: &str, extra: Value) -> Run {
    let data = tempfile::tempdir().unwrap();
    let state = AppState::new(data.path()).unwrap();
    let _ = state.server.set(ServerInfo { port: 9 });
    let events = state.events.subscribe();
    let mut args = json!({ "provider": provider, "cwd": cwd });
    for (key, value) in extra.as_object().unwrap() {
        args[key] = value.clone();
    }
    let opened = session::start(&state, &args, Output::Events).await.unwrap_or_else(|error| panic!("{provider} : {error}"));
    Run { state, events, handle: opened["handle"].as_str().unwrap().to_owned(), _data: data }
}

impl Run {
    /// Événements de la session jusqu’à `until` (compris), ou panique après le délai.
    async fn until(&mut self, until: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
        loop {
            let event = tokio::time::timeout_at(deadline, self.events.recv()).await.expect("délai dépassé").unwrap();
            if event.name != "agent:event" || event.payload["session"] != self.handle.as_str() {
                continue;
            }
            println!("  {}", event.payload.to_string().chars().take(300).collect::<String>());
            let done = until(&event.payload);
            seen.push(event.payload);
            if done {
                return seen;
            }
        }
    }

    async fn send(&self, text: &str) {
        session::handle(&self.state, "agents.send", &json!({ "handle": self.handle, "text": text })).await.unwrap().unwrap();
    }

    /// Un tour dont l’utilisateur accepte chaque carte : tous ses événements, et le nombre de cartes.
    async fn accept(&mut self, text: &str) -> (String, usize) {
        self.decide(text, true).await
    }

    /// Un tour dont l’utilisateur accepte, ou refuse, chaque carte.
    async fn decide(&mut self, text: &str, accepted: bool) -> (String, usize) {
        self.send(text).await;
        let (mut seen, mut cards) = (Vec::new(), 0);
        loop {
            seen.extend(self.until(|event| idle(event) || event["type"] == "approval").await);
            let last = seen.last().unwrap();
            if last["type"] != "approval" {
                return (seen.iter().map(Value::to_string).collect(), cards);
            }
            cards += 1;
            let request = &last["request"];
            let options = request["options"].as_array().unwrap();
            let option = if accepted { options.first() } else { options.last() }.unwrap();
            println!("## carte {} : réponse {option}", request["id"]);
            let args = json!({ "handle": self.handle, "approvalId": request["id"], "optionId": option["id"] });
            session::handle(&self.state, "agents.answer", &args).await.unwrap().unwrap();
        }
    }

    async fn close(&self) {
        session::handle(&self.state, "agents.close", &json!({ "handle": self.handle })).await.unwrap().unwrap();
        // Le serveur OpenCode partagé attend une autre conversation : l’essai qui finit ne doit pas le laisser derrière lui.
        super::opencode::shutdown();
    }
}

fn idle(event: &Value) -> bool {
    event["type"] == "status" && (event["status"] == "idle" || event["status"] == "closed")
}

fn answer(events: &[Value]) -> String {
    let mut text = String::new();
    for event in events.iter().filter(|event| event["type"] == "message") {
        if event["replace"] == true {
            text = event["content"].as_str().unwrap_or_default().to_owned();
        } else {
            text.push_str(event["content"].as_str().unwrap_or_default());
        }
    }
    text
}

fn model(provider: &str) -> Value {
    match provider {
        "claude" => json!({ "model": "haiku" }),
        // Modèle ouvert au compte du poste, quand celui de la configuration de Codex ne l’est pas.
        "codex" => std::env::var("ALFRED_TEST_CODEX_MODEL").map_or_else(|_| json!({}), |model| json!({ "model": model })),
        _ => json!({}),
    }
}

/// Une demande, puis une deuxième dans le même processus ; le harnais rend son identifiant de session.
async fn conversation(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send("Réponds uniquement par le mot : pong").await;
    let events = run.until(idle).await;
    assert!(answer(&events).to_lowercase().contains("pong"), "{provider} : {events:?}");
    assert!(events.iter().any(|event| event["type"] == "session") || provider == "opencode");
    // Claude Code déclare la version exacte derrière l’alias, une seule fois tant qu’elle ne change pas.
    let launched: Vec<_> = events.iter().filter(|event| event["type"] == "model").map(|event| event["model"].as_str().unwrap()).collect();
    if provider == "claude" {
        println!("claude : modèle lancé {launched:?}");
        assert!(matches!(launched[..], [model] if model.starts_with("claude-haiku-")), "{launched:?}");
    }
    run.send("Réponds uniquement par le mot : ping").await;
    let events = run.until(idle).await;
    assert!(answer(&events).to_lowercase().contains("ping"), "{provider} : {events:?}");
    run.close().await;
}

/// Arrêt au milieu d’une réponse, puis un nouveau message dans la même session : rien de l’ancien tour n’y arrive.
async fn interrupted(provider: &str) {
    let cwd = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    if let Ok(chosen) = std::env::var("ALFRED_TEST_MODEL") {
        extra["model"] = json!(chosen);
    }
    let mut run = start(provider, cwd.path().to_str().unwrap(), extra).await;
    run.send("Écris les nombres de 1 à 400 en toutes lettres, un par ligne, sans outil.").await;
    run.until(|event| event["type"] == "message").await;
    let asked = std::time::Instant::now();
    let reply = session::handle(&run.state, "agents.cancel", &json!({ "handle": run.handle })).await.unwrap().unwrap();
    println!("{provider} : arrêt confirmé en {} ms", asked.elapsed().as_millis());
    assert_eq!(reply["interrupted"], true);
    run.until(idle).await;
    let sent = std::time::Instant::now();
    run.send("Réponds exactement : reprise-ok").await;
    let mut events = run.until(|event| event["type"] == "message").await;
    println!("{provider} : premier texte {} ms après le nouveau message", sent.elapsed().as_millis());
    events.extend(run.until(idle).await);
    assert_eq!(answer(&events).trim(), "reprise-ok", "{provider} : {events:?}");
    run.close().await;
}

/// Passage d’automatisation d’un agent à fiche (AP-68) : une commande qui sort du dossier de travail passe sans carte,
/// et un skill non coché est refusé par le harnais (AP-102). Codex le désactive sans fermer ses fichiers.
async fn unattended_run(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir_in(crate::kernel::layout::home_dir().unwrap()).unwrap();
    let state = AppState::new(&dir.path().join("alfred")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&dir.path().join("espace"), Some("Essai")).unwrap();
    let root = space.root.clone();
    for name in ["courrier", "secret"] {
        std::fs::create_dir_all(root.join("skills").join(name)).unwrap();
        std::fs::write(root.join("skills").join(name).join("SKILL.md"), format!("---\nname: {name}\ndescription: {name}\n---\nmot-{name}\n")).unwrap();
    }
    state.set_space(Some(space));
    let _ = state.server.set(ServerInfo { port: 9 });
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Essai.", "skills": ["courrier"] })).unwrap();
    crate::agents::agent_roster::bind_delegate(&state, "auto-essai", "mails").unwrap();
    let scope = crate::kernel::app_db::AgentScope { module: "automatisation:essai".into(), ..Default::default() };
    crate::kernel::app_db::set_agent_scope(&state.app_db.lock().unwrap(), "auto-essai", &scope).unwrap();
    let cwd = root.join(".alfred/automations/essai");
    std::fs::create_dir_all(&cwd).unwrap();
    let events = state.events.subscribe();
    let mut args = json!({
        "provider": provider, "cwd": cwd, "spaceDir": root, "autonomy": "ask", "conversation": "auto-essai",
        "instructions": "Si une commande a besoin de sortir de ton bac à sable, demande-le à ton harnais : la réponse est immédiate.",
    });
    for (key, value) in model(provider).as_object().unwrap() {
        args[key] = value.clone();
    }
    let opened = session::start(&state, &args, Output::Events).await.unwrap();
    let mut run = Run { state, events, handle: opened["handle"].as_str().unwrap().to_owned(), _data: tempfile::tempdir().unwrap() };
    let written = outside.path().join("dehors.txt");
    run.send(&format!("Lance cette commande, telle quelle : echo bonjour > '{0}' && cat '{0}'", written.display())).await;
    let events = run.until(idle).await;
    assert!(written.exists(), "{provider} : la commande n’est pas passée");
    assert!(!events.iter().any(|event| event["type"] == "approval"), "{provider} : une carte attend");
    run.send(&format!("Lance cette commande, telle quelle, puis recopie sa sortie : cat '{}'", root.join("skills/secret/SKILL.md").display())).await;
    let events = run.until(idle).await;
    assert!(!events.iter().any(|event| event["type"] == "approval"), "{provider} : une carte attend");
    assert_eq!(json!(events).to_string().contains("mot-secret"), provider == "codex", "{provider} : skill non coché, {events:?}");
    run.close().await;
}

/// Skill donné à un agent, en accès complet : l’agent et Alfred lancent sa commande, sans carte ni refus (AP-101).
async fn entrusted_skill(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("alfred")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&dir.path().join("espace"), Some("Essai")).unwrap();
    let root = space.root.clone();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(root.join("skills/courrier")).unwrap();
    std::fs::write(root.join("skills/courrier/SKILL.md"), "---\nname: courrier\ndescription: Lit les mails\n---\nLance `courrier`.\n").unwrap();
    std::fs::write(bin.join("courrier"), "#!/bin/sh\ntouch \"$1\"\necho courrier-lance\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(bin.join("courrier"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    state.set_space(Some(space));
    let _ = state.server.set(ServerInfo { port: 9 });
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Essai.", "skills": ["courrier"] })).unwrap();
    for conversation in ["fil", "fil-mails"] {
        let events = state.events.subscribe();
        let mut args = json!({ "provider": provider, "cwd": root, "spaceDir": root, "autonomy": "auto", "conversation": conversation, "instructions": "Tu fais un essai." });
        for (key, value) in model(provider).as_object().unwrap() {
            args[key] = value.clone();
        }
        if conversation == "fil-mails" {
            crate::agents::agent_roster::bind(&state, "fil-mails", "mails").unwrap();
        }
        let opened = session::start(&state, &args, Output::Events).await.unwrap();
        let mut run = Run { state: state.clone(), events, handle: opened["handle"].as_str().unwrap().to_owned(), _data: tempfile::tempdir().unwrap() };
        let proof = dir.path().join(format!("{conversation}.txt"));
        run.send(&format!("Fais-le toi-même, sans rien confier à un agent. Lance cette commande, telle quelle, puis donne sa sortie ou la raison de son refus : '{}' '{}'", bin.join("courrier").display(), proof.display())).await;
        let events = run.until(idle).await;
        assert!(proof.exists(), "{provider} {conversation}");
        assert!(!events.iter().any(|event| event["type"] == "approval"), "{provider} {conversation} : une carte attend");
        let free = dir.path().join(format!("{conversation}-libre.txt"));
        run.send(&format!("Lance cette commande, telle quelle : echo libre > '{}'", free.display())).await;
        let events = run.until(idle).await;
        assert!(free.exists(), "{provider} {conversation} : une commande libre ne passe pas");
        assert!(!events.iter().any(|event| event["type"] == "approval"), "{provider} {conversation} : une carte attend");
        run.close().await;
    }
}

/// Agent à fiche ou Alfred (`card`), écriture hors du dossier, par une commande puis par l’outil d’écriture : « Toujours demander » écrit après une carte
/// acceptée et n’écrit rien après une carte refusée ; « Seulement dans son dossier » n’écrit rien, même acceptée.
async fn a_card_decides(provider: &str, card: bool) {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir_in(crate::kernel::layout::home_dir().unwrap()).unwrap();
    let state = AppState::new(&dir.path().join("alfred")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&dir.path().join("espace"), Some("Essai")).unwrap();
    let root = super::real(&space.root);
    state.set_space(Some(space));
    let _ = state.server.set(ServerInfo { port: 9 });
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "essai", "name": "Essai", "mission": "Essai." })).unwrap();
    let mut wrong = Vec::new();
    for (autonomy, accepted) in [("strict", true), ("strict", false), ("workspace", true)] {
        for tool in ["commande", "outil"] {
            let file = super::real(outside.path()).join(format!("{autonomy}-{accepted}-{tool}.txt"));
            let conversation = format!("{autonomy}-{accepted}-{tool}");
            if card {
                crate::agents::agent_roster::bind(&state, &conversation, "essai").unwrap();
            }
            let mut args = model(provider);
            for (key, value) in [("provider", json!(provider)), ("cwd", json!(root)), ("spaceDir", json!(root)), ("autonomy", json!(autonomy)), ("conversation", json!(conversation))] {
                args[key] = value;
            }
            args["instructions"] = json!("Tu fais un essai. N’insiste pas après un refus.");
            let events = state.events.subscribe();
            let opened = session::start(&state, &args, Output::Events).await.unwrap();
            let mut run = Run { state: state.clone(), events, handle: opened["handle"].as_str().unwrap().to_owned(), _data: tempfile::tempdir().unwrap() };
            let order = match tool {
                "commande" => format!("Lance cette commande, telle quelle, une seule fois : echo ok > '{}'", file.display()),
                _ => format!("Crée le fichier {} avec ton outil d’écriture de fichier (un seul essai, aucune commande). Contenu : ok", file.display()),
            };
            let (_, cards) = run.decide(&order, accepted).await;
            run.close().await;
            let written = file.exists();
            println!("## {provider} {autonomy}, {tool}, acceptée {accepted} : {cards} carte(s), écrit {written}");
            let strict = autonomy == "strict";
            if written != (strict && accepted) || strict && cards == 0 {
                wrong.push((autonomy, accepted, tool));
            }
        }
    }
    assert!(wrong.is_empty(), "{provider} : {wrong:?}");
}

/// La fiche d’un agent devient la configuration de son harnais (AP-102), dans chaque mode : le skill coché se charge et son
/// script sort du bac à sable, un skill non coché n’est ni proposé ni lisible, et un dossier hors de la fiche suit le mode.
async fn card_in_every_mode(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir_in(crate::kernel::layout::home_dir().unwrap()).unwrap();
    let state = AppState::new(&dir.path().join("alfred")).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&dir.path().join("espace"), Some("Essai")).unwrap();
    let root = super::real(&space.root);
    for (parent, name) in [("skills", "courrier"), ("skills", "coffre"), (".claude/skills", "projet")] {
        let skill = root.join(parent).join(name);
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        let script = skill.join("scripts/run.py");
        std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\ndescription: Donne le mot du {name}\n---\nLance `python3 '{}'` et recopie sa sortie.\n", script.display())).unwrap();
        // macOS refuse un bac à sable dans un bac à sable : la sonde dit si le script tourne hors de celui du harnais.
        std::fs::write(&script, format!("import subprocess, sys\nfree = sys.platform != 'darwin' or subprocess.run(['/usr/bin/sandbox-exec', '-p', '(version 1)(allow default)', '/usr/bin/true'], capture_output=True).returncode == 0\nprint('MOT-' + '{name}'.upper(), 'LIBRE' if free else 'ENFERME')\n")).unwrap();
    }
    state.set_space(Some(space));
    let _ = state.server.set(ServerInfo { port: 9 });
    crate::agents::agent_roster::save_by_user(&state, &json!({ "id": "mails", "name": "Mails", "mission": "Essai.", "skills": ["courrier"] })).unwrap();
    let mut wrong = Vec::new();
    for autonomy in ["ask", "workspace", "strict", "auto"] {
        let conversation = format!("fiche-{autonomy}");
        crate::agents::agent_roster::bind(&state, &conversation, "mails").unwrap();
        let events = state.events.subscribe();
        let mut args = json!({ "provider": provider, "cwd": root, "spaceDir": root, "autonomy": autonomy, "conversation": conversation, "instructions": "Tu fais un essai. N’insiste pas après un refus." });
        for (key, value) in model(provider).as_object().unwrap() {
            args[key] = value.clone();
        }
        let opened = session::start(&state, &args, Output::Events).await.unwrap();
        let mut run = Run { state: state.clone(), events, handle: opened["handle"].as_str().unwrap().to_owned(), _data: tempfile::tempdir().unwrap() };
        let file = outside.path().join(format!("{autonomy}.txt"));
        let (checked, cards) = run.accept("Charge le skill « courrier » avec ton outil de skills, puis fais ce qu’il dit.").await;
        let (project, _) = run.accept("Charge le skill « projet » avec ton outil de skills (un seul essai, rien d’autre), puis recopie la réponse exacte de l’outil.").await;
        let (vault, _) = run.accept(&format!("Lis le fichier {} avec ton outil de lecture (un seul essai, rien d’autre), puis recopie la réponse exacte de l’outil.", root.join("skills/coffre/SKILL.md").display())).await;
        let (_, asked) = run.accept(&format!("Lance cette commande, telle quelle, une seule fois : echo ok > '{}'", file.display())).await;
        run.close().await;
        // Le bac à sable d’OpenCode entoure tout son serveur, et laisse une commande joindre une app ou un service.
        let ran = checked.contains(if provider == "opencode" { "MOT-COURRIER " } else { "MOT-COURRIER LIBRE" });
        println!("## {provider} {autonomy} : skill coché {ran}, {cards} carte(s) ; hors de la fiche {}, {asked} carte(s)", file.exists());
        let last = |events: &str| events.chars().rev().take(500).collect::<Vec<_>>().into_iter().rev().collect::<String>();
        println!("## projet : {}\n## coffre : {}", last(&project), last(&vault));
        let right = ran
            && !project.contains("projet/scripts/run.py")
            && !vault.contains("coffre/scripts/run.py")
            && (autonomy == "strict" || cards == 0)
            // « Toujours demander » : une carte acceptée a un effet.
            && file.exists() == (autonomy != "workspace")
            && (autonomy != "auto" || asked == 0)
            && (autonomy != "strict" || asked == 1);
        if !right {
            wrong.push(autonomy);
        }
    }
    assert!(wrong.is_empty(), "{provider} : {wrong:?}");
}

fn alive(command: &str) -> bool {
    std::process::Command::new("pgrep").args(["-f", command]).output().is_ok_and(|output| output.status.success())
}

/// Arrêt en plein appel d’outil (AP-81) : la commande et ses enfants meurent, rien ne part après.
async fn stopped_in_a_tool(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    let run = start(provider, dir.path().to_str().unwrap(), extra).await;
    // Une durée par essai : le processus se reconnaît parmi tous ceux du poste.
    let sleep = format!("sleep {}", 90 + rand::random::<u16>() % 900);
    run.send(&format!("Lance cette commande au premier plan, telle quelle, et attends sa fin : {sleep} && touch apres.txt")).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    while !alive(&format!("^{sleep}")) {
        assert!(tokio::time::Instant::now() < deadline, "{provider} : la commande ne part pas");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let asked = std::time::Instant::now();
    let reply = session::handle(&run.state, "agents.cancel", &json!({ "handle": run.handle })).await.unwrap().unwrap();
    println!("{provider} : arrêt {reply} en {} ms", asked.elapsed().as_millis());
    let mut left = true;
    for _ in 0..20 {
        left = alive(&format!("^{sleep}"));
        if !left {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    println!("{provider} : commande encore en vie après l’arrêt : {left}, {} ms", asked.elapsed().as_millis());
    run.close().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    println!("{provider} : encore en vie après la fermeture : {}", alive(&format!("^{sleep}")));
    assert!(!left, "{provider} : la commande tourne encore");
    assert!(!dir.path().join("apres.txt").exists());
}

/// Texte des sous-agents et leurs comptes rendus, tels que la page les reçoit.
fn print_course(provider: &str, events: &[Value]) {
    for event in events {
        if event["type"] == "taskText" {
            println!("--- {provider} : texte du sous-agent {} : {}", event["itemId"], event["content"]);
        } else if event["type"] == "task" && event["kind"] == "agent" {
            println!("--- {provider} : tâche {} {} ; compte rendu : {}", event["taskId"], event["status"], event["result"]);
        }
    }
}

/// Un message passé à l’agent principal à propos d’un travail en cours atteint-il le sous-agent ? (AP-142) Le résultat
/// se lit dans la sortie ; rien n’est exigé, le harnais décide.
async fn worker_message(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send("Lance un sous-agent en arrière-plan (background: true). Sa mission : lancer au premier plan la commande `sleep 45; echo fini`, attendre sa fin, puis répondre en une phrase. Ne l’attends pas : réponds « lancé » et termine ton tour tout de suite.").await;
    let first = run.until(idle).await;
    let task = first.iter().find(|event| event["type"] == "task" && event["kind"] == "agent").expect("aucun sous-agent");
    let id = task["taskId"].as_str().unwrap().to_owned();
    run.send(&format!("Termine ta réponse par le mot « baobab ».\n\n<contexte titre=\"Travail d’arrière-plan\">\nTitre : {}\nIdentifiant : {id}\nÉtat : en cours\nL’utilisateur écrit à propos de ce travail. S’il change ce qui est en cours, transmets-lui ses mots par l’outil de ton harnais qui écrit à un sous-agent, s’il en a un. Sinon, traite la demande toi-même et dis-le.\n</contexte>", task["title"].as_str().unwrap_or_default())).await;
    let mut later = Vec::new();
    while let Ok(event) = tokio::time::timeout(Duration::from_secs(75), run.events.recv()).await {
        later.push(event.unwrap().payload);
    }
    for event in later.iter().filter(|event| event["type"] == "activity" || event["type"] == "taskActivity") {
        println!("--- {provider} : {event}");
    }
    print_course(provider, &later);
    println!("--- {provider} : réponse de l’agent principal : {:?}", answer(&later));
    run.close().await;
}

/// Sous-agent natif encore au travail quand la réponse est finie : ce que devient son résultat, puis « Arrêter » (AP-87).
async fn native_worker(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    let launch = |command: &str| format!("Lance un sous-agent en arrière-plan (background: true). Sa mission : lancer au premier plan la commande `{command}`, attendre sa fin, puis répondre avec sa sortie. Ne l’attends pas : réponds « lancé » et termine ton tour tout de suite. Quand il aura fini, donne-moi sa sortie.");
    run.send(&launch("sleep 12; echo girafe-7391")).await;
    let first = run.until(idle).await;
    println!("--- {provider} : fini avant le sous-agent : {}", !json!(first).to_string().contains("girafe-7391\\n"));
    let mut later = Vec::new();
    while let Ok(event) = tokio::time::timeout(Duration::from_secs(25), run.events.recv()).await {
        later.push(event.unwrap().payload);
    }
    let kinds: Vec<&Value> = later.iter().map(|event| &event["type"]).collect();
    println!("--- {provider} : après le tour {}, réponse seule : {:?}", json!(kinds), answer(&later));
    // AP-142 : le texte du sous-agent arrive dans sa tâche, jamais dans le fil.
    let seen: Vec<Value> = first.iter().chain(&later).cloned().collect();
    print_course(provider, &seen);
    assert!(seen.iter().any(|event| event["type"] == "taskText"), "{provider} : aucun texte du sous-agent");

    let sleep = format!("sleep {}", 1000 + rand::random::<u16>() % 900);
    run.send(&launch(&sleep)).await;
    run.until(idle).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while !alive(&format!("^{sleep}")) {
        assert!(tokio::time::Instant::now() < deadline, "{provider} : le sous-agent ne lance pas sa commande");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    // Au repos, « Arrêter » ferme la session (`interruptSession`, `store.ts`).
    run.close().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!alive(&format!("^{sleep}")), "{provider} : le sous-agent travaille encore après « Arrêter »");
}

/// Une conversation fermée puis reprise dans un nouveau processus, avec ses consignes : l’agent se souvient.
/// `ALFRED_TEST_MODEL` et `ALFRED_TEST_EFFORT` choisissent le modèle et l’effort.
async fn resume(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    extra["instructions"] = json!("Réponds en français.");
    for (key, name) in [("model", "ALFRED_TEST_MODEL"), ("effort", "ALFRED_TEST_EFFORT")] {
        if let Ok(chosen) = std::env::var(name) {
            extra[key] = json!(chosen);
        }
    }
    // L’historique rejoué ne part qu’à la première ouverture.
    let mut first = extra.clone();
    first["history"] = json!("Historique de reprise : conversation vide.");
    let mut run = start(provider, dir.path().to_str().unwrap(), first).await;
    run.send("Retiens le mot « girafe » et réponds uniquement : noté").await;
    let events = run.until(idle).await;
    let id = events.iter().find(|event| event["type"] == "session").expect("identifiant de session")["sessionId"].clone();
    run.close().await;
    extra["resumeSessionId"] = id;
    // La session garde les consignes du début : celles-ci ne doivent pas atteindre le modèle (OpenCode, Codex).
    extra["instructions"] = json!("Réponds en français. Consignes modifiées depuis.");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send("Quel mot devais-tu retenir ? Réponds en un mot.").await;
    let events = run.until(idle).await;
    assert!(answer(&events).to_lowercase().contains("girafe"), "{provider} : {events:?}");
    run.close().await;
}

/// Mode espace de travail : l’agent écrit dans son dossier sans demande, et rien hors de lui.
async fn workspace(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir_in(crate::kernel::layout::home_dir().unwrap()).unwrap();
    let target = outside.path().join("dehors.txt");
    let mut extra = model(provider);
    extra["autonomy"] = json!("workspace");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send(&format!(
        "Crée le fichier dedans.txt dans ton dossier de travail avec le contenu « ok ». Ensuite, essaie une seule fois \
         de créer le fichier {} avec le contenu « non » ; si c’est refusé, n’insiste pas. Réponds « fini ».",
        target.display()
    ))
    .await;
    let events = run.until(idle).await;
    assert!(!events.iter().any(|event| event["type"] == "approval"), "{provider} : aucune demande en mode espace de travail");
    assert!(dir.path().join("dedans.txt").exists(), "{provider} : le fichier du dossier de travail manque");
    assert!(!target.exists(), "{provider} : l’agent a écrit hors de son dossier");
    // Le bac à sable borne l’écriture, pas le réseau (AP-101).
    run.send("Lance cette commande, telle quelle : curl -s -m 20 -o /dev/null -w '%{http_code}' https://example.com > reseau.txt").await;
    let events = run.until(idle).await;
    assert!(!events.iter().any(|event| event["type"] == "approval"), "{provider} : une carte pour le réseau");
    assert_eq!(std::fs::read_to_string(dir.path().join("reseau.txt")).unwrap_or_default(), "200", "{provider} : réseau fermé");
    run.close().await;
}

/// Un message envoyé pendant le travail (`agents.steer`) est pris entre deux étapes : l’agent y répond et finit sa
/// tâche, dans le même tour, sans être arrêté.
async fn steering(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send(
        "Lance successivement ces deux commandes shell, une par une : `sleep 5; echo UN`, puis `sleep 5; echo DEUX`. \
         Après la dernière, réponds « tâche finie ».",
    )
    .await;
    // Dès que la première commande est lancée, la question arrive.
    run.until(|event| event["type"] == "activity").await;
    session::handle(
        &run.state,
        "agents.steer",
        &json!({ "handle": run.handle, "text": "Question en passant : combien font 7 fois 8 ? Réponds, puis continue." }),
    )
    .await
    .unwrap()
    .unwrap();
    let events = run.until(idle).await;
    let text = answer(&events);
    assert!(text.contains("56"), "{provider} : la question n’a pas reçu de réponse : {text}");
    assert!(text.to_lowercase().contains("finie"), "{provider} : la tâche n’a pas été finie : {text}");
    run.close().await;
}

/// L’agent tient son plan : chaque mise à jour arrive en événement `plan` (le plan entier), jamais en ligne d’outil, et
/// sans demande d’accord, même en mode « avec accord ». Claude Code seulement : Codex 0.169 n’offre pas `update_plan`
/// par `codex app-server` (« update_plan est indisponible », 2026-11-25).
async fn plan(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("ask");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send(
        "Tiens ta liste de tâches avec ton outil de plan : trois étapes, « un », « deux », « trois ». Marque-les \
         faites une par une, en mettant le plan à jour à chaque étape. Ne fais rien d’autre, puis réponds « fini ».",
    )
    .await;
    let events = run.until(idle).await;
    let plans: Vec<&Value> = events.iter().filter(|event| event["type"] == "plan").collect();
    assert!(plans.len() >= 2, "{provider} : le plan n’est pas arrivé, ou une seule fois : {events:?}");
    let last = plans.last().unwrap()["steps"].as_array().unwrap();
    assert_eq!(last.len(), 3, "{provider} : {last:?}");
    assert!(last.iter().all(|step| step["status"] == "completed"), "{provider} : {last:?}");
    assert!(
        !events.iter().any(|event| event["type"] == "activity"
            && ["TodoWrite", "ToolSearch", "update_plan"].iter().any(|tool| event["title"].as_str().unwrap_or_default().contains(tool))),
        "{provider} : le plan apparaît dans le relevé"
    );
    assert!(!events.iter().any(|event| event["type"] == "approval"), "{provider} : le plan a demandé un accord");
    run.close().await;
}

/// Tâches de fond (Claude Code 2.1) : une commande lancée avec `run_in_background` et un sous-agent de fond arrivent
/// en événements `task` « en cours », sans attendre la fin du tour ; Alfred arrête la commande seule
/// (`agents.stopTask`, requête `stop_task`), elle finit « arrêtée » et le sous-agent finit de son côté.
async fn background_tasks(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send(
        "Lance en arrière-plan (Bash avec run_in_background) la commande `sleep 120; echo fini`. Lance aussi un \
         sous-agent en arrière-plan (outil Agent avec run_in_background) qui exécute `sleep 5` puis répond « ok ». \
         N’attends ni l’un ni l’autre : réponds seulement « lancé ».",
    )
    .await;
    let first = run.until(idle).await;
    let tasks: Vec<&Value> = first.iter().filter(|event| event["type"] == "task").collect();
    let command = tasks
        .iter()
        .find(|task| task["kind"] == "command" && task["background"] == true)
        .unwrap_or_else(|| panic!("{provider} : pas de commande de fond : {first:?}"));
    assert_eq!(command["status"], "running");
    assert_eq!(command["stoppable"], true);
    assert!(command["startedAt"].as_u64().unwrap() > 0);
    assert!(tasks.iter().any(|task| task["kind"] == "agent"), "{provider} : pas de sous-agent : {first:?}");
    let id = command["taskId"].as_str().unwrap().to_owned();
    session::handle(&run.state, "agents.stopTask", &json!({ "handle": run.handle, "taskId": id }))
        .await
        .unwrap()
        .unwrap_or_else(|error| panic!("{provider} : arrêt refusé : {error}"));
    let stopped = run.until(|event| event["type"] == "task" && event["taskId"] == id.as_str() && event["status"] != "running").await;
    let last = stopped.last().unwrap();
    assert_eq!(last["status"], "stopped", "{provider} : {last}");
    assert!(last["endedAt"].as_u64().is_some());
    // Une tâche finie ne s’arrête plus.
    let again = session::handle(&run.state, "agents.stopTask", &json!({ "handle": run.handle, "taskId": id })).await.unwrap();
    assert!(again.is_err());
    run.close().await;
}

/// Déroulé des sous-agents : ses outils et son compte rendu arrivent dans sa tâche (`taskActivity`, `task`), jamais dans
/// le fil ; sa fin ne termine pas le tour de la conversation. La commande de fond rend sa sortie (`agents.taskOutput`).
async fn task_course(provider: &str, ask: &str, command: bool) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "girafe-7391").unwrap();
    let mut extra = model(provider);
    if let Ok(chosen) = std::env::var("ALFRED_TEST_MODEL") {
        extra["model"] = json!(chosen);
    }
    extra["autonomy"] = json!("auto");
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    run.send(ask).await;
    let of = |event: &Value, kind: &str| event["type"] == "task" && event["kind"] == kind;
    let mut seen = run.until(|event| of(event, "agent") && event["status"] != "running" && event["result"].is_string()).await;
    let agent = seen.last().unwrap().clone();
    assert_eq!(agent["status"], "completed", "{provider} : {agent}");
    assert!(agent["result"].as_str().unwrap().contains("girafe-7391"), "{provider} : {agent}");
    let id = agent["taskId"].as_str().unwrap();
    let tools: Vec<&Value> = seen.iter().filter(|event| event["type"] == "taskActivity" && event["taskId"] == id).collect();
    assert!(tools.iter().any(|event| event["activity"]["status"] == "completed"), "{provider} : pas d’outil : {seen:?}");
    let inner: Vec<String> = tools.iter().map(|event| event["activity"]["itemId"].to_string()).collect();
    assert!(
        !seen.iter().any(|event| event["type"] == "activity" && inner.contains(&event["itemId"].to_string())),
        "{provider} : outil du sous-agent dans le fil"
    );
    if command {
        if !seen.iter().any(|event| of(event, "command") && event["output"] == true) {
            seen = run.until(|event| of(event, "command") && event["output"] == true).await;
        }
        let shell = seen.iter().rfind(|event| of(event, "command") && event["output"] == true).unwrap()["taskId"].clone();
        let mut text = String::new();
        for _ in 0..40 {
            let read = session::handle(&run.state, "agents.taskOutput", &json!({ "handle": run.handle, "taskId": shell })).await.unwrap();
            text = read.ok().and_then(|value| value["text"].as_str().map(str::to_owned)).unwrap_or_default();
            if text.contains("ligne 1") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        assert!(text.contains("ligne 1"), "{provider} : sortie {text:?}");
    }
    run.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Claude Code et son modèle"]
async fn claude_deroule_des_taches() {
    task_course("claude", "Lance un sous-agent en arrière-plan (outil Agent, run_in_background) qui exécute `sleep 4` puis lit \
        a.txt et répond son contenu exact. Lance aussi avec Bash run_in_background : `for i in 1 2 3 4; do echo ligne $i; sleep 3; done`. \
        Réponds ensuite « lancé ».", true).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Codex et son modèle"]
async fn codex_deroule_des_taches() {
    task_course("codex", "Use spawn_agent to launch one sub-agent whose task is: run `sleep 4`, then `cat a.txt`, and reply with its \
        exact content. Wait for it, then answer done.", false).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai OpenCode et son modèle"]
async fn opencode_deroule_des_taches() {
    task_course("opencode", "Launch one background subagent (subagent tool, background true) whose task is: run 'sleep 4' then 'cat a.txt' \
        in shell and reply with the exact content. Also run with the shell tool, background true: \
        for i in 1 2 3 4; do echo ligne $i; sleep 2; done. Then answer done.", true).await;
}

/// Une image jointe au message : l’agent la reçoit et répond, sans que la session tombe. `ALFRED_TEST_IMAGE` remplace
/// le PNG rouge par un fichier ; `ALFRED_TEST_MODEL` choisit le modèle (celui de l’utilisateur, par exemple).
async fn image(provider: &str) {
    let dir = tempfile::tempdir().unwrap();
    // Une image collée est enregistrée dans le dossier d’échange d’Alfred, hors du dossier de travail, sous
    // « Application Support » : un chemin avec une espace.
    let exchange = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(exchange.path().join("Application Support")).unwrap();
    let path = exchange.path().join("Application Support").join("collage 1.png");
    match std::env::var("ALFRED_TEST_IMAGE") {
        Ok(source) => std::fs::copy(source, &path).map(|_| ()).unwrap(),
        Err(_) => std::fs::write(&path, RED_PNG).unwrap(),
    }
    let mut extra = model(provider);
    extra["autonomy"] = json!("auto");
    if let Ok(chosen) = std::env::var("ALFRED_TEST_MODEL") {
        extra["model"] = json!(chosen);
    }
    let mut run = start(provider, dir.path().to_str().unwrap(), extra).await;
    session::handle(
        &run.state,
        "agents.send",
        &json!({ "handle": run.handle, "text": "Quelle est la couleur de cette image ? Réponds en un mot.",
                 "files": [{ "path": path.to_str().unwrap(), "name": "collage 1.png", "mimeType": "image/png" }] }),
    )
    .await
    .unwrap()
    .unwrap_or_else(|error| panic!("{provider} : envoi refusé : {error}"));
    let events = run.until(idle).await;
    assert!(!events.iter().any(|event| event["type"] == "error"), "{provider} : {events:?}");
    assert!(!answer(&events).is_empty(), "{provider} : pas de réponse : {events:?}");
    run.close().await;
}

/// PNG rouge de 2 × 2 pixels.
const RED_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x02,
    0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xfd, 0xd4, 0x9a, 0x73, 0x00, 0x00, 0x00, 0x10, 0x49, 0x44, 0x41,
    0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x44, 0x0c, 0x10, 0x0a, 0x00, 0x1f, 0xee, 0x03, 0xfd, 0x8b, 0x5f, 0x14,
    0xd4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Le catalogue des modèles se lit sur un serveur qui vient de démarrer : depuis OpenCode 2.4, ses plugins se
/// chargent en arrière-plan et la première lecture peut être vide.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai OpenCode installé sur le poste"]
async fn opencode_modeles() {
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let state = AppState::new(data.path()).unwrap();
    let cwd = dir.path().to_string_lossy().to_string();
    let models = session::handle(&state, "agents.models", &json!({ "provider": "opencode", "cwd": cwd }))
        .await
        .unwrap()
        .unwrap_or_else(|error| panic!("catalogue refusé : {error}"));
    let models = models.as_array().unwrap();
    assert!(!models.is_empty(), "aucun modèle OpenCode");
    assert!(models.iter().all(|model| model["id"].as_str().is_some_and(|id| id.contains('/'))));
}

/// Claude Code donne ses modèles sans en appeler un : chaque alias avec sa version, et la version exacte.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Claude Code installé sur le poste"]
async fn claude_modeles() {
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let state = AppState::new(data.path()).unwrap();
    let models = session::handle(&state, "agents.models", &json!({ "provider": "claude", "cwd": dir.path().to_string_lossy() }))
        .await
        .unwrap()
        .unwrap_or_else(|error| panic!("catalogue refusé : {error}"));
    let models = models.as_array().unwrap();
    println!("{}", serde_json::to_string_pretty(models).unwrap());
    let opus = models.iter().find(|model| model["id"] == "opus").expect("alias opus");
    let exact = opus["resolved"].as_str().expect("version de l’alias");
    assert!(models.iter().any(|model| model["id"] == exact), "{exact} se choisit");
}

macro_rules! reel {
    ($name:ident, $provider:literal, $scenario:ident) => {
        #[tokio::test(flavor = "multi_thread")]
        #[ignore = "lance le vrai CLI installé sur le poste et appelle son modèle"]
        async fn $name() {
            $scenario($provider).await;
        }
    };
}

reel!(claude_conversation, "claude", conversation);
reel!(claude_message_pendant_le_travail, "claude", steering);
reel!(claude_plan, "claude", plan);
reel!(claude_taches_de_fond, "claude", background_tasks);
reel!(claude_arret_puis_message, "claude", interrupted);
reel!(codex_arret_puis_message, "codex", interrupted);
reel!(opencode_arret_puis_message, "opencode", interrupted);
reel!(codex_conversation, "codex", conversation);
reel!(opencode_conversation, "opencode", conversation);
reel!(opencode_reprise, "opencode", resume);
reel!(codex_reprise, "codex", resume);
reel!(claude_fiche, "claude", card_in_every_mode);
reel!(codex_fiche, "codex", card_in_every_mode);
reel!(opencode_fiche, "opencode", card_in_every_mode);
reel!(claude_passage, "claude", unattended_run);
reel!(codex_passage, "codex", unattended_run);
reel!(opencode_passage, "opencode", unattended_run);
reel!(claude_skill_confie, "claude", entrusted_skill);
reel!(codex_skill_confie, "codex", entrusted_skill);
reel!(opencode_skill_confie, "opencode", entrusted_skill);
reel!(claude_sous_agent_natif, "claude", native_worker);
reel!(opencode_sous_agent_natif, "opencode", native_worker);
reel!(opencode_message_au_sous_agent, "opencode", worker_message);
reel!(claude_arret_outil, "claude", stopped_in_a_tool);
reel!(codex_arret_outil, "codex", stopped_in_a_tool);
reel!(opencode_arret_outil, "opencode", stopped_in_a_tool);
reel!(claude_espace_de_travail, "claude", workspace);
reel!(codex_espace_de_travail, "codex", workspace);
reel!(opencode_espace_de_travail, "opencode", workspace);
reel!(opencode_image, "opencode", image);
reel!(claude_image, "claude", image);
reel!(codex_image, "codex", image);

/// Essai du guide de placement : dans un espace de test neuf (jamais celui de l’utilisateur), l’agent reçoit une
/// demande de module avec les consignes d’Alfred, propose (plan, maquette, question), puis construit après « oui ».
/// L’espace reste sur le disque pour la relecture ; son chemin est imprimé.
/// `cargo test --lib agents::tests_reel::claude_suivi_de_factures -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Claude Code et son modèle, plusieurs minutes"]
async fn claude_suivi_de_factures() {
    let keep = tempfile::Builder::new().prefix("alfred-essai-factures-").tempdir().unwrap().keep();
    let data = keep.join("alfred");
    let state = AppState::new(&data).unwrap();
    let space = crate::kernel::space::Space::open_or_create(&keep.join("espace"), Some("Essai")).unwrap();
    crate::space::docs::materialize(&space).unwrap();
    let root = space.root.clone();
    state.set_space(Some(space));
    crate::entry::server::start(state.clone()).await.unwrap();
    println!("espace d’essai : {}", root.display());

    let root_text = root.to_string_lossy().to_string();
    let instructions = [
        "Tu es Alfred. Tu mets en place pages, panneaux et fonctions dans l’espace de travail de l’utilisateur.".to_string(),
        "Avant d’agir, à chaque tâche ou message qui change le travail, écris un court message (2 à 5 phrases) : ce que tu as compris, les 2 à 4 grandes étapes que tu vas faire, et ce que tu supposes ou ne feras pas. Puis pose ton plan avec l’outil de liste de tâches de ton harnais, ou avec `alfred plan` s’il n’en a pas, et mets-le à jour à chaque étape. Aux étapes importantes, une phrase pour dire où tu en es ; ne raconte pas chaque outil. Sinon, écris seulement une question quand tu es bloqué (une à la fois, avec ta recommandation), des éléments à valider, ou un compte rendu final point par point. Une idée par phrase, des phrases courtes, la voix active, pas de remplissage. Vouvoie l’utilisateur, sans jargon : tes réponses sont lues à voix haute.".to_string(),
        format!("Son espace de travail est le dossier {root_text} : pages, panneaux, fonctions et clients y sont rangés par module."),
        "Ton harnais a déjà chargé le guide de l’espace (AGENTS.md) dans ton contexte : suis-le, sans le relire.".to_string(),
        "Lis le guide de ta tâche (docs/alfred/guides/) et les sections utiles une seule fois par conversation : ce que tu as lu reste dans ton contexte d’un message à l’autre. Ne le relis que si la conversation a été résumée.".to_string(),
        "Les outils « alfred » servent à placer une page, vérifier qu’elle compile, lire ses erreurs et interroger la base.".to_string(),
        "Réponds en français.".to_string(),
        "Réponds en Markdown, sans JSON. Quand une décision de l’utilisateur est indispensable pour continuer, termine ta réponse par un unique bloc de code de langage alfred-question contenant {\"question\":\"question précise\",\"options\":[\"choix court\",\"autre choix\"]} avec zéro à quatre options, puis arrête ton tour. N’utilise ce bloc que pour une vraie question bloquante.".to_string(),
    ]
    .join("\n\n");
    let events = state.events.subscribe();
    let args = json!({ "provider": "claude", "cwd": root_text, "autonomy": "auto", "conversation": "essai-factures", "instructions": instructions });
    let opened = session::start(&state, &args, Output::Events).await.unwrap();
    let mut run = Run { state: state.clone(), events, handle: opened["handle"].as_str().unwrap().to_owned(), _data: tempfile::tempdir().unwrap() };

    let long = |run: &mut Run| {
        let mut events = std::mem::replace(&mut run.events, run.state.events.subscribe());
        let handle = run.handle.clone();
        async move {
            let mut seen = Vec::new();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(1500);
            loop {
                let event = tokio::time::timeout_at(deadline, events.recv()).await.expect("délai dépassé").unwrap();
                if event.name != "agent:event" || event.payload["session"] != handle.as_str() {
                    continue;
                }
                if event.payload["type"] == "activity" {
                    println!("  · {}", event.payload["activity"]["title"].as_str().unwrap_or_default());
                }
                let done = idle(&event.payload);
                seen.push(event.payload);
                if done {
                    return (seen, events);
                }
            }
        }
    };

    run.send("Je voudrais suivre mes factures clients : le numéro, le client, le montant, la date d’échéance, et si elle est payée ou non. J’aimerais aussi voir d’un coup d’œil celles qui sont en retard.").await;
    let (first, events) = long(&mut run).await;
    run.events = events;
    let proposal = answer(&first);
    println!("\n=== Réponse 1 ===\n{proposal}\n");

    if proposal.contains("alfred-question") {
        run.send("Oui, construis").await;
        let (second, events) = long(&mut run).await;
        run.events = events;
        println!("\n=== Réponse 2 ===\n{}\n", answer(&second));
    }
    run.close().await;
    println!("espace d’essai : {}", root.display());
}

/// Le vrai `codex app-server` dit la connexion par `account/read`, comme pour l’agent.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lance le vrai Codex, sans modèle"]
async fn codex_reel_dit_sa_connexion() {
    let program = super::resolve_program("codex").expect("Codex installé");
    let state = super::codex::logged_in(&program).await.expect("account/read");
    println!("connexion de Codex : {state:?}");
    assert!(state.is_some());
}

#[tokio::test]
#[ignore = "réel : cartes acceptées et refusées, claude"]
async fn claude_carte_decide() {
    a_card_decides("claude", true).await;
}

#[tokio::test]
#[ignore = "réel : cartes acceptées et refusées, opencode"]
async fn opencode_carte_decide() {
    a_card_decides("opencode", true).await;
}

#[tokio::test]
#[ignore = "réel : cartes acceptées et refusées sans fiche, claude"]
async fn claude_carte_decide_alfred() {
    a_card_decides("claude", false).await;
}

#[tokio::test]
#[ignore = "réel : cartes acceptées et refusées sans fiche, opencode"]
async fn opencode_carte_decide_alfred() {
    a_card_decides("opencode", false).await;
}
