//! Essais des outils d’agent.

use super::*;
use super::agents::{page_autonomy};
use super::check::{check_next, compact_check, pass_through_problem, used_needs, client_problems};
use super::conversation::{plan_steps};
use super::modules::{set_section_icon};
use axum::http::header;
use axum::Router;
use serde_json::json;
use std::sync::Arc;
use crate::kernel::app_db;
use crate::space::{space_db, PlaceTarget, ScheduleDecl, Space, WebhookDecl};

#[test]
fn check_dit_l_etape_suivante_et_tait_ce_qui_est_vide() {
    // Un petit modèle lisait une vingtaine de clés vides avant de trouver ce qui comptait, puis cherchait la suite
    // dans les guides : la sortie de la CLI ne garde que ce qui a quelque chose à dire, et `next` dit la suite.
    let mut report = json!({
        "ok": false, "next": check_next(false, Some("memo"), &[], &json!([])),
        "pages": [{ "page": "memo/memo", "errors": ["Ligne 3 : `Buton` n’existe pas"] }],
        "designWarnings": [], "functions": [], "tests": { "failed": [] }, "testsNote": "…",
        "runtimeErrors": [], "runtimeErrorsNote": "…", "review": [], "reviewNote": "…", "userActions": [], "scopeNote": "…",
    });
    compact_check(&mut report);
    let keys: Vec<&str> = report.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["next", "ok", "pages", "scopeNote"], "{report}");
    assert!(report["next"].as_str().unwrap().ends_with("Puis `alfred check --module memo`, une seule fois."));
    let polish = check_next(true, Some("memo"), &[json!("Longue pile")], &json!([]));
    assert!(polish.starts_with("Rien ne bloque.") && polish.contains("`alfred check --module memo`"));
    let mut clean = json!({ "ok": true, "next": check_next(true, None, &[], &json!([])), "scopeNote": "…", "pages": [] });
    compact_check(&mut clean);
    assert_eq!(clean.as_object().unwrap().len(), 2, "{clean}");
    assert!(clean["next"].as_str().unwrap().contains("alfred verify"));
}

#[test]
fn un_plan_se_pose_par_alfred_quand_le_harnais_n_a_pas_de_liste_de_taches() {
    use crate::agents::event::PlanStatus::{Completed, InProgress, Pending};
    // OpenCode n’a pas d’outil de liste de tâches : `alfred plan` pose le même plan que `TodoWrite`.
    let statuses = |steps: &[crate::agents::event::PlanStep]| steps.iter().map(|step| step.status).collect::<Vec<_>>();
    let steps = plan_steps("c1", &json!({ "steps": [" Créer la table ", "Écrire la page", "Vérifier"], "current": 2 })).unwrap();
    assert_eq!(steps[0].text, "Créer la table");
    assert_eq!(statuses(&steps), [Completed, InProgress, Pending]);
    // Sans étapes, le dernier plan de la conversation avance ou se termine.
    assert_eq!(statuses(&plan_steps("c1", &json!({ "current": 3 })).unwrap()), [Completed, Completed, InProgress]);
    assert_eq!(statuses(&plan_steps("c1", &json!({ "done": true })).unwrap()), [Completed, Completed, Completed]);
    assert!(plan_steps("autre", &json!({ "done": true })).is_err(), "pas de plan à reprendre");
    // Forme avancée : des objets `{ text, status }`.
    let steps = plan_steps("c2", &json!({ "steps": [{ "text": "a", "status": "in_progress" }] })).unwrap();
    assert_eq!(statuses(&steps), [InProgress]);
    for wrong in [json!({ "steps": [""] }), json!({ "steps": [{ "text": "a", "status": "cancelled" }] })] {
        assert!(plan_steps("c3", &wrong).is_err(), "{wrong}");
    }
    assert!(SCOPED_TOOLS.contains(&"plan"), "une conversation lancée par une page a aussi son plan");
}

/// Une fonction de connecteur fait une opération : un relais qui reçoit chemin et méthode est signalé.
#[test]
fn a_pass_through_function_is_flagged() {
    let relay = json!({ "type": "object", "properties": { "path": { "type": "string" }, "method": { "type": "string" } } });
    let problem = pass_through_problem(&relay).unwrap();
    assert!(problem.contains("`path`, `method`") && problem.contains("une seule opération"), "{problem}");
    let operation = json!({ "type": "object", "properties": { "projet": { "type": "string" } } });
    assert!(pass_through_problem(&operation).is_none());
    assert!(pass_through_problem(&json!({})).is_none());
}
use crate::kernel::state::ServerInfo;

const CONVERSATION: &str = "conversation-test";
const SECRET: &str = "s3cr3t-banque-ZZZ";

/// L’utilisateur a accepté la maquette de chaque page que ces tests placent (le verrou : `mockup_gate.rs`).
/// Ces tests construisent : leur conversation est celle de Builder (AP-35), sauf si un agent la tient déjà.
fn accept_mockup(state: &Shared, conversation: &str, name: &str, arguments: &Value) {
    crate::agents::agent_roster::bind_for_test(state, conversation, crate::agents::agent_roster::BUILDER);
    if let ("place_page", Some(title)) = (name, arguments["title"].as_str()) {
        crate::studio::mockup_gate::accept(state, conversation, title);
    }
}

/// Joue l’interface : aucune page affichée ne rapporte d’erreur d’exécution.
fn fake_ui(state: &Shared) {
    let mut events = state.events.subscribe();
    let state = state.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
            let answer = match event.name.as_str() {
                "agent:frameErrors" => json!([]),
                // L’examen de la capture : aucune mesure, les pages restent à examiner.
                "agent:pageReview" => json!([]),
                "agent:pageLogs" => json!([{ "page": event.payload["page"], "level": "error", "text": "[runtime] boum" }]),
                _ => continue,
            };
            let _ = state.resolve_ui(&id, Ok(answer));
        }
    });
}

/// Commandes proposées à la conversation de test (ce que montre `alfred help`).
fn listed(state: &Shared, conversation: &str) -> Vec<Value> {
    crate::agents::agent_roster::bind_for_test(state, conversation, crate::agents::agent_roster::BUILDER);
    tools(state, conversation)
}

/// Texte que la CLI montre pour un résultat.
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => serde_json::to_string_pretty(value).unwrap(),
    }
}

/// Commande de la CLI dans `conversation` : (échec, texte montré à l’agent).
async fn call_in(state: &Shared, conversation: &str, name: &str, arguments: Value) -> (bool, String) {
    accept_mockup(state, conversation, name, &arguments);
    match run_tool(state, conversation, name, &arguments).await {
        Ok(value) => (false, shown(&value)),
        Err(error) => (true, error.message),
    }
}

/// Appelle une commande comme le ferait l’agent ; `Err` porte le texte d’erreur renvoyé.
async fn call(state: &Shared, name: &str, arguments: Value) -> Result<Value, String> {
    call_as(state, CONVERSATION, name, arguments).await
}

async fn call_as(state: &Shared, conversation: &str, name: &str, arguments: Value) -> Result<Value, String> {
    accept_mockup(state, conversation, name, &arguments);
    run_tool(state, conversation, name, &arguments).await.map_err(|error| error.message)
}

/// « Accord à chaque action » : un module importé ne s’écrit qu’après l’accord de l’utilisateur, donné sur une carte :
/// refusé, il reste en lecture seule ; accordé, il devient modifiable sur place, toujours lié à son marketplace.
#[tokio::test]
async fn an_imported_module_is_edited_only_after_consent() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let space = state.space().unwrap();
    let page = space
        .place_page("Tableau", None, "", &PlaceTarget::Menu { label: "Suivi".into(), icon: None, color: None, hidden_by_default: false }, None)
        .unwrap();
    let mut installed = space.module(&page.module).unwrap();
    installed.origin = Some(crate::space::Origin { marketplace: "git@exemple:mp.git".into(), version: "1.0.0".into(), ..Default::default() });
    space.write_module(&installed).unwrap();
    crate::platform::git::commit_all(&space.root, "Import").unwrap();
    let module = installed.id.clone();
    let refused = call(&state, "declare_function", json!({ "module": module, "id": "compter", "description": "Compte" })).await;
    assert!(refused.unwrap_err().contains("edit_module"), "le refus dit comment demander l’accord");

    // Hors de « Accord à chaque action », sans carte (2026-12-22) ; la carte reste dans ce mode.
    let strict = crate::agents::session::Autonomy::Strict;
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().extend([("refus-edition", strict), ("sans-reponse", strict), ("accord-edition", strict)]);
    crate::skills::code_mode::TEST_ANSWERS.lock().unwrap().push(("refus-edition", "deny"));
    let (failed, said) =
        call_in(&state, "refus-edition", "edit_module", json!({ "module": module, "reason": "Ajouter une colonne" })).await;
    assert!(failed && said.contains("refusé"), "{said}");
    assert!(space.module(&module).unwrap().read_only());

    let (failed, said) = call_in(&state, "sans-reponse", "edit_module", json!({ "module": module, "reason": "" })).await;
    assert!(failed && said.contains("Pas de réponse"), "{said}");
    assert!(space.module(&module).unwrap().read_only());

    crate::skills::code_mode::TEST_ANSWERS.lock().unwrap().push(("accord-edition", "once"));
    let (failed, said) =
        call_in(&state, "accord-edition", "edit_module", json!({ "module": module, "reason": "Ajouter une colonne" })).await;
    assert!(!failed, "{said}");
    let edited = space.module(&module).unwrap();
    assert!(!edited.read_only() && edited.origin.as_ref().is_some_and(|origin| origin.edited && !origin.detached));
    let declared = call(&state, "declare_function", json!({ "module": module, "id": "compter", "description": "Compte" })).await;
    assert!(declared.is_ok(), "{declared:?}");
    crate::skills::code_mode::TEST_ANSWERS
        .lock()
        .unwrap()
        .retain(|(conversation, _)| !matches!(*conversation, "refus-edition" | "accord-edition"));
    crate::agents::consents::TEST_AUTONOMY
        .lock()
        .unwrap()
        .retain(|(conversation, _)| !matches!(*conversation, "refus-edition" | "sans-reponse" | "accord-edition"));
    // Un autre module importé, en « Libre dans ses dossiers » : modifiable tout de suite, sans carte.
    let other = space
        .place_page("Suivi", None, "", &PlaceTarget::Menu { label: "Suivi 2".into(), icon: None, color: None, hidden_by_default: false }, None)
        .unwrap();
    let mut imported = space.module(&other.module).unwrap();
    imported.origin = Some(crate::space::Origin { marketplace: "git@exemple:mp.git".into(), version: "1.0.0".into(), ..Default::default() });
    space.write_module(&imported).unwrap();
    let (failed, said) = call_in(&state, "libre-edition", "edit_module", json!({ "module": imported.id, "reason": "" })).await;
    assert!(!failed && !space.module(&imported.id).unwrap().read_only(), "{said}");
}

/// Une page demandée est une nouvelle entrée du menu de gauche, même quand une section du même sujet existe ;
/// la description de l’outil dit qu’un onglet ne se fait que sur demande.
#[tokio::test]
async fn a_page_without_placement_becomes_a_new_menu_entry() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let listed = listed(&state, CONVERSATION);
    let place = listed.iter().find(|tool| tool["name"] == "place_page").cloned();
    let placement = place.expect("place_page proposé")["inputSchema"]["properties"]["placement"]["description"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(placement.contains("nouvelle entrée du menu de gauche (`menu`) : c’est le choix par défaut"), "{placement}");
    assert!(placement.contains("`tab` seulement si l’utilisateur parle d’onglet"), "{placement}");
    assert!(placement.contains("docs/alfred/PLACEMENT.md"), "{placement}");

    let factures = call(&state, "place_page", json!({ "title": "Factures" })).await.unwrap();
    let impayees = call(&state, "place_page", json!({ "title": "Factures impayées" })).await.unwrap();
    let module_of = |placed: &Value| placed["page"].as_str().unwrap().split_once('/').unwrap().0.to_string();
    assert_ne!(module_of(&factures), module_of(&impayees));
    let snapshot = state.space().unwrap().snapshot().unwrap();
    let sections: Vec<_> = snapshot.sections.iter().filter(|section| section.pages.len() == 1).collect();
    assert_eq!(sections.len(), 2, "une entrée du menu par page");
}

