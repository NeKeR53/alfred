//! Parcours 10 : l’interface d’abord. Un service qui ne répond jamais, un travail lourd, un gros espace ou une rafale
//! de fichiers ne retiennent jamais une lecture locale. Les seuils sont larges (une machine d’intégration est lente) :
//! une régression les dépasse de beaucoup, car elle attend le service.

use std::time::{Duration, Instant};

use alfred_lib::testing;
use serde_json::{json, Value};

use crate::common::*;

/// Une lecture locale doit répondre dans ce délai, quoi qu’il se passe ailleurs.
const LOCAL: Duration = Duration::from_secs(5);

/// Un service qui accepte les connexions et ne répond jamais, jusqu’à `drop`.
struct Silent {
    port: u16,
    task: tokio::task::JoinHandle<()>,
    connections: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Silent {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let connections = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = connections.clone();
        let task = tokio::spawn(async move {
            let mut kept = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                kept.push(socket);
            }
        });
        Self { port, task, connections }
    }

    fn connections(&self) -> usize {
        self.connections.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Lectures locales d’une page et de la coquille : chacune répond dans le délai.
async fn local_readings(desk: &Desk, page: &Frame, why: &str) -> Duration {
    let started = Instant::now();
    for (command, args) in [
        ("space.snapshot", json!({})),
        ("journal.list", json!({})),
        ("marketplace.list", json!({})),
        ("jobs.list", json!({})),
        ("settings.get", json!({ "key": "theme" })),
    ] {
        tokio::time::timeout(LOCAL, desk.invoke(command, args)).await.unwrap_or_else(|_| panic!("{command} retenu : {why}"));
    }
    tokio::time::timeout(LOCAL, page.query("SELECT 1 AS un", json!([]))).await.unwrap_or_else(|_| panic!("base retenue : {why}")).unwrap();
    started.elapsed()
}

async fn module(desk: &Desk, label: &str, title: &str) -> String {
    let placed = desk.invoke("space.placePage", json!({ "title": title, "target": { "kind": "menu", "label": label } })).await;
    let reference = placed["reference"].as_str().unwrap().to_string();
    let (module, page) = reference.split_once('/').unwrap();
    desk.write(&format!("modules/{module}/pages/{page}.tsx"), PAGE);
    reference
}

/// Deux fils d’exécution seulement, et bien plus de travaux lourds que de fils.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn un_service_muet_ou_un_travail_lourd_ne_retient_aucune_lecture_locale() {
    let desk = Desk::open("Lent").await;
    let notes = module(&desk, "Notes", "Liste").await;
    let page = Frame::page(&desk, &notes);
    let before = local_readings(&desk, &page, "au repos").await;

    // Six requêtes lourdes sur la base, sur deux fils : les fils restent libres pour le reste.
    let heavy: Vec<_> = (0..6)
        .map(|_| {
            let page = page.clone();
            tokio::spawn(async move {
                page.query(
                    "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 12000000) SELECT max(i) AS fin FROM n",
                    json!([]),
                )
                .await
            })
        })
        .collect();
    let started = Instant::now();
    tokio::time::sleep(Duration::from_millis(200)).await;
    tokio::spawn(async {}).await.unwrap();
    let light = started.elapsed();
    let finished = heavy.iter().filter(|task| task.is_finished()).count();
    println!("200 ms d’attente et une tâche vide : {light:?}, {finished} requêtes lourdes finies");
    assert!(finished < 2, "les fils d’exécution étaient occupés : la tâche vide a attendu {finished} requêtes ({light:?})");
    let during = local_readings(&desk, &page, "requêtes lourdes").await;
    println!("lectures locales : au repos {before:?} ; avec 6 requêtes lourdes {during:?}");
    for task in heavy {
        assert_eq!(task.await.unwrap().unwrap()[0]["fin"], json!(12_000_000));
    }

    // Service muet : la lecture attend, l’écran non.
    let silent = Silent::start().await;
    let base = format!("http://127.0.0.1:{}/api", silent.port);
    desk.invoke("clients.save", json!({ "client": { "id": "muet", "label": "Muet", "baseUrl": base, "auth": { "type": "none" } } })).await;
    desk.ui.answer_permissions(&[true; 4]);
    let code = Frame::functions(&desk, "notes");
    let read = |code: Frame| tokio::spawn(async move { code.request("muet", json!({ "path": "/tickets" })).await });
    let readers = [read(code.clone()), read(code.clone()), read(code.clone())];
    eventually("le service muet est joint", || async { silent.connections() >= 1 }).await;
    let blocked = local_readings(&desk, &page, "service muet").await;
    println!("lectures locales pendant un service muet : {blocked:?} ({} connexion)", silent.connections());
    assert_eq!(silent.connections(), 1, "trois lectures identiques, une requête");
    assert!(readers.iter().all(|reader| !reader.is_finished()));

    // Les pages se ferment (annulation), le service revient en erreur, puis répond : ni attente, ni valeur gardée.
    for reader in readers {
        reader.abort();
        let _ = reader.await;
    }
    let port = silent.port;
    drop(silent);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let down = code.request("muet", json!({ "path": "/tickets" })).await;
    assert!(down.is_err(), "un service arrêté est une erreur, pas une réponse vide : {down:?}");
    let answers = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = answers.clone();
    let router = axum::Router::new().route(
        "/api/tickets",
        axum::routing::get(move || {
            let n = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move {
                if n == 0 {
                    (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "panne".to_string())
                } else {
                    (axum::http::StatusCode::OK, format!("lecture {n}"))
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let failed = code.request("muet", json!({ "path": "/tickets", "cache": 60 })).await.unwrap();
    assert_eq!((failed["ok"].as_bool(), failed["status"].as_u64()), (Some(false), Some(500)));
    for expected in ["lecture 1", "lecture 2"] {
        let answer = code.request("muet", json!({ "path": "/tickets" })).await.unwrap();
        assert_eq!(answer["body"], json!(expected), "ni l’erreur ni une réponse passée n’est gardée");
    }
}

/// Le catalogue et les mises à jour connues s’affichent pendant qu’un marketplace ne répond pas.
#[tokio::test(flavor = "multi_thread")]
async fn un_marketplace_muet_laisse_lire_le_catalogue_connu() {
    let desk = Desk::open("Boutique").await;
    let root = desk.space.parent().unwrap().to_path_buf();
    for name in ["equipe", "autre"] {
        let remote = root.join(format!("{name}.git"));
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--bare", "-q", "-b", "main"]);
        desk.invoke("marketplace.add", json!({ "url": remote.to_string_lossy(), "name": name })).await;
    }
    module(&desk, "Recettes", "Carnet").await;
    desk.user_commit("Module");
    desk.invoke("marketplace.publish", json!({ "module": "recettes", "marketplace": "equipe", "version": "1.0.0" })).await;
    let silent = Silent::start().await;
    let clone = root.join("Boutique-donnees").join("marketplaces").join("equipe");
    git(&clone, &["remote", "set-url", "origin", &format!("http://127.0.0.1:{}/equipe.git", silent.port)]);

    let state = desk.state.clone();
    let refreshing = tokio::spawn(async move { testing::dispatch(state, "marketplace.refresh", json!({})).await });
    eventually("le marketplace muet est joint", || async { silent.connections() >= 1 }).await;
    let started = Instant::now();
    let catalog = tokio::time::timeout(LOCAL, desk.invoke("marketplace.modules", json!({ "id": "equipe" })))
        .await
        .expect("catalogue retenu par le réseau");
    assert_eq!(catalog[0]["id"], json!("recettes"));
    for (command, args) in [
        ("marketplace.updates", json!({ "refresh": false })),
        ("marketplace.suggestVersion", json!({ "module": "recettes", "marketplace": "equipe", "refresh": false })),
    ] {
        tokio::time::timeout(LOCAL, desk.invoke(command, args)).await.unwrap_or_else(|_| panic!("{command} retenu par le réseau"));
    }
    println!("catalogue, mises à jour et version pendant un marketplace muet : {:?}", started.elapsed());
    assert!(!refreshing.is_finished(), "le marketplace ne répond toujours pas");

    // La panne est notée sur lui seul ; l’autre a été vérifié, et le catalogue connu reste.
    drop(silent);
    refreshing.await.unwrap().unwrap();
    let list = desk.invoke("marketplace.list", json!({})).await;
    let error = |id: &str| list.as_array().unwrap().iter().find(|m| m["id"] == json!(id)).unwrap()["error"].clone();
    assert!(error("equipe").is_string(), "{list}");
    assert!(error("autre").is_null(), "{list}");
    assert_eq!(desk.invoke("marketplace.modules", json!({ "id": "equipe" })).await[0]["id"], json!("recettes"));
}

fn state_module(desk: &Desk, id: &str, states: usize) {
    let manifest_path = format!("modules/{id}/module.json");
    let mut manifest: Value = serde_json::from_str(&desk.read(&manifest_path).unwrap()).unwrap();
    manifest["states"] = (0..states)
        .map(|n| json!({ "id": format!("etat-{n}"), "version": 1, "refresh": { "function": format!("lire-{n}"), "every": 600 } }))
        .collect();
    manifest["functions"] = (0..states)
        .map(|n| json!({ "id": format!("lire-{n}"), "description": "Lit.", "effect": "read", "state": format!("etat-{n}") }))
        .collect();
    desk.write(&manifest_path, &manifest.to_string());
    for n in 0..states {
        desk.write(&format!("modules/{id}/functions/lire-{n}.ts"), "export default async function lire() { return 1; }\n");
    }
}

/// Une page de huit états se remplit vite, même quand un autre service ne répond jamais.
#[tokio::test(flavor = "multi_thread")]
async fn les_etats_d_une_page_se_remplissent_malgre_un_fournisseur_muet() {
    let desk = Desk::open("Etats").await;
    let lent = module(&desk, "Lent", "Vue").await;
    let vif = module(&desk, "Vif", "Vue").await;
    state_module(&desk, "lent", 6);
    state_module(&desk, "vif", 8);
    for n in 0..6 {
        desk.ui.define(&format!("lent/lire-{n}"), |_, _| std::future::pending());
    }
    for n in 0..8 {
        desk.ui.define(&format!("vif/lire-{n}"), move |_, _| async move { Ok(json!(n)) });
    }
    testing::start_state_refresh(&desk.state);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let subscribe = |page: &str, state: String| {
        let subject = json!({ "kind": "page", "module": page.split('/').next().unwrap(), "reference": page });
        desk.invoke("frame.states.subscribe", json!({ "subject": subject, "name": state }))
    };
    for n in 0..6 {
        subscribe(&lent, format!("lent/etat-{n}")).await;
    }
    eventually("le fournisseur muet est lancé", || async {
        desk.ui.events.lock().unwrap().iter().filter(|event| event.name == "function:call").count() >= 3
    })
    .await;

    let started = Instant::now();
    for n in 0..8 {
        subscribe(&vif, format!("vif/etat-{n}")).await;
    }
    let get = |n: usize| {
        let subject = json!({ "kind": "page", "module": "vif", "reference": vif });
        desk.invoke("frame.states.get", json!({ "subject": subject, "name": format!("vif/etat-{n}") }))
    };
    loop {
        let mut filled = 0;
        for n in 0..8 {
            // `frame.states.get` est local : il répond tout de suite, valeur connue ou pas encore.
            let read = tokio::time::timeout(LOCAL, get(n)).await.expect("lecture d’un état retenue");
            filled += usize::from(read["value"] == json!(n) || read["data"] == json!(n));
        }
        if filled == 8 {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(6), "{filled} états sur 8 après {:?}", started.elapsed());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    println!("huit états remplis en {:?}, un fournisseur muet en parallèle", started.elapsed());
}

/// Gros espace : la relecture suit chaque page changée ; une rafale d’écritures s’annonce peu de fois, et toujours à la fin.
#[tokio::test(flavor = "multi_thread")]
async fn un_gros_espace_se_relit_vite_et_une_rafale_s_annonce_peu() {
    let desk = Desk::open("Gros").await;
    module(&desk, "Modele", "Vue").await;
    let manifest = desk.read("modules/modele/module.json").unwrap();
    let rows: String = (0..600).map(|n| format!("      <PageSection title=\"Bloc {n}\"><p>{{items.map((item) => item.nom ?? \"—\").join(\", \")}}</p></PageSection>\n")).collect();
    let source = format!(
        "import {{ Page, PageSection }} from \"socle-ui\";\n\ninterface Item {{ nom?: string }}\nconst items: Item[] = [];\nexport default function Vue() {{\n  return (\n    <Page>\n{rows}    </Page>\n  );\n}}\n"
    );
    for n in 0..120 {
        desk.write(&format!("modules/m{n}/module.json"), &manifest);
        // Chaque page a son contenu : aucune ne profite de la vérification d’une autre.
        desk.write(&format!("modules/m{n}/pages/vue.tsx"), &format!("// {n}\n{source}"));
    }
    let timed = || async {
        let started = Instant::now();
        let snapshot = desk.snapshot().await;
        assert!(snapshot["modules"].as_array().unwrap().len() >= 120);
        started.elapsed()
    };
    let first = timed().await;
    let again = timed().await;
    println!("espace de 120 pages : première lecture {first:?}, relecture {again:?}");
    // La page changée est vérifiée de nouveau : une erreur apparaît, puis s’en va.
    for (code, broken) in [("const x = ;", true), (PAGE, false)] {
        desk.write("modules/m7/pages/vue.tsx", code);
        let text = desk.snapshot().await.to_string();
        assert_eq!(text.contains("Unexpected token"), broken, "erreurs de la page relue");
    }

    tokio::time::sleep(Duration::from_millis(800)).await;
    let announced = || desk.ui.event_names().iter().filter(|name| *name == "space:changed").count();
    let before = announced();
    let started = Instant::now();
    for n in 0..400 {
        desk.write(&format!("modules/modele/donnees/f{n}.txt"), "x");
    }
    let wrote = started.elapsed();
    eventually("la rafale est annoncée", || async { announced() > before }).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let burst = announced() - before;
    println!("400 fichiers écrits en {wrote:?} : {burst} annonces");
    let allowed = 6 + (wrote.as_millis() / 250) as usize;
    assert!(burst <= allowed, "{burst} annonces pour une rafale ({allowed} au plus)");
    // Le dernier changement est toujours annoncé.
    let after = announced();
    desk.write("modules/modele/donnees/dernier.txt", "x");
    eventually("le dernier changement est annoncé", || async { announced() > after }).await;
}