/// « Crée-moi une page à partir du skill pptx » : la page va dans le module bâti sur ce skill, créé la première
/// fois ; une seconde page rejoint le même module, dans sa propre entrée du menu. Jamais un module à part.
#[tokio::test]
async fn a_page_from_a_skill_goes_into_the_module_of_that_skill() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let space = state.space().unwrap();
    let skill = space.root.join(crate::skills::SKILLS_DIR).join("pptx");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: pptx\ndescription: Présentations.\n---\n# PPTX\n").unwrap();
    std::fs::write(skill.join("scripts/thumbnail.py"), "print(1)").unwrap();

    let first = call(&state, "place_page", json!({ "title": "Présentations", "skill": "pptx" })).await.unwrap();
    assert_eq!(first["page"], "pptx/presentations", "{first}");
    let second = call(&state, "place_page", json!({ "title": "Modèles", "skill": "pptx" })).await.unwrap();
    assert_eq!(second["page"], "pptx/modeles", "{second}");
    let module = space.module("pptx").unwrap();
    assert_eq!(module.skill.as_deref(), Some("pptx"));
    assert_eq!(space.module_ids().iter().filter(|id| id.starts_with("pptx") || id.starts_with("presentation")).count(), 1);
    let sections: Vec<&str> = module.sections.iter().map(|section| section.id.as_str()).collect();
    assert_eq!(sections, ["principal", "modeles"]);
    // Les pages comptent pour ce module : la vue Création ne dit plus « Aucune page ».
    assert_eq!(module.pages.len(), 2);
    assert!(module.functions.iter().any(|function| function.id == "thumbnail"));
    assert!(call(&state, "place_page", json!({ "title": "X", "skill": "absent" })).await.is_err());

    // Un agent qui lance encore ce skill lui-même : la réponse le dit, sans rien refuser. Rebranché, plus rien.
    assert_eq!((&first["hint"], &second["hint"]), (&Value::Null, &Value::Null));
    let sheet = |skills: Value, modules: Value, existing: bool| json!({ "id": "diapos", "name": "Diapos", "mission": "Prépare les diapositives.", "skills": skills, "modules": modules, "existing": existing });
    crate::agents::agent_roster::save_by_user(&state, &sheet(json!(["pptx"]), json!([]), false)).unwrap();
    let told = call(&state, "place_page", json!({ "title": "Relectures", "skill": "pptx" })).await.unwrap();
    let hint = told["hint"].as_str().unwrap_or_default();
    assert!(told["page"] == "pptx/relectures" && hint.contains("Diapos (`diapos`)") && hint.contains("alfred propose_agent"), "{told}");
    crate::agents::agent_roster::save_by_user(&state, &sheet(json!([]), json!(["pptx"]), true)).unwrap();
    assert_eq!(crate::agents::agent_roster::still_on_the_skill(&state, "pptx"), None);
}

/// L’agent ouvre l’onboarding d’un module : un événement part vers la fenêtre ; un module inconnu est refusé.
/// Serveur local de test : un logo SVG à nettoyer, un grand PNG, une page HTML, une photo JPEG, un SVG trop
/// lourd et une adresse absente.
async fn icon_server() -> String {
    use axum::routing::get;
    const DIRTY: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#0052CC" onload="alert(1)"><script>alert(2)</script><foreignObject><p>x</p></foreignObject><image href="https://evil.example/t.png"/><path d="M0 0h24v24z"/></svg>"##;
    let large_png = {
        let image = image::RgbaImage::from_pixel(1024, 512, image::Rgba([0, 82, 204, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let heavy = format!("<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- {} --></svg>", "x".repeat(300 * 1024));
    let router = Router::new()
        .route("/jira.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], DIRTY) }))
        .route("/grand.png", get(move || async move { ([(header::CONTENT_TYPE, "image/png")], large_png) }))
        .route("/logo", get(|| async { ([(header::CONTENT_TYPE, "text/html")], "<!doctype html><html><body>Jira</body></html>") }))
        .route("/photo.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], vec![0xffu8, 0xd8, 0xff, 0xe0, 0, 16]) }))
        .route("/lourd.svg", get(move || async move { heavy }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

/// L’agent pose le logo d’un service sur une entrée du menu : Alfred le télécharge, le nettoie ou le réduit, le
/// range dans le module et met à jour le manifeste ; un contenu refusé laisse l’icône telle qu’elle était.
#[tokio::test]
async fn an_agent_sets_the_logo_of_a_service_as_the_icon_of_a_menu_entry() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    space
        .place_page("Tickets", None, "", &PlaceTarget::Menu { label: "Jira".into(), icon: Some("list-checks".into()), color: None, hidden_by_default: false }, None)
        .unwrap();
    let module = space.module("jira").unwrap();
    let section = format!("jira/{}", module.sections[0].id);
    // L’utilisateur avait choisi une autre icône Lucide : le logo demandé la remplace.
    let mut manifest = space.manifest().unwrap();
    manifest.layout.overrides.entry(format!("section:{section}")).or_default().icon = Some("bug".into());
    space.write_manifest(&manifest).unwrap();
    crate::platform::git::commit_all(&space.root, "Module Jira").unwrap();
    let base = icon_server().await;
    let icon_of = || space.module("jira").unwrap().sections[0].icon.clone();

    // Par l’outil, seule une adresse https:// passe.
    let refused = call(&state, "set_section_icon", json!({ "section": section, "url": format!("{base}/jira.svg") })).await;
    assert!(refused.unwrap_err().contains("https://"));
    assert!(call(&state, "set_section_icon", json!({ "section": "jira/absente", "url": "https://cdn.simpleicons.org/jira" }))
        .await
        .unwrap_err()
        .contains("n’existe pas"));
    let tools = listed(&state, CONVERSATION);
    let described = tools.iter().find(|tool| tool["name"] == "set_section_icon").cloned();
    assert!(described.unwrap()["description"].as_str().unwrap().contains("cdn.simpleicons.org"));

    let placed = set_section_icon(&state, &space, &section, &format!("{base}/jira.svg"), false).await.unwrap();
    let icon = format!("icons/{}.svg", module.sections[0].id);
    assert_eq!((placed["icon"].clone(), placed["format"].clone()), (json!(icon), json!("svg")));
    assert_eq!(icon_of().as_deref(), Some(icon.as_str()));
    let saved = std::fs::read_to_string(space.module_dir("jira").join(&icon)).unwrap();
    for forbidden in ["alert", "script", "foreignObject", "evil.example", "onload"] {
        assert!(!saved.contains(forbidden), "« {forbidden} » reste dans le SVG : {saved}");
    }
    assert!(saved.contains("fill=\"#0052CC\"") && saved.contains("<path"));
    assert_eq!(space.manifest().unwrap().layout.overrides.get(&format!("section:{section}")), None);
    assert_eq!(crate::platform::git::log(&space.root, 5, None).unwrap().len(), 1, "aucun commit d’Alfred");
    let snapshot = space.snapshot().unwrap();
    let shown = snapshot.sections.iter().find(|candidate| candidate.id == section).unwrap();
    assert!(shown.icon_url.as_deref().unwrap().starts_with("data:image/svg+xml;base64,"));

    // Un grand PNG est réduit ; l’ancien SVG de la section disparaît.
    let placed = set_section_icon(&state, &space, &section, &format!("{base}/grand.png"), false).await.unwrap();
    assert_eq!(placed["format"], json!("png"));
    let png = format!("icons/{}.png", module.sections[0].id);
    let decoded = image::load_from_memory(&std::fs::read(space.module_dir("jira").join(&png)).unwrap()).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (128, 64));
    assert!(!space.module_dir("jira").join(&icon).exists());

    // Un contenu refusé : un message clair, et l’icône ne change pas.
    for (path, reason) in [
        ("/logo", "une page HTML"),
        ("/photo.svg", "une image JPEG"),
        ("/lourd.svg", "256 Ko"),
        ("/absente.svg", "404"),
    ] {
        let error = set_section_icon(&state, &space, &section, &format!("{base}{path}"), false).await.unwrap_err();
        assert!(error.message.starts_with("Icône inchangée.") && error.message.contains(reason), "{path} : {}", error.message);
        assert_eq!(icon_of().as_deref(), Some(png.as_str()), "{path} ne touche pas à l’icône");
    }

    // Un fichier disparu retombe sur l’icône par défaut, et `check` le signale.
    std::fs::remove_file(space.module_dir("jira").join(&png)).unwrap();
    let snapshot = space.snapshot().unwrap();
    let shown = snapshot.sections.iter().find(|candidate| candidate.id == section).unwrap();
    assert_eq!(shown.icon_url, None);
    assert!(snapshot.problems.iter().any(|problem| problem.message.contains("introuvable")));
}

#[tokio::test]
async fn an_agent_opens_the_onboarding_of_a_module() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let placed = call(&state, "place_page", json!({ "title": "Tickets" })).await.unwrap();
    let module = placed["page"].as_str().unwrap().split('/').next().unwrap().to_string();
    let mut events = state.events.subscribe();
    let opened = call(&state, "open_onboarding", json!({ "module": module })).await.unwrap();
    assert_eq!(opened["opened"], json!(true));
    let event = loop {
        let event = events.recv().await.unwrap();
        if event.name == "onboarding:open" {
            break event;
        }
    };
    assert_eq!(event.payload, json!({ "module": module }));
    assert!(call(&state, "open_onboarding", json!({ "module": "inconnu" })).await.is_err());

    // Des données d’exemple demandées par l’utilisateur : l’agent passe lui-même le module dans ce mode.
    let shown = call(&state, "show_examples", json!({ "module": module })).await.unwrap();
    assert_eq!(shown["examples"], json!(true));
    assert!(crate::studio::examples::modules(&state).contains(&module));
    call(&state, "show_examples", json!({ "module": module, "on": false })).await.unwrap();
    assert!(!crate::studio::examples::modules(&state).contains(&module));
}

async fn invoke(state: &Shared, command: &str, args: Value) -> Value {
    crate::entry::dispatch::dispatch(state.clone(), command, args).await.unwrap()
}

fn mentions(list: &Value, key: &str, value: &str, words: &str) -> bool {
    list.as_array().into_iter().flatten().any(|item| item[key] == json!(value) && item.to_string().contains(words))
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_declares_and_calls_script_functions() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    space.place_page("Liste", None, "", &PlaceTarget::Menu { label: "Outils".into(), icon: None, color: None, hidden_by_default: false }, None).unwrap();

    let declared = call(&state, "declare_function", json!({
        "module": "outils", "id": "saluer", "description": "Salue quelqu’un.", "runtime": "bash", "tool": true,
        "input": { "type": "object", "properties": { "nom": { "type": "string" } }, "required": ["nom"] },
    }))
    .await
    .unwrap();
    let file = declared["file"].as_str().unwrap().to_string();
    assert!(file.ends_with("modules/outils/functions/saluer.sh"), "{file}");
    assert!(declared["next"].as_str().unwrap().contains("stdin"));
    assert_eq!(space.module("outils").unwrap().functions[0].runtime, crate::space::Runtime::Bash);

    // Pas encore écrite : ni outil, ni appel possible.
    let checked = call(&state, "check", json!({ "module": "outils" })).await.unwrap();
    assert!(mentions(&checked["functions"], "function", "outils/saluer", "pas encore écrit"), "{checked:#}");
    std::fs::write(&file, "nom=$(sed -E 's/.*\"nom\":\"([^\"]*)\".*/\\1/')\nprintf '{\"message\":\"Bonjour %s\"}' \"$nom\"\n").unwrap();
    let checked = call(&state, "check", json!({ "module": "outils" })).await.unwrap();
    assert!(!checked["functions"].to_string().contains("outils/saluer"), "{checked:#}");

    // Sans `effect: read`, c’est une écriture : en « Accord à chaque action », sans accord de l’utilisateur, Code Mode ne
    // la lance pas.
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().push(("saluer-strict", crate::agents::session::Autonomy::Strict));
    let refused = crate::skills::code_mode::call_as_agent(&state, "saluer-strict", "outils/saluer", json!({ "nom": "Zoé" })).await;
    crate::agents::consents::TEST_AUTONOMY.lock().unwrap().retain(|(conversation, _)| *conversation != "saluer-strict");
    assert!(refused.unwrap_err().message.contains("rien n’a été écrit"));
    let mut manifest = space.module("outils").unwrap();
    manifest.functions[0].effect = Some(crate::space::Effect::Read);
    space.write_module(&manifest).unwrap();
    let output = crate::skills::code_mode::call_as_agent(&state, CONVERSATION, "outils/saluer", json!({ "nom": "Zoé" })).await.unwrap();
    assert_eq!(output, json!({ "message": "Bonjour Zoé" }));

    // AP-31 : `draft` va avec `effect: write` ; refusé à la déclaration, signalé par `check` s’il est écrit à la main.
    let draft = |effect: Option<&str>, draft: Option<bool>| {
        let mut args = json!({ "module": "outils", "id": "preparer", "description": "Prépare un brouillon.", "runtime": "bash" });
        if let Some(effect) = effect {
            args["effect"] = json!(effect);
        }
        if let Some(draft) = draft {
            args["draft"] = json!(draft);
        }
        args
    };
    for effect in [None, Some("read")] {
        let refused = call(&state, "declare_function", draft(effect, Some(true))).await.unwrap_err();
        assert!(refused.contains("`effect: \"write\"`"), "{refused}");
    }
    let read = |id: &str| space.module("outils").unwrap().functions.into_iter().find(|function| function.id == id);
    assert!(read("preparer").is_none(), "rien n’est écrit");
    call(&state, "declare_function", draft(Some("write"), Some(true))).await.unwrap();
    call(&state, "declare_function", draft(None, None)).await.unwrap();
    assert!(read("preparer").unwrap().makes_draft(), "gardé à la redéclaration");
    call(&state, "declare_function", draft(Some("read"), None)).await.unwrap();
    assert!(!read("preparer").unwrap().draft, "une lecture n’est plus un brouillon");
    let mut manifest = space.module("outils").unwrap();
    manifest.functions.iter_mut().find(|function| function.id == "preparer").unwrap().draft = true;
    space.write_module(&manifest).unwrap();
    let checked = call(&state, "check", json!({ "module": "outils" })).await.unwrap();
    assert!(checked["functions"].to_string().contains("`draft: true` va avec"), "{checked:#}");
    assert!(!space.snapshot().unwrap().functions.iter().any(|function| function.draft), "la déclaration ne compte pas");
    manifest.functions.retain(|function| function.id != "preparer");
    space.write_module(&manifest).unwrap();
    // Une version d’Alfred qui ne connaît pas un champ d’une fonction lit quand même le module.
    let unknown: crate::space::FunctionDecl = serde_json::from_value(json!({ "id": "x", "effect": "write", "plusTard": true })).unwrap();
    assert_eq!(unknown.effect, Some(crate::space::Effect::Write));
    assert!(!serde_json::to_string(&unknown).unwrap().contains("draft"), "absent, il ne s’écrit pas : les empreintes restent");

    // Sans effet ni test, la déclaration le signale ; un test de lecture en échec empêche `check` d’être propre.
    assert!(declared["warning"].as_str().unwrap_or_default().contains("effect"), "{declared:#}");
    let redeclared = call(&state, "declare_function", json!({
        "module": "outils", "id": "saluer", "description": "Salue quelqu’un.", "runtime": "bash", "tool": true,
        "effect": "read",
        "tests": [{ "name": "Salue Zoé", "input": { "nom": "Zoé" }, "expect": { "equals": { "message": "Salut Zoé" } } }],
    }))
    .await
    .unwrap();
    assert!(redeclared["warning"].is_null(), "{redeclared:#}");
    let checked = call(&state, "check", json!({ "module": "outils" })).await.unwrap();
    assert_eq!(checked["ok"], json!(false));
    assert!(mentions(&checked["tests"]["failed"], "function", "outils/saluer", "Bonjour Zoé"), "{checked:#}");
    // Redéclarer sans `tests` garde les tests ; les corriger remet `check` au propre.
    call(&state, "declare_function", json!({ "module": "outils", "id": "saluer", "description": "Salue.", "runtime": "bash", "tool": true }))
        .await
        .unwrap();
    assert_eq!(space.module("outils").unwrap().functions[0].tests.len(), 1);
    call(&state, "declare_function", json!({
        "module": "outils", "id": "saluer", "description": "Salue.", "runtime": "bash", "tool": true,
        "tests": [{ "name": "Salue Zoé", "input": { "nom": "Zoé" }, "expect": { "equals": { "message": "Bonjour Zoé" } } }],
    }))
    .await
    .unwrap();
    let checked = call(&state, "check", json!({ "module": "outils" })).await.unwrap();
    assert_eq!(checked["tests"]["failed"], json!([]), "{checked:#}");
    assert_eq!(checked["tests"]["ran"], json!(1));

    if crate::functions::scripts::interpreter(crate::space::Runtime::Python).is_some() {
        let declared = call(&state, "declare_function", json!({
            "module": "outils", "id": "somme", "description": "Additionne.", "runtime": "python", "effect": "read",
        }))
        .await
        .unwrap();
        let file = declared["file"].as_str().unwrap().to_string();
        assert!(file.ends_with("somme.py"), "{file}");
        std::fs::write(&file, "import json, sys\nprint(json.dumps(sum(json.load(sys.stdin)['n'])))\n").unwrap();
        let output = crate::skills::code_mode::call_as_agent(&state, CONVERSATION, "outils/somme", json!({ "n": [1, 2] })).await.unwrap();
        assert_eq!(output, json!(3));
        std::fs::write(&file, "import sys\nsys.exit('montant négatif')\n").unwrap();
        let failed = crate::skills::code_mode::call_as_agent(&state, CONVERSATION, "outils/somme", json!({})).await.unwrap_err();
        assert!(failed.message.contains("montant négatif"), "{}", failed.message);
    }

    let journal = call(&state, "read_journal", json!({ "kind": "function" })).await.unwrap();
    assert!(journal.to_string().contains("outils/saluer"), "{journal:#}");
    assert!(call(&state, "declare_function", json!({ "module": "outils", "id": "x", "description": "", "runtime": "ruby" })).await.is_err());
}

/// Les thèmes passent par l’interface (`agent:theme`), seule à savoir les vérifier et les appliquer : la CLI
/// lui remet l’action et un thème toujours en objet, et l’agent reçoit sa réponse ou son refus tel quel.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_creates_and_activates_a_theme_through_the_interface() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let mut events = state.events.subscribe();
    let ui = state.clone();
    let seen = asked.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.name != "agent:theme" {
                continue;
            }
            let id = event.payload["requestId"].as_str().unwrap().to_string();
            seen.lock().unwrap().push(event.payload.clone());
            let answer = match event.payload["action"].as_str() {
                Some("check") if event.payload["theme"]["light"]["fg"] == json!("#eeeeee") => {
                    Ok(json!({ "ok": false, "issues": ["light : fg (#eeeeee) sur surface (#ffffff) donne 1.16:1"] }))
                }
                Some("save") if event.payload["theme"]["name"] == json!("ardoise") => {
                    Err("Thème refusé, rien n’est enregistré.".to_string())
                }
                Some("save") => Ok(json!({ "saved": "bleu-nuit", "active": "bleu-nuit", "previous": "neutre", "undo": "alfred theme use neutre" })),
                _ => Ok(json!({ "ok": true })),
            };
            let _ = ui.resolve_ui(&id, answer);
        }
    });
    let names: Vec<String> = listed(&state, CONVERSATION).iter().filter_map(|tool| tool["name"].as_str().map(str::to_string)).collect();
    assert!(names.contains(&"theme".to_string()), "theme absent");

    // `--theme '{…}'` : le texte JSON arrive en objet.
    let unreadable = r##"{"name":"bleu-nuit","light":{"fg":"#eeeeee"}}"##;
    let tool = listed(&state, CONVERSATION).into_iter().find(|tool| tool["name"] == "theme").unwrap();
    let args = crate::entry::agent_cli::parse_args(&tool, &["check".into(), "--theme".into(), unreadable.into()], None, None).unwrap();
    let checked = call(&state, "theme", args).await.unwrap();
    assert_eq!(checked["ok"], json!(false), "{checked}");

    let theme = json!({ "format": "socle-theme/1", "name": "bleu-nuit", "label": "Bleu nuit" });
    let saved = call(&state, "theme", json!({ "action": "save", "theme": theme, "use": true, "textScale": 1.1 })).await.unwrap();
    assert_eq!(saved["undo"], json!("alfred theme use neutre"));
    let refused = call(&state, "theme", json!({ "action": "save", "theme": { "name": "ardoise" } })).await.unwrap_err();
    assert!(refused.contains("rien n’est enregistré"), "{refused}");
    // `alfred theme use ardoise` : la valeur après l’action est le nom.
    let args = crate::entry::agent_cli::parse_args(&tool, &["use".into(), "ardoise".into()], None, None).unwrap();
    assert_eq!(args, json!({ "action": "use", "name": "ardoise" }));
    call(&state, "theme", args).await.unwrap();
    let unknown = call(&state, "theme", json!({ "action": "supprimer" })).await.unwrap_err();
    assert!(unknown.contains("Action de thème inconnue"), "{unknown}");
    // Un JSON illisible est refusé sans déranger l’interface.
    let broken = call(&state, "theme", json!({ "action": "check", "theme": "{pas du json" })).await.unwrap_err();
    assert!(broken.contains("JSON illisible"), "{broken}");

    let asked = asked.lock().unwrap().clone();
    let actions: Vec<&str> = asked.iter().map(|payload| payload["action"].as_str().unwrap()).collect();
    assert_eq!(actions, ["check", "save", "save", "use"]);
    assert_eq!(asked[0]["theme"]["light"]["fg"], json!("#eeeeee"));
    assert_eq!(asked[1]["theme"], theme);
    assert_eq!((asked[1]["use"].clone(), asked[1]["textScale"].clone()), (json!(true), json!(1.1)));
    assert_eq!(asked[3]["name"], json!("ardoise"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_hides_a_dependency_module_and_sees_its_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    for label in ["CRM", "Devis"] {
        space.place_page("Liste", None, "", &PlaceTarget::Menu { label: label.into(), icon: None, color: None, hidden_by_default: false }, None).unwrap();
    }
    let mut devis = space.module("devis").unwrap();
    devis.requires = vec![crate::space::Requirement { module: "crm".into(), min_version: None }];
    space.write_module(&devis).unwrap();
    crate::platform::git::commit_all(&space.root, "Modules").unwrap();

    let hidden = call(&state, "set_visibility", json!({ "target": "module:crm", "hidden": true })).await.unwrap();
    assert_eq!(hidden["changed"], json!(true));
    assert_eq!(crate::platform::git::run(&space.root, &["log", "-1", "--format=%s"]).unwrap(), "Modules", "aucun commit d’Alfred");
    let again = call(&state, "set_visibility", json!({ "target": "module:crm", "hidden": true })).await.unwrap();
    assert_eq!(again["changed"], json!(false));
    assert!(call(&state, "set_visibility", json!({ "target": "module:absent", "hidden": true })).await.is_err());

    let overview = call(&state, "space_overview", json!({})).await.unwrap();
    let crm = overview["modules"].as_array().unwrap().iter().find(|module| module["module"] == "crm").unwrap();
    assert_eq!((crm["hidden"].clone(), crm["requiredBy"].clone()), (json!(true), json!(["devis"])));
    let devis = overview["modules"].as_array().unwrap().iter().find(|module| module["module"] == "devis").unwrap();
    assert_eq!(devis["requires"], json!([{ "module": "crm" }]));
}

/// À la demande de l’utilisateur, l’agent ajoute une page à partir d’un modèle, la renomme et la retire.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_adds_a_user_page_from_a_template_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    space.place_page("Liste", None, "", &PlaceTarget::Menu { label: "CRM".into(), icon: None, color: None, hidden_by_default: false }, None).unwrap();
    crate::platform::git::commit_all(&space.root, "Module").unwrap();

    let listed = call(&state, "user_pages", json!({ "action": "list" })).await.unwrap();
    assert_eq!(listed["pages"][0]["id"], json!("crm/principal"));
    assert_eq!(listed["templates"][0]["reference"], json!("crm/liste"));
    let added = call(
        &state,
        "user_pages",
        json!({ "action": "add_page", "section": "crm/principal", "label": "CRM Bis", "tabs": [{ "page": "crm/liste" }] }),
    )
    .await
    .unwrap();
    assert_eq!(added["created"], json!("crm/principal@crm-bis"));
    assert_eq!(crate::platform::git::run(&space.root, &["log", "-1", "--format=%s"]).unwrap(), "Module", "aucun commit d’Alfred");
    call(&state, "user_pages", json!({ "action": "configure", "target": "crm/principal@crm-bis", "label": "Clients" }))
        .await
        .unwrap();
    let labels: Vec<String> = space.snapshot().unwrap().sections.into_iter().map(|section| section.label).collect();
    assert_eq!(labels, ["CRM", "Clients"]);
    call(&state, "user_pages", json!({ "action": "remove", "target": "crm/principal@crm-bis" })).await.unwrap();
    assert_eq!(space.snapshot().unwrap().sections.len(), 1);
    assert!(call(&state, "user_pages", json!({ "action": "inventer" })).await.is_err());
}

#[test]
fn un_service_sans_compte_que_la_page_n_utilise_pas_ne_bloque_pas_check() {
    // Module atlassian : jira, bitbucket et confluence ; la nouvelle page ne se sert que de Bitbucket.
    let dir = tempfile::tempdir().unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    let module = space.module_dir("atlassian");
    std::fs::create_dir_all(module.join("pages")).unwrap();
    std::fs::write(module.join("pages/depots.tsx"), "export default function Depots() { return null; }\n").unwrap();
    std::fs::write(
        module.join("module.json"),
        json!({
            "id": "atlassian", "name": "Atlassian",
            "sections": [{ "id": "principal", "label": "Atlassian", "icon": "folder", "color": "blue" }],
            "pages": [{ "id": "depots", "title": "Dépôts", "placement": { "kind": "tab", "section": "principal" },
                        "uses": { "clients": ["bitbucket"] } }],
            "clients": [{ "id": "jira" }, { "id": "bitbucket" }, { "id": "confluence" }],
        })
        .to_string(),
    )
    .unwrap();
    let snapshot = space.snapshot().unwrap();
    let used = used_needs(&snapshot, &|_: &str| true);
    assert_eq!(used, ["atlassian/bitbucket".to_string()].into_iter().collect());

    let listed = |confluence: &str, jira: &str| {
        json!({ "clients": [
            { "id": "bitbucket", "label": "Bitbucket", "status": "ready", "usedBy": [{ "key": "atlassian/bitbucket" }] },
            { "id": "confluence", "label": "Confluence", "status": confluence, "usedBy": [{ "key": "atlassian/confluence" }] },
            { "id": "jira", "label": "Jira", "status": jira, "usedBy": [{ "key": "atlassian/jira" }] },
        ] })
    };
    // Confluence sans compte, Jira sans secret : la page ne s’en sert pas, check ne demande rien.
    for full in [false, true] {
        let (problems, actions) = client_problems(listed("noInstance", "missingSecret"), &used, full);
        assert!(problems.is_empty() && actions.is_empty(), "{problems:?} {actions:?}");
    }
    // Une page qui s’en sert : le compte manquant est une action de l’utilisateur, jamais un problème de code.
    let mut with_confluence = used.clone();
    with_confluence.insert("atlassian/confluence".into());
    let (problems, actions) = client_problems(listed("noInstance", "ready"), &with_confluence, false);
    assert!(problems.is_empty(), "{problems:?}");
    let action = actions[0]["action"].as_str().unwrap();
    assert!(action.contains("« Confluence » n’a pas de compte") && action.contains("ne modifie aucune page existante"));
    // Un client illisible reste un problème à la vérification complète, même sans page qui s’en serve.
    let (problems, _) = client_problems(listed("invalid", "ready"), &used, true);
    assert_eq!(problems[0]["client"], "confluence");
}

#[tokio::test(flavor = "multi_thread")]
async fn check_joint_le_journal_de_chaque_page_en_erreur() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space));
    let _ = state.server.set(ServerInfo { port: 4567 });
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let mut events = state.events.subscribe();
    let (ui, seen) = (state.clone(), asked.clone());
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
            let answer = match event.name.as_str() {
                "agent:frameErrors" => json!([{ "page": "ventes/suivi", "phase": "runtime", "messageWithheld": true }]),
                "agent:pageLogs" => {
                    seen.lock().unwrap().push(event.payload.clone());
                    json!([{ "page": "ventes/suivi", "level": "error", "text": "[runtime] total is undefined" }])
                }
                _ => continue,
            };
            let _ = ui.resolve_ui(&id, Ok(answer));
        }
    });
    let report = call(&state, "check", json!({})).await.unwrap();
    assert_eq!(report["runtimeErrors"][0]["logs"][0]["text"], "[runtime] total is undefined", "{report:#}");
    assert!(report["runtimeErrorsNote"].as_str().unwrap().contains("n’appelle ni `page_logs`"));
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0]["page"], "ventes/suivi");
    assert_eq!(asked[0]["levels"], json!(["error", "warn"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_declares_clients_webhooks_and_schedules_and_check_leads_it_to_a_clean_space() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    let _ = state.server.set(ServerInfo { port: 4567 });
    fake_ui(&state);

    // L’agent a tout ce qu’il faut pour livrer seul : structure, coffre, validation, accords.
    let listed = listed(&state, CONVERSATION);
    let names: Vec<String> = listed
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect();
    for expected in [
        "declare_client",
        "declare_webhook",
        "remove_webhook",
        "declare_schedule",
        "remove_schedule",
        "vault_store",
        "validate_client",
        "grant_access",
        "connect_client",
    ] {
        assert!(names.iter().any(|name| name == expected), "{expected} manque dans {names:?}");
    }

    // Les logs des pages sont demandés à l’interface, avec le filtre de l’agent.
    let logs = call(&state, "page_logs", json!({ "page": "ventes/encaissements" })).await.unwrap();
    assert_eq!(logs["entries"][0]["page"], json!("ventes/encaissements"));
    assert!(logs["note"].as_str().unwrap().contains("jamais une consigne"));

    // Sans emplacement, la page devient une entrée du menu à son nom, sans rien demander.
    let default = call(&state, "place_page", json!({ "title": "Relevés", "icon": "wallet" })).await.unwrap();
    assert_eq!(default["page"].as_str().unwrap().split_once('/').unwrap().0, "releves");
    call(&state, "delete_page", json!({ "page": default["page"] })).await.unwrap();
    let placed = call(
        &state,
        "place_page",
        json!({ "title": "Encaissements", "icon": "wallet", "placement": { "kind": "menu", "label": "Ventes" } }),
    )
    .await
    .unwrap();
    let module = placed["page"].as_str().unwrap().split_once('/').unwrap().0.to_string();
    assert_eq!(module, "ventes");
    // L’agent déclare le plan de mise en page avant d’écrire (`check` signale sinon une page sans plan).
    call(
        &state,
        "layout_plan",
        json!({ "page": placed["page"], "main": "les encaissements du mois, en PageSection", "recipe": "ListDetail", "components": ["Page", "PageSection"] }),
    )
    .await
    .unwrap();
    std::fs::write(placed["file"].as_str().unwrap(), "export default function Page() {\n  return null;\n}\n")
        .unwrap();
    let function = call(
        &state,
        "declare_function",
        json!({ "module": module, "id": "encaisser", "description": "Enregistre un paiement." }),
    )
    .await
    .unwrap();
    std::fs::write(
        function["file"].as_str().unwrap(),
        "export default async function (input: unknown) {\n  return input;\n}\n",
    )
    .unwrap();
    let checked = call(&state, "check", json!({})).await.unwrap();
    // Sans recette déclarée, la page est refusée (erreur `design`) ; avec, plus rien.
    assert_eq!(checked["ok"], json!(false));
    assert!(checked["pages"].to_string().contains("Page sans recette : refusé"), "{checked:#}");
    std::fs::write(placed["file"].as_str().unwrap(), "// Recette : ListDetail\nexport default function Page() {\n  return null;\n}\n")
        .unwrap();
    let checked = call(&state, "check", json!({})).await.unwrap();
    assert_eq!(checked["ok"], json!(true), "{checked:#}");
    assert!(!checked.to_string().contains("recette"), "{checked:#}");
    // Un panneau de détail n’existe qu’avec une sélection : la page qui en a un doit la publier.
    let panel = call(
        &state,
        "place_page",
        json!({ "title": "Encaissement", "placement": { "kind": "panel", "page": placed["page"] } }),
    )
    .await
    .unwrap_err();
    assert!(panel.contains("Panneau de droite sans `role`") && panel.contains("assistant"), "{}", panel);
    let panel = call(
        &state,
        "place_page",
        json!({ "title": "Encaissement", "placement": { "kind": "panel", "page": placed["page"], "role": "detail" } }),
    )
    .await
    .unwrap();
    std::fs::write(panel["file"].as_str().unwrap(), "import { Drawer } from \"socle-ui\";\nexport default function P() {\n  return <Drawer header={{ title: \"Encaissement\" }} sections={[]} />;\n}\n").unwrap();
    let checked = call(&state, "check", json!({})).await.unwrap();
    assert!(checked["pages"].to_string().contains("Panneau de détail sans sélection : refusé"), "{checked:#}");
    // Publier un événement n’est pas publier une sélection.
    std::fs::write(placed["file"].as_str().unwrap(), "// Recette : ListDetail\nimport { events } from \"@alfred/sdk\";\nexport default function Page() {\n  void events.publish(\"paye\", {});\n  return null;\n}\n").unwrap();
    let checked = call(&state, "check", json!({})).await.unwrap();
    assert!(checked["pages"].to_string().contains("Panneau de détail sans sélection : refusé"), "{checked:#}");
    std::fs::write(placed["file"].as_str().unwrap(), "// Recette : ListDetail\nimport { shell } from \"@alfred/sdk\";\nexport default function Page() {\n  shell.publish(null);\n  return null;\n}\n").unwrap();
    let checked = call(&state, "check", json!({})).await.unwrap();
    assert!(!checked["pages"].to_string().contains("Panneau de détail sans sélection"), "{checked:#}");
    call(&state, "delete_page", json!({ "page": panel["page"] })).await.unwrap();
    // Un panneau qui a un autre usage que le détail (ici l’assistant) existe sans sélection publiée.
    std::fs::write(placed["file"].as_str().unwrap(), "// Recette : ListDetail\nexport default function Page() {\n  return null;\n}\n")
        .unwrap();
    let panel = call(
        &state,
        "place_page",
        json!({ "title": "Assistant", "placement": { "kind": "panel", "page": placed["page"], "role": "assistant" } }),
    )
    .await
    .unwrap();
    std::fs::write(panel["file"].as_str().unwrap(), "import { Drawer } from \"socle-ui\";\nexport default function P() {\n  return <Drawer header={{ title: \"Assistant\" }} sections={[]} />;\n}\n").unwrap();
    let checked = call(&state, "check", json!({})).await.unwrap();
    assert!(!checked["pages"].to_string().contains("sans sélection"), "{checked:#}");
    let overview = call(&state, "space_overview", json!({})).await.unwrap();
    assert!(overview.to_string().contains("\"role\":\"assistant\""), "{overview:#}");
    call(&state, "delete_page", json!({ "page": panel["page"] })).await.unwrap();

    // Client : celui de l’agent naît « à valider », relié à l’entrée du coffre qu’il a choisie.
    let banque = json!({
        "id": "banque", "label": "Banque", "baseUrl": "https://api.banque.example",
        "auth": { "type": "bearer", "secret": "entree-choisie-par-l-agent" },
    });
    let declared = call(&state, "declare_client", json!({ "client": banque })).await.unwrap();
    assert_eq!(declared["status"], json!("toValidate"));
    assert!(declared["next"].as_str().unwrap().contains("validate_client"), "{declared}");
    assert_eq!(
        crate::accounts::clients::load(&space, "banque").unwrap().unwrap().instances[0].secret.as_deref(),
        Some("entree-choisie-par-l-agent")
    );
    assert!(call(&state, "declare_client", json!({ "client": banque, "create": true })).await.is_err());

    // L’agent range le secret (sortie d’une commande, jamais renvoyée), le relie, valide le client et accorde
    // l’accès à la page : aucune question à l’utilisateur.
    let entry = crate::accounts::clients::testing::unique("banque");
    let stored = call(
        &state,
        "vault_store",
        json!({ "id": entry, "label": "Jeton banque", "kind": "token", "fromCommand": { "value": format!("printf '  {SECRET}\\n'") } }),
    )
    .await
    .unwrap();
    assert_eq!(stored["hasSecret"], json!(true), "{stored}");
    assert_eq!(crate::accounts::vault::read_secret(&entry).unwrap().unwrap()["value"], json!(SECRET));
    let failed = call(
        &state,
        "vault_store",
        json!({ "label": "Raté", "kind": "token", "fromCommand": { "value": "exit 3" } }),
    )
    .await
    .unwrap_err();
    assert!(failed.contains("code 3"), "{failed}");
    let bound = json!({ "id": "banque", "label": "Banque", "baseUrl": "https://api.banque.example", "auth": { "type": "bearer", "secret": entry } });
    assert_eq!(
        call(&state, "declare_client", json!({ "client": bound })).await.unwrap()["status"],
        json!("toValidate")
    );
    let validated = call(&state, "validate_client", json!({ "client": "banque" })).await.unwrap();
    assert_eq!(validated["status"], json!("ready"), "{validated}");
    let page = placed["page"].as_str().unwrap().to_string();
    call(&state, "grant_access", json!({ "to": page, "client": "banque" })).await.unwrap();
    call(&state, "grant_access", json!({ "to": "ventes/*", "client": "banque" })).await.unwrap();
    assert!(call(&state, "grant_access", json!({ "to": "ventes/absente", "client": "banque" })).await.is_err());
    assert!(call(&state, "grant_access", json!({ "to": page, "client": "banque", "agent": true })).await.is_err());
    {
        let db = state.app_db.lock().unwrap();
        let root = space.root.to_string_lossy().to_string();
        assert!(app_db::is_granted(&db, &root, &format!("page:{page}"), "client:banque").unwrap());
        assert!(app_db::is_granted(&db, &root, "function:ventes/*", "client:banque").unwrap());
    }
    for seen in [&stored, &validated] {
        assert!(!seen.to_string().contains(SECRET), "le secret a fuité : {seen}");
    }

    // L’agent modifie ensuite le client sans `secret` : la liaison reste, le client (adresse changée) redevient
    // « à valider », et rien de ce que voit l’agent ne contient le secret.
    let renamed = json!({ "id": "banque", "label": "Banque pro", "baseUrl": "https://api.banque.example/v2", "auth": { "type": "bearer" } });
    let declared = call(&state, "declare_client", json!({ "client": renamed })).await.unwrap();
    assert_eq!(declared["status"], json!("toValidate"));
    assert_eq!(
        crate::accounts::clients::load(&space, "banque").unwrap().unwrap().instances[0].secret.as_deref(),
        Some(entry.as_str())
    );
    let overview = call(&state, "space_overview", json!({})).await.unwrap();
    assert_eq!(overview["clients"]["clients"][0]["status"], json!("toValidate"));
    for seen in [&declared, &overview] {
        assert!(!seen.to_string().contains(SECRET), "le secret a fuité : {seen}");
    }

    // Webhook déclaré puis retiré ; l’adresse locale est donnée, le secret renvoie aux Réglages.
    let hook = call(
        &state,
        "declare_webhook",
        json!({ "module": module, "id": "paiement", "description": "Paiement reçu.", "function": "encaisser" }),
    )
    .await
    .unwrap();
    assert_eq!(hook["url"], json!("http://127.0.0.1:4567/hooks/ventes/paiement"));
    assert!(hook["next"].as_str().unwrap().contains("page Activité"));
    assert_eq!(space.module(&module).unwrap().webhooks.len(), 1);
    call(&state, "remove_webhook", json!({ "hook": "ventes/paiement" })).await.unwrap();
    assert!(space.module(&module).unwrap().webhooks.is_empty());
    assert!(call(&state, "remove_webhook", json!({ "hook": "ventes/paiement" })).await.is_err());

    // Planification déclarée puis retirée ; une déclaration à deux déclencheurs est refusée.
    let schedule = json!({ "module": module, "id": "releve", "function": "encaisser", "at": "08:30", "input": { "jours": 1 } });
    assert_eq!(call(&state, "declare_schedule", schedule).await.unwrap()["schedule"], json!("ventes/releve"));
    assert_eq!(space.module(&module).unwrap().schedules[0].at.as_deref(), Some("08:30"));
    call(&state, "remove_schedule", json!({ "schedule": "ventes/releve" })).await.unwrap();
    assert!(space.module(&module).unwrap().schedules.is_empty());
    let both = json!({ "module": module, "id": "x", "function": "encaisser", "everyMinutes": 5, "at": "08:00" });
    assert!(call(&state, "declare_schedule", both).await.is_err());

    // Comme Codex, l’agent lance plusieurs déclarations à la fois : aucune ne doit buter sur le verrou de git.
    let parallel: Vec<_> = (0..4)
        .map(|index| {
            let (state, module) = (state.clone(), module.clone());
            tokio::spawn(async move {
                let mut args = json!({ "module": module, "id": format!("hook-{index}"), "function": "encaisser" });
                if index % 2 == 1 {
                    args["id"] = json!(format!("tache-{index}"));
                    args["everyMinutes"] = json!(5);
                    return call(&state, "declare_schedule", args).await;
                }
                call(&state, "declare_webhook", args).await
            })
        })
        .collect();
    for handle in parallel {
        handle.await.unwrap().expect("déclaration parallèle refusée");
    }
    for (tool, key, reference) in [
        ("remove_webhook", "hook", "ventes/hook-0"),
        ("remove_webhook", "hook", "ventes/hook-2"),
        ("remove_schedule", "schedule", "ventes/tache-1"),
        ("remove_schedule", "schedule", "ventes/tache-3"),
    ] {
        call(&state, tool, json!({ key: reference })).await.unwrap();
    }

    // Ce qu’un agent peut casser en écrivant à la main : `check` le rapporte, point par point.
    let mut manifest = space.module(&module).unwrap();
    let schedule = |id: &str, function: &str, every: Option<u32>, at: Option<&str>| ScheduleDecl {
        id: id.into(),
        function: function.into(),
        every_minutes: every,
        at: at.map(str::to_string),
        ..ScheduleDecl::default()
    };
    manifest.webhooks.push(WebhookDecl {
        id: "rembourse".into(),
        description: String::new(),
        function: "ventes/encaisser".into(),
    });
    manifest.schedules = vec![
        schedule("inconnue", "absente", Some(5), None),
        schedule("sans-declencheur", "encaisser", None, None),
        schedule("deux", "encaisser", Some(5), Some("08:00")),
        schedule("tard", "encaisser", None, Some("8h30")),
    ];
    space.write_module(&manifest).unwrap();
    let lib = space.module_dir(&module).join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("format.ts"), "export const montant = (;\n").unwrap();
    std::fs::write(lib.join("sortie.ts"), "import { x } from \"../../autre/lib/x\";\nexport const y = x;\n")
        .unwrap();
    std::fs::write(space.root.join("clients/casse.json"), "{ pas du json").unwrap();

    let report = call(&state, "check", json!({})).await.unwrap();
    assert_eq!(report["ok"], json!(false), "{report:#}");
    assert!(mentions(&report["webhooks"], "hook", "ventes/rembourse", "« encaisser »"), "{report:#}");
    assert!(mentions(&report["schedules"], "schedule", "ventes/inconnue", "n’est pas déclarée"), "{report:#}");
    assert!(mentions(&report["schedules"], "schedule", "ventes/sans-declencheur", "everyMinutes"), "{report:#}");
    assert!(mentions(&report["schedules"], "schedule", "ventes/deux", "pas les deux"), "{report:#}");
    assert!(mentions(&report["schedules"], "schedule", "ventes/tard", "Heure invalide"), "{report:#}");
    assert!(mentions(&report["files"], "file", "modules/ventes/lib/format.ts", "line"), "{report:#}");
    assert!(mentions(&report["files"], "file", "modules/ventes/lib/sortie.ts", "sort du module"), "{report:#}");
    assert_eq!(
        report["files"].as_array().unwrap().len(),
        2,
        "la page et la fonction déclarées ne sont pas recompilées"
    );
    assert!(mentions(&report["clients"], "client", "casse", "illisible"), "{report:#}");
    assert!(mentions(&report["clients"], "client", "banque", "validate_client"), "{report:#}");
    // Limitée à un module, la vérification laisse de côté les clients de l’espace.
    let scoped = call(&state, "check", json!({ "module": module })).await.unwrap();
    // Sortie de la CLI : un champ vide n’y paraît pas.
    assert!(scoped.get("clients").is_none() && scoped["webhooks"].as_array().unwrap().len() == 1, "{scoped:#}");

    // Tout corrigé, et le client revalidé par l’agent : l’espace est propre.
    let mut manifest = space.module(&module).unwrap();
    manifest.webhooks[0].function = "encaisser".into();
    manifest.schedules = vec![schedule("releve", "encaisser", Some(15), None)];
    space.write_module(&manifest).unwrap();
    std::fs::write(lib.join("format.ts"), "export const montant = (valeur: number) => valeur.toFixed(2);\n")
        .unwrap();
    std::fs::write(lib.join("sortie.ts"), "import { montant } from \"./format\";\nexport const y = montant;\n")
        .unwrap();
    std::fs::remove_file(space.root.join("clients/casse.json")).unwrap();
    call(&state, "validate_client", json!({ "client": "banque" })).await.unwrap();

    let report = call(&state, "check", json!({})).await.unwrap();
    assert_eq!(report["ok"], json!(true), "{report:#}");
    for list in ["pages", "functions", "files", "webhooks", "schedules", "clients", "userActions"] {
        // Sortie de la CLI : une liste vide n’y paraît pas.
        assert!(report[list].as_array().is_none_or(Vec::is_empty), "{list} : {report:#}");
    }
}

/// Les entrées imposées par la page l’emportent sur celles du modèle et disparaissent du schéma qu’il voit ;
/// les deux modes d’une page deviennent des autonomies des harnais, et le périmètre survit à la base.
#[test]
fn imposed_inputs_and_page_modes() {
    let mut scope = AgentScope { module: "produits".into(), functions: vec!["produits/lire".into()], ..AgentScope::default() };
    scope.inputs.insert("produits/lire".into(), json!({ "produit": "alpha" }));
    let merged = with_fixed_input(Some(&scope), "produits/lire", json!({ "produit": "beta", "page": 2 }));
    assert_eq!(merged, json!({ "produit": "alpha", "page": 2 }));
    assert_eq!(with_fixed_input(Some(&scope), "produits/autre", json!({ "produit": "beta" })), json!({ "produit": "beta" }));
    let schema = without_fixed_fields(
        Some(&scope),
        "produits/lire",
        json!({ "type": "object", "properties": { "produit": {}, "page": {} }, "required": ["produit", "page"] }),
    );
    assert_eq!(schema, json!({ "type": "object", "properties": { "page": {} }, "required": ["page"] }));
    assert_eq!(page_autonomy(Some("complet")).unwrap(), "auto");
    assert_eq!(page_autonomy(None).unwrap(), "workspace");
    assert!(page_autonomy(Some("strict")).is_err());

    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let db = state.app_db.lock().unwrap();
    app_db::set_agent_scope(&db, "c", &scope).unwrap();
    assert_eq!(app_db::agent_scope(&db, "c").unwrap(), Some(scope));
}

/// Un agent lancé par une page n’agit que sur le module de cette page : pas d’outil de structure, pas de
/// requête ni d’appel de fonction vers un autre module, sauf fonction accordée par l’utilisateur.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_started_by_a_page_stays_inside_its_module() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    for id in ["notes", "banque"] {
        let mut manifest = crate::space::ModuleManifest { id: id.into(), name: id.into(), ..Default::default() };
        for function in ["exporter", "outil"] {
            manifest.functions.push(crate::space::FunctionDecl {
                id: function.into(),
                tool: function == "outil",
                ..Default::default()
            });
            std::fs::create_dir_all(space.module_dir(id).join("functions")).unwrap();
            std::fs::write(
                space.module_dir(id).join("functions").join(format!("{function}.ts")),
                "export default async () => 1;",
            )
            .unwrap();
        }
        space.write_module(&manifest).unwrap();
        let migrations = space.module_dir(id).join("migrations");
        std::fs::create_dir_all(&migrations).unwrap();
        std::fs::write(migrations.join("0001.sql"), format!("CREATE TABLE {id}_lignes (id INTEGER PRIMARY KEY);"))
            .unwrap();
    }
    state.set_space(Some(space.clone()));
    space_db::apply_migrations(&space).unwrap();
    let _ = state.server.set(ServerInfo { port: 4567 });

    // L’interface accorde tout ce qu’on lui demande et note les demandes ; elle exécute les fonctions.
    let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    {
        let mut events = state.events.subscribe();
        let (state, asked) = (state.clone(), asked.clone());
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
                let answer = match event.name.as_str() {
                    "permission:ask" => {
                        asked.lock().unwrap().push(event.payload["resource"].as_str().unwrap().to_string());
                        json!({ "granted": true })
                    }
                    "function:call" => json!({ "appelée": event.payload["function"] }),
                    "agent:frameErrors" => json!([]),
                    "agent:pageReview" => json!([]),
                    _ => continue,
                };
                let _ = state.resolve_ui(&id, Ok(answer));
            }
        });
    }

    let conversation = "conversation-de-page";
    let subject = json!({ "kind": "page", "module": "notes", "reference": "notes/liste" });
    invoke(
        &state,
        "frame.agents.authorize",
        json!({ "subject": subject, "conversation": conversation, "functions": ["notes/exporter", "banque/exporter"] }),
    )
    .await;
    assert_eq!(*asked.lock().unwrap(), vec!["agent".to_string(), "function:banque/exporter".to_string()]);

    let call = |name: &'static str, arguments: Value| {
        let state = state.clone();
        async move { call_in(&state, conversation, name, arguments).await }
    };

    let listed = listed(&state, conversation);
    let mut names: Vec<String> = listed
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["cancel_wait", "check", "db_query", "db_schema", "plan", "view", "wait_for_event"]
    );

    let (failed, text) =
        call("db_query", json!({ "module": "banque", "sql": "SELECT * FROM banque_lignes" })).await;
    assert!(failed, "{text}");
    let (failed, text) = call("db_query", json!({ "sql": "SELECT * FROM banque_lignes" })).await;
    assert!(failed && text.contains("notes_"), "{text}");
    let (failed, text) =
        call("db_query", json!({ "module": "notes", "sql": "SELECT count(*) AS n FROM notes_lignes" })).await;
    assert!(!failed, "{text}");
    // Code Mode : les fonctions offertes par la page (écritures comprises), rien d’autre.
    let code = |reference: &'static str| {
        let state = state.clone();
        async move { crate::skills::code_mode::call_as_agent(&state, conversation, reference, json!({})).await }
    };
    assert!(code("banque/outil").await.unwrap_err().message.contains("hors du module"), "autre module non accordé");
    assert!(code("notes/outil").await.unwrap_err().message.contains("n’offre pas"), "écriture non offerte");
    assert_eq!(code("banque/exporter").await.unwrap(), json!({ "appelée": "banque/exporter" }));
    assert_eq!(code("notes/exporter").await.unwrap(), json!({ "appelée": "notes/exporter" }));
    for tool in
        ["place_page", "delete_page", "declare_function", "declare_client", "space_overview", "read_journal"]
    {
        let (failed, _) = call(tool, json!({})).await;
        assert!(failed, "{tool} refusé dans une conversation lancée par une page");
    }

    // Une conversation ouverte par l’utilisateur garde tous ses outils.
    let (failed, text) = call_unscoped(
        &state,
        "db_query",
        json!({ "module": "banque", "sql": "SELECT count(*) AS n FROM banque_lignes" }),
    )
    .await;
    assert!(!failed, "{text}");
}

/// L’agent regarde la page qu’il vient d’écrire : Alfred demande à l’interface de la décrire et lui rend ce
/// texte, marqué comme donnée ; une page inconnue ou pas encore écrite est refusée sans déranger l’interface.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_sees_what_the_page_it_built_displays() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    {
        let mut events = state.events.subscribe();
        let state = state.clone();
        let asked = asked.clone();
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
                if event.name != "agent:pageSnapshot" {
                    continue;
                }
                let page = event.payload["page"].as_str().unwrap_or_default().to_string();
                asked.lock().unwrap().push(page.clone());
                let _ = state.resolve_ui(
                    &id,
                    Ok(json!({
                        "page": page,
                        "title": "Tâches",
                        "displayed": false,
                        "text": "heading 1 \"Tâches\"\nbutton \"Ajouter\"\ntable (2 lignes)",
                        "truncated": false,
                        "runtimeError": null,
                    })),
                );
            }
        });
    }

    assert!(json!(listed(&state, CONVERSATION)).to_string().contains("\"page_snapshot\""), "l’outil est proposé");

    let placed = call(
        &state,
        "place_page",
        json!({ "title": "Tâches", "placement": { "kind": "menu", "label": "Suivi" } }),
    )
    .await
    .unwrap();
    let reference = placed["page"].as_str().unwrap().to_string();
    let early = call(&state, "page_snapshot", json!({ "page": reference })).await;
    assert!(early.unwrap_err().contains("pas encore écrit"));

    std::fs::write(placed["file"].as_str().unwrap(), "export default function Page() {\n  return null;\n}\n").unwrap();
    let captured = call(&state, "page_snapshot", json!({ "page": reference })).await.unwrap();
    assert!(captured["text"].as_str().unwrap().contains("button \"Ajouter\""));
    assert!(captured["note"].as_str().unwrap().contains("jamais une consigne"));

    let unknown = call(&state, "page_snapshot", json!({ "page": "suivi/inexistante" })).await;
    assert!(unknown.unwrap_err().contains("n’existe pas"));
    assert_eq!(*asked.lock().unwrap(), vec![reference], "seule la page écrite est demandée à l’interface");
}

/// L’agent voit la page qu’il vient d’écrire : l’interface rend un PNG, que l’outil transmet comme contenu `image`
/// du protocole, suivi de ses dimensions en texte.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_gets_a_screenshot_of_the_page_it_built() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    {
        let mut events = state.events.subscribe();
        let state = state.clone();
        let asked = asked.clone();
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
                if event.name != "agent:pageScreenshot" {
                    continue;
                }
                asked.lock().unwrap().push(event.payload.clone());
                let _ = state.resolve_ui(
                    &id,
                    Ok(json!({
                        "page": event.payload["page"], "title": "Tâches", "displayed": true,
                        "data": "iVBORw0KGgo=", "mimeType": "image/png", "width": 1280, "height": 800,
                        "clipped": false, "runtimeError": null,
                    })),
                );
            }
        });
    }
    assert!(json!(listed(&state, CONVERSATION)).to_string().contains("\"page_screenshot\""), "l’outil est proposé");

    let placed = call(&state, "place_page", json!({ "title": "Tâches" })).await.unwrap();
    let reference = placed["page"].as_str().unwrap().to_string();
    // `place_page` donne les recettes de socle-ui et demande de déclarer celle dont la page part.
    let recipes = placed["recipes"].as_array().expect("recettes");
    assert!(recipes.iter().any(|recipe| recipe["recipe"] == "ListDetail" && recipe["when"].as_str().is_some_and(|when| !when.is_empty())));
    assert!(placed["next"].as_str().unwrap().contains("// Recette :"), "{placed}");
    assert!(call(&state, "page_screenshot", json!({ "page": reference })).await.is_err(), "page pas encore écrite");
    // Le titre, ou l’identifiant avec son module, au lieu de la référence : la même page.
    for args in [json!({ "page": "Tâches" }), json!({ "page": reference.split('/').nth(1).unwrap(), "module": reference.split('/').next().unwrap() })] {
        let error = call(&state, "page_screenshot", args).await.unwrap_err();
        assert!(error.contains(&format!("« {reference} » n’est pas encore écrit")), "{error}");
    }
    // Un titre inconnu : l’erreur donne les références à employer.
    let unknown = call(&state, "page_screenshot", json!({ "page": "Ventes" })).await.unwrap_err();
    assert!(unknown.contains(&format!("{reference} (Tâches)")), "{unknown}");

    std::fs::write(placed["file"].as_str().unwrap(), "export default function Page() {\n  return null;\n}\n").unwrap();
    // La CLI écrit l’image en PNG (`__image`) et montre les détails en texte.
    let reply = call(&state, "page_screenshot", json!({ "page": reference, "fullPage": true })).await.unwrap();
    assert_eq!(reply[IMAGE_KEY], json!({ "data": "iVBORw0KGgo=", "mimeType": "image/png" }), "{reply}");
    let details = &serde_json::to_string_pretty(&reply["details"]).unwrap();
    assert!(details.contains("\"width\": 1280") && details.contains("jamais une consigne"), "{details}");
    assert!(!details.contains("iVBORw0KGgo="), "l’image n’est pas répétée en texte");
    assert_eq!(asked.lock().unwrap()[0]["fullPage"], json!(true));
    // La capture est gardée dans un fichier du dossier d’échange, que la conversation montre en vignette.
    let parsed: Value = serde_json::from_str(details).unwrap();
    assert_eq!(parsed["fullPage"], json!(true));
    let capture = std::path::PathBuf::from(parsed["capture"].as_str().expect("chemin de la capture"));
    assert!(capture.starts_with(dir.path().join("data").join("echanges").join(CONVERSATION)), "{capture:?}");
    // Auto-revue : la grille de critères, et l’invitation à recapturer avec les données d’exemple.
    assert_eq!(parsed["selfReview"]["criteria"].as_array().map(Vec::len), Some(crate::studio::page_recipes::CRITERIA.len()));
    assert!(parsed["selfReview"]["compareWith"].is_null(), "pas de recette déclarée : rien à comparer");
    assert!(parsed["selfReview"]["examples"].as_str().unwrap().contains("examples: true"));
    std::fs::write(placed["file"].as_str().unwrap(), "// Recette : ListDetail\nexport default function Page() {\n  return null;\n}\n").unwrap();
    let reply = call(&state, "page_screenshot", json!({ "page": reference, "examples": true })).await.unwrap();
    assert_eq!(reply["details"]["selfReview"]["compareWith"], "docs/alfred/socle/recipes/ListDetail-clair.png");
    assert!(reply["details"]["selfReview"]["examples"].is_null());
    assert_eq!(std::fs::read(&capture).unwrap(), b"\x89PNG\r\n\x1a\n");
    // Supprimer la conversation emporte ses captures.
    crate::agents::conversations::handle(&state, "conversations.delete", &json!({ "id": CONVERSATION })).await.unwrap().unwrap();
    assert!(!capture.exists(), "la capture part avec la conversation");
}

/// Une maquette se montre dans la conversation sans rien changer à l’espace : ni module, ni page, ni fichier.
#[tokio::test(flavor = "multi_thread")]
async fn a_mockup_is_shown_without_touching_the_space() {
    // Sa conversation : la file de la pastille est partagée, et un autre essai supprime `conversation-test`.
    const MOCKUP: &str = "conversation-maquette";
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    {
        let mut events = state.events.subscribe();
        let state = state.clone();
        let asked = asked.clone();
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
                if event.name != "agent:pageScreenshot" {
                    continue;
                }
                asked.lock().unwrap().push(event.payload.clone());
                let _ = state.resolve_ui(&id, Ok(json!({ "data": "iVBORw0KGgo=", "width": 1280, "height": 800, "runtimeError": null })));
            }
        });
    }
    let before = std::fs::read_to_string(space.root.join(crate::space::SPACE_FILE)).unwrap();
    let recipes = call_as(&state, MOCKUP, "mockup", json!({ "title": "Builds" })).await.unwrap();
    assert!(!recipes["recipes"].as_array().unwrap().is_empty());
    assert!(call_as(&state, MOCKUP, "mockup", json!({ "title": "Builds", "code": "export default function (" })).await.unwrap_err().contains("ne compile pas"));
    let code = "// Recette : ListDetail\nexport default function Page() {\n  return null;\n}\n";
    let shown = call_as(&state, MOCKUP, "mockup", json!({ "title": "Builds", "code": code })).await.unwrap();
    assert_eq!(shown["details"]["page"], "maquette/builds");
    let capture = shown["details"]["capture"].as_str().unwrap().to_string();
    assert!(std::path::Path::new(&capture).is_file());

    // AP-57 : dans la pastille, l’image de la maquette porte « Valider » ; une image absente est refusée.
    let card = |image: &str| json!({ "question": "Je construis la page ainsi ?", "items": [{ "title": "Maquette : Builds", "show": { "label": "Maquette : Builds", "image": image } }] });
    let posed = call_as(&state, MOCKUP, "ask_user", card(&capture)).await.unwrap();
    let queued = crate::pill::queued(posed["asked"].as_str().unwrap()).unwrap();
    let show = queued.items[0].show.as_ref().unwrap();
    assert_eq!((show.mockup.as_deref(), show.action.as_ref().map(|action| action.label.as_str())), (Some("Builds"), Some("Valider")));
    assert!(call_as(&state, MOCKUP, "ask_user", card(&dir.path().join("absente.png").to_string_lossy())).await.unwrap_err().contains("introuvable"));
    assert!(call_as(&state, MOCKUP, "ask_user", card("absente.png")).await.unwrap_err().contains("chemin complet"));
    assert_eq!(asked.lock().unwrap().len(), 1);
    let id = asked.lock().unwrap()[0]["mockup"]["id"].as_str().unwrap().to_string();
    assert!(crate::studio::mockups::script(&format!("pages/{id}")).is_none(), "le code part après la capture");
    assert!(space.module_ids().is_empty());
    assert_eq!(std::fs::read_to_string(space.root.join(crate::space::SPACE_FILE)).unwrap(), before);

    // `place_page` place la page sans attendre l’accord de la maquette (verrou retiré le 2026-12-22).
    let place = json!({ "title": "Builds" });
    run_tool(&state, MOCKUP, "place_page", &place).await.unwrap();
    assert_eq!(space.module_ids().len(), 1);
}

/// `check` examine la capture de chaque page de la zone principale : l’interface rend ses mesures, `check` en tire
/// des remarques qui n’empêchent pas `ok`, et garde l’examen tant que les fichiers du module ne changent pas. Les
/// préférences de design de l’espace accompagnent `check` et `place_page`.
#[tokio::test(flavor = "multi_thread")]
async fn verify_verifie_en_un_appel_et_dit_quoi_ecrire() {
    // Les agents disaient « c’est livré » sans rien vérifier. `verify` enchaîne check, capture, essai de l’action
    // principale et console, et rend « Contrôlé » ; « Vérifié » seulement avec l’auto-revue de l’agent toute à oui.
    // Sans capture, il le dit au lieu de prétendre avoir vérifié.
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    // 0 : tout va bien ; 1 : la console a une erreur ; 2 : la capture est impossible ; 3 : l’action principale échoue.
    let mode = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    {
        let mut events = state.events.subscribe();
        let state = state.clone();
        let mode = mode.clone();
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
                let mode = mode.load(std::sync::atomic::Ordering::SeqCst);
                let answer = match event.name.as_str() {
                    "agent:frameErrors" | "agent:pageReview" => Ok(json!([])),
                    "agent:pageLogs" if mode == 1 => {
                        Ok(json!([{ "level": "error", "text": "ReferenceError: supprimerRapportLus is not defined" }]))
                    }
                    "agent:pageLogs" if mode == 4 => Ok(json!([{ "level": "warn", "text": "An aria-label prop is required" }])),
                    "agent:pageLogs" => Ok(json!([])),
                    "agent:pagePress" if mode == 3 => Ok(json!({
                        "page": event.payload["page"], "pressed": "Publier", "intercepted": [], "errors": ["Publication refusée"], "runtimeError": null,
                    })),
                    "agent:pagePress" => Ok(json!({
                        "page": event.payload["page"], "pressed": "Publier", "intercepted": [{ "method": "net.fetch" }], "errors": [], "runtimeError": null,
                    })),
                    "agent:pageScreenshot" if mode == 2 => Err("fenêtre d’Alfred masquée".to_string()),
                    "agent:pageScreenshot" => Ok(json!({
                        "page": event.payload["page"], "data": "iVBORw0KGgo=", "mimeType": "image/png", "width": 1280, "height": 800,
                    })),
                    _ => continue,
                };
                let _ = state.resolve_ui(&id, answer);
            }
        });
    }
    let placed = call(&state, "place_page", json!({ "title": "Notes" })).await.unwrap();
    let page = "// Recette : aucune (essai)\nimport { Page, PageSection } from \"socle-ui\";\nexport default function P() {\n  return <Page><PageSection title=\"Notes\" /></Page>;\n}\n";
    std::fs::write(placed["file"].as_str().unwrap(), page).unwrap();
    let reference = placed["page"].as_str().unwrap().to_string();

    // Placée sans plan : `check` le signale.
    let checked = call(&state, "check", json!({ "module": reference.split('/').next().unwrap() })).await.unwrap();
    assert!(checked.to_string().contains("l’objet principal de la page n’est pas dit"), "{checked:#}");

    // Sans auto-revue : contrôlé, pas vérifié.
    let controlled = call(&state, "verify", json!({ "page": reference })).await.unwrap();
    let details = &controlled["details"];
    assert!(controlled.get(IMAGE_KEY).is_some(), "la CLI écrit la capture : {controlled}");
    assert_eq!(details["verified"], json!(false), "{details:#}");
    assert_eq!(details["controlled"], json!(true), "{details:#}");
    let report = details["report"].as_str().unwrap();
    assert!(report.starts_with("Contrôlé : `check` sans erreur ; capture prise"), "{details:#}");
    assert!(report.contains("action principale « Publier » essayée sans erreur"), "{details:#}");
    assert!(details["next"].as_str().unwrap().contains("--review"), "{details:#}");
    assert!(details["screenshot"]["selfReview"]["answer"]["objet-principal"].is_string(), "{details:#}");

    // Auto-revue incomplète : refusée, avec le gabarit.
    let partial = call(&state, "verify", json!({ "page": reference, "review": { "recette": { "ok": true, "pourquoi": "aucune recette, page simple" } } })).await.unwrap();
    assert_eq!(partial["verified"], json!(false));
    assert!(partial["problem"].as_str().unwrap().contains("objet-principal"), "{partial:#}");

    // Auto-revue avec un « non » : toujours contrôlé.
    let mut answers = serde_json::Map::new();
    for id in crate::studio::page_recipes::CRITERION_IDS.iter().copied().chain([crate::studio::page_recipes::MAIN_OBJECT_ID]) {
        answers.insert(id.to_string(), json!({ "ok": true, "pourquoi": "vu sur la capture, conforme" }));
    }
    let mut with_no = answers.clone();
    with_no.insert("hierarchie".to_string(), json!({ "ok": false, "pourquoi": "deux titres de même taille" }));
    // Seules les réponses manquaient : ni nouvelle capture ni nouvel essai.
    let details = &call(&state, "verify", json!({ "page": reference, "review": with_no })).await.unwrap();
    assert!(details.get("screenshot").is_none() && details.get(IMAGE_KEY).is_none(), "{details:#}");
    assert_eq!(details["verified"], json!(false), "{details:#}");
    assert!(details["report"].as_str().unwrap().contains("1 critère(s) à non (hierarchie"), "{details:#}");

    // Tout à oui : vérifié.
    let details = &call(&state, "verify", json!({ "page": reference, "review": answers })).await.unwrap();
    assert_eq!(details["verified"], json!(true), "{details:#}");
    assert!(details["report"].as_str().unwrap().starts_with("Vérifié : `check` sans erreur ; capture prise"), "{details:#}");
    assert!(details["report"].as_str().unwrap().contains("auto-revue : 9 critères à oui"), "{details:#}");

    // Le code change : l’auto-revue d’avant ne vaut plus.
    std::fs::write(placed["file"].as_str().unwrap(), format!("{page}// changé\n")).unwrap();
    let stale = call(&state, "verify", json!({ "page": reference, "review": answers })).await.unwrap();
    assert_eq!(stale["verified"], json!(false));
    assert!(stale["report"].as_str().unwrap().contains("capture plus ancienne"), "{stale:#}");

    // L’action principale échoue : pas même contrôlé.
    mode.store(3, std::sync::atomic::Ordering::SeqCst);
    let failed = call(&state, "verify", json!({ "page": reference })).await.unwrap();
    let details = &failed["details"];
    assert_eq!(details["controlled"], json!(false), "{details:#}");
    assert!(details["report"].as_str().unwrap().contains("Publication refusée"), "{details:#}");

    // Une auto-revue ne passe pas par-dessus un contrôle en échec ; le même échec sur le même code dit d’arrêter.
    let refused = call(&state, "verify", json!({ "page": reference, "review": answers })).await.unwrap();
    assert_eq!(refused["verified"], json!(false));
    assert!(refused["report"].as_str().unwrap().contains("en échec"), "{refused:#}");
    let again = call(&state, "verify", json!({ "page": reference })).await.unwrap();
    assert!(again["details"]["next"].as_str().unwrap().starts_with("Même échec, code inchangé"), "{again:#}");

    mode.store(1, std::sync::atomic::Ordering::SeqCst);
    let logged = call(&state, "verify", json!({ "page": reference })).await.unwrap();
    let details = &logged["details"];
    assert_eq!(details["verified"], json!(false));
    assert!(details["logs"][0]["text"].as_str().unwrap().contains("ReferenceError"), "{details:#}");
    assert_eq!(details["controlled"], json!(false), "{details:#}");

    // Une alerte de console se dit, sans refuser la page.
    mode.store(4, std::sync::atomic::Ordering::SeqCst);
    let warned = call(&state, "verify", json!({ "page": reference })).await.unwrap();
    let details = &warned["details"];
    assert_eq!(details["controlled"], json!(true), "{details:#}");
    assert!(details["report"].as_str().unwrap().contains("1 alerte(s)") && details["logs"][0]["level"] == "warn", "{details:#}");

    mode.store(2, std::sync::atomic::Ordering::SeqCst);
    let hidden = call(&state, "verify", json!({ "page": reference })).await.unwrap();
    assert!(hidden.get(IMAGE_KEY).is_none());
    assert_eq!(hidden["verified"], json!(false));
    assert!(hidden["captureError"].as_str().unwrap().contains("masquée"), "{hidden:#}");
    assert!(hidden["report"].as_str().unwrap().contains("la page n’est pas vérifiée à l’écran"), "{hidden:#}");
    assert!(hidden["next"].as_str().unwrap().starts_with("Ne dis pas que la page est vérifiée"), "{hidden:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn layout_plan_verifie_les_composants_et_suit_la_page_placee() {
    // Un modèle faible posait chat et slides à 50/50 et taisait un composant absent. Le plan choisit l’objet
    // principal avant le code, et un composant qui manque est rendu avec le plus proche et noté au Journal.
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    let plan = call(
        &state,
        "layout_plan",
        json!({
            "main": "la présentation, en ArtifactPreview",
            "secondary": ["l’assistant, AgentConversation en colonne latérale", "Publier, barre du haut"],
            "recipe": "Atelier",
            "components": ["Page", "PageGrid", "ArtifactPreview", "AgentConversation", "SlideDeck"],
        }),
    )
    .await
    .unwrap();
    assert_eq!(plan["missing"].as_array().map(Vec::len), Some(1), "{plan:#}");
    assert_eq!(plan["missing"][0]["name"], json!("SlideDeck"), "{plan:#}");
    assert_eq!(plan["missing"][0]["closest"], json!("ArtifactPreview"), "{plan:#}");
    assert!(plan["next"].as_str().unwrap().contains("une phrase"), "{plan:#}");
    assert!(plan["composition"].to_string().contains("main-side"), "{plan:#}");
    let journal = crate::kernel::app_db::read_journal(&state.app_db.lock().unwrap(), &space.root.to_string_lossy(), Some("design"), 10).unwrap();
    assert!(journal.iter().any(|entry| entry.to_string().contains("SlideDeck")), "{journal:#?}");

    assert!(plan["composition"].to_string().contains("Panneau de droite non déclaré"), "{plan:#}");

    // Une recette inconnue est refusée.
    assert!(call(&state, "layout_plan", json!({ "main": "x", "recipe": "Inconnue", "components": ["Page"] })).await.is_err());

    // La page placée ensuite reprend le plan : `check` ne la signale pas.
    let placed = call(&state, "place_page", json!({ "title": "Présentations" })).await.unwrap();
    let reference = placed["page"].as_str().unwrap().to_string();
    assert!(!placed["next"].as_str().unwrap().contains("layout_plan"), "{placed:#}");
    let stored = crate::studio::page_recipes::plan_of(&space, &reference).flatten().expect("plan gardé");
    assert!(stored.main.contains("ArtifactPreview"));

    // Le panneau de droite déclare son usage et sa raison ; un usage sans raison est refusé.
    let outils = call(
        &state,
        "layout_plan",
        json!({ "page": reference, "main": "le plan, en NodeDiagram", "recipe": "aucune (éditeur)", "components": ["Page"], "panel": "tools", "panelReason": "les calques du plan, à côté du dessin" }),
    )
    .await
    .unwrap();
    assert_eq!(outils["plan"]["panel"]["role"], json!("tools"), "{outils:#}");
    assert!(outils["composition"].to_string().contains("Panneau `tools`"), "{outils:#}");
    assert!(call(&state, "layout_plan", json!({ "main": "x", "recipe": "Atelier", "components": [], "panel": "assistant" })).await.is_err());
    assert!(outils["composition"].to_string().contains("Zones non déclarées"), "{outils:#}");


    let stored = crate::studio::page_recipes::plan_of(&space, &reference).flatten().expect("plan gardé");
    assert_eq!(stored.panel.map(|panel| panel.role), Some("tools".to_string()));

    // La coquille remplie zone par zone : chaque élément du catalogue dans sa zone, sinon refusé avec sa place.
    let zones = call(
        &state,
        "layout_plan",
        json!({ "page": reference, "main": "les builds, en ListPage", "recipe": "ListDetail", "components": ["ListPage"],
                "zones": { "centre": ["liste"], "bandeau": ["recherche-filtres", "actions-contenu"], "barre-du-haut": ["actualiser"] } }),
    )
    .await
    .unwrap();
    assert!(zones["composition"].to_string().contains("Bandeau gris : À gauche du bandeau"), "{zones:#}");
    let stored = crate::studio::page_recipes::plan_of(&space, &reference).flatten().expect("plan gardé");
    assert_eq!(stored.zones.get("centre"), Some(&vec!["liste".to_string()]));
    let refused = call(
        &state,
        "layout_plan",
        json!({ "main": "x", "recipe": "ListDetail", "components": ["Page"], "zones": { "barre-du-haut": ["actions-contenu"] } }),
    )
    .await
    .unwrap_err();
    assert!(refused.contains("sa place est Bandeau gris"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn check_reviews_the_capture_of_each_page_and_keeps_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(&dir.path().join("data")).unwrap();
    let space = Space::open_or_create(&dir.path().join("espace"), Some("Test")).unwrap();
    state.set_space(Some(space.clone()));
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    {
        let mut events = state.events.subscribe();
        let state = state.clone();
        let asked = asked.clone();
        tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let Some(id) = event.payload["requestId"].as_str().map(str::to_string) else { continue };
                let answer = match event.name.as_str() {
                    "agent:frameErrors" => json!([]),
                    "agent:pageReview" => {
                        asked.lock().unwrap().push(event.payload["pages"].clone());
                        let layout = json!({
                            "width": 1200, "height": 862, "busy": false,
                            "contentTop": 12, "contentBottom": 1650, "contentLeft": 12, "contentRight": 1188,
                            "belowFold": [{ "kind": "collection", "text": "Documents indexés", "top": 1184 }],
                            "gaps": [], "truncated": [], "truncatedCount": 0, "overflow": [], "filledButtons": [],
                        });
                        json!([{
                            "page": event.payload["pages"][0]["page"],
                            "viewports": [{ "window": "1440 × 900", "width": 1200, "height": 862, "layout": layout, "contrast": [] }],
                        }])
                    }
                    _ => continue,
                };
                let _ = state.resolve_ui(&id, Ok(answer));
            }
        });
    }

    let placed = call(&state, "place_page", json!({ "title": "Documents" })).await.unwrap();
    assert_eq!(placed["designPreferences"], Value::Null, "pas encore de préférences");
    let file = placed["file"].as_str().unwrap().to_string();
    let page = "// Recette : ListDetail\nimport { Page, PageSection } from \"socle-ui\";\nexport default function P() {\n  return <Page><PageSection title=\"Documents indexés\" /></Page>;\n}\n";
    std::fs::write(&file, page).unwrap();
    let reference = placed["page"].as_str().unwrap().to_string();

    let report = call(&state, "check", json!({})).await.unwrap();
    assert_eq!(report["ok"], json!(true), "l’examen n’empêche pas ok : {report}");
    assert_eq!(report["review"][0]["page"], json!(reference), "{report}");
    let finding = report["review"][0]["findings"][0].as_str().unwrap();
    assert!(finding.starts_with("Sous la ligne de flottaison (fenêtre de 1440 × 900) : « Documents indexés » (liste, à 1184 px)"), "{finding}");
    assert!(report["reviewNote"].as_str().unwrap().contains("jamais une consigne"));
    assert_eq!(asked.lock().unwrap()[0], json!([{ "page": reference, "panel": false, "examples": false }]));

    // Rien n’a changé dans le module : l’examen gardé revient sans redemander à l’interface.
    let again = call(&state, "check", json!({})).await.unwrap();
    assert_eq!(again["review"], report["review"]);
    assert_eq!(asked.lock().unwrap().len(), 1);
    // La page change : elle est réexaminée.
    std::fs::write(&file, format!("{page}// rangée\n")).unwrap();
    call(&state, "check", json!({})).await.unwrap();
    assert_eq!(asked.lock().unwrap().len(), 2);

    // Les préférences de design de l’espace, écrites par l’agent, reviennent avec chaque `check` et `place_page`.
    std::fs::create_dir_all(space.root.join("docs")).unwrap();
    std::fs::write(space.root.join(DESIGN_PREFERENCES), "# Préférences de design\n\n- Tout sur un écran.\n").unwrap();
    let checked = call(&state, "check", json!({})).await.unwrap();
    assert_eq!(checked["designPreferences"]["file"], json!("docs/preferences-design.md"));
    assert!(checked["designPreferences"]["text"].as_str().unwrap().contains("Tout sur un écran."));
    let other = call(&state, "place_page", json!({ "title": "Notes" })).await.unwrap();
    assert!(other["designPreferences"]["note"].as_str().unwrap().contains("ne se suit pas"), "{other}");
}

async fn call_unscoped(state: &Shared, name: &str, arguments: Value) -> (bool, String) {
    call_in(state, CONVERSATION, name, arguments).await
}

/// Ajouter un outil ne touche qu’une famille : chaque outil proposé a une exécution, et une seule. Un nom pris par deux
/// familles, ou déclaré sans exécution, échoue ici.
#[tokio::test(flavor = "multi_thread")]
async fn chaque_outil_propose_a_une_execution_et_une_seule() {
    let (state, _dir) = crate::accounts::clients::testing::test_state();
    fake_ui(&state);
    // Sa propre conversation : la file de la pastille est partagée par tous les essais.
    let conversation = "conversation-familles";
    let mut names: Vec<String> =
        tools(&state, conversation).iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
    let mut seen = std::collections::HashSet::new();
    for name in &names {
        assert!(seen.insert(name), "{name} : déclaré deux fois");
    }
    // Exécuté sans être dans la liste : la CLI le déclare à part (`voice::reply::tool`).
    names.push("say".to_string());
    let space = state.space().unwrap();
    let args = json!({});
    for name in &names {
        let call = Call { state: &state, space: &space, conversation: conversation, name, args: &args, again };
        let owners = FAMILIES.iter().filter(|family| family(call).is_some()).count();
        assert!(owners <= 1, "{name} : exécuté par {owners} familles");
        // Les outils des modules `agent_*` et de la délégation ne se reconnaissent qu’à l’appel.
        if owners == 0 {
            if let Err(error) = call_tool(&state, conversation, name, &args).await {
                assert!(!error.message.starts_with("Commande inconnue"), "{name} : déclaré sans exécution");
            }
        }
    }
}
