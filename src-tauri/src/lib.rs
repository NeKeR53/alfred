mod agent_app;
mod ai;
mod accounts;
mod studio;
mod entry;
mod agent_capabilities;
mod agent_folders;
mod agent_missions;
mod agent_modules;
mod agent_panel;
mod agent_traces;
mod agent_cli;
mod ai_local;
mod ai_providers;
mod ai_secret;
mod agent_setup;
mod agent_workspace;
mod agents;
mod app_backups;
mod app_db;
mod atomic;
mod app_update;
mod assembly;
mod automations;
mod backups;
mod background;
mod awake;
mod busy;
mod badges;
mod best_effort;
mod blocking;
mod channels;
mod client_cache;
mod clock;
mod client_reads;
mod clients;
mod tool_accounts;
mod code_mode;
mod code_mode_skills;
mod conversation_scope;
mod desk;
mod commands;
mod composants;
mod composer;
mod consents;
mod compute_worker;
mod conversations;
mod coquille;
mod verify_code;
mod decisions;
mod design_lint;
mod dispatch;
mod document_blocks;
mod document_pages;
mod documents;
mod editor_command;
mod docs;
mod edit_distance;
mod error;
mod events;
mod examples;
mod folder_git;
mod folders;
mod cli_account;
mod module_cli;
mod function_results;
mod function_tests;
mod functions;
mod git;
mod i18n;
mod inline_text;
mod isolated;
mod git_network;
mod harness_commands;
mod held;
mod hex;
mod host_open;
mod jobs;
mod journal_local;
mod kept_json;
mod quiet;
mod kept_scripts;
mod learned;
mod layout;
mod libraries;
mod links;
mod listening_pass;
mod liveness;
#[cfg(test)]
mod layering;
#[cfg(test)]
mod loading_ratchet;
mod marketplace;
mod meetings;
mod mockup_gate;
mod memory;
mod mockups;
mod file_text;
mod model_files;
mod module_agent;
mod module_documents;
mod module_events;
mod module_files;
mod module_history;
mod module_lock;
mod module_search;
mod module_semantic;
mod modules_overview;
mod creator_access;
mod creator_status;
mod module_features;
mod agent_pages;
mod agent_roster;
mod agent_rules;
mod agent_scripts;
mod agent_sessions;
mod agent_outside;
mod agent_reserved;
mod agent_native_skills;
mod agent_native_tools;
mod agent_skill_fence;
mod conversation_views;
mod agent_tools;
mod menu;
mod menu_sections;
mod menu_zones;
mod oauth;
mod ocr;
mod notify_command;
mod onnx_runtime;
mod vision;
mod office;
mod page_recipes;
mod page_brief;
mod page_review;
mod page_windows;
mod pages;
mod panics;
mod parts;
mod ports;
mod permissions;
mod pill;
mod process_tree;
mod programs;
mod python;
mod reach;
mod reorganize;
mod schedules;
mod script_sdk;
mod secret_refs;
mod script_stop;
mod scripts;
mod section_icons;
mod server;
mod sessions;
mod setup;
mod socle_ui;
mod space;
mod space_db;
mod sql;
mod space_snapshots;
mod turn_photos;
#[cfg(test)]
mod no_commit_tests;
mod skill_keys;
mod skill_modules;
mod skill_python;
mod skills;
mod skills_apm;
mod update_policy;
mod user_themes;
mod spaces;
mod startup;
mod state;
mod state_refresh;
mod states;
mod states_disk;
mod system_notifications;
mod system_roots;
mod team_sync;
mod text;
mod transpile;
mod transport;
mod vault;
#[cfg(feature = "verify")]
mod verify;
mod voice;
mod watchman;
mod watchman_desktop;
mod webhooks;
mod webview;
#[cfg(windows)]
mod windows_env;

use std::sync::Arc;

use serde_json::Value;
use tauri::{Emitter, Manager};

use error::AppError;
use state::AppState;

#[tauri::command]
async fn alfred_invoke(app: tauri::AppHandle, command: String, args: Option<Value>) -> Result<Value, AppError> {
    dispatch::dispatch(startup::state(&app).await, &command, args.unwrap_or(Value::Null)).await
}

/// Lance un agent dont les sorties arrivent par `on_event`, un canal propre à la session (voir `agents::Output`).
#[tauri::command]
async fn alfred_agent_spawn(
    app: tauri::AppHandle,
    args: Value,
    on_event: tauri::ipc::Channel<Value>,
) -> Result<Value, AppError> {
    let send = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    blocking::off_workers(agents::spawn(&startup::state(&app).await, &args, agents::Output::Channel(send))).await
}

/// Réponse du protocole `alfred-page`.
fn page_response(page: pages::PageResponse) -> tauri::http::Response<Vec<u8>> {
    let mut response = tauri::http::Response::builder()
        .status(page.status)
        .header("Content-Type", page.content_type)
        .header("Cache-Control", "no-store")
        .header("Access-Control-Allow-Origin", "*");
    if let Some(csp) = &page.csp {
        response = response.header("Content-Security-Policy", csp);
    }
    response.body(page.body).unwrap_or_default()
}

/// Relance Alfred sur l’exécutable actuel (la nouvelle version, s’il a été remplacé). La demande passe par la fin
/// normale de l’application : les agents et les noyaux Python s’arrêtent. `restart` se bloque ou les laisse tourner
/// quand il part du fil principal.
#[tauri::command]
fn alfred_restart(app: tauri::AppHandle) {
    app.request_restart();
}

/// Ouvre l’inspecteur web de la fenêtre qui appelle (Cmd+Option+I, ou Ctrl+Maj+I, dans l’interface). Seulement dans
/// un binaire de développement : une version installée n’embarque pas l’inspecteur (Tauri ne compile
/// `open_devtools` qu’avec `debug_assertions`, et la fonctionnalité `devtools` n’est pas activée), et la commande y
/// répond par une erreur.
#[tauri::command]
fn alfred_open_devtools(window: tauri::WebviewWindow) -> Result<(), AppError> {
    #[cfg(debug_assertions)]
    {
        window.open_devtools();
        Ok(())
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = window;
        Err(AppError::new("L’inspecteur n’existe que dans un Alfred de développement."))
    }
}

/// Commandes de la fenêtre ; le banc de vérification ajoute la sienne, absente des versions normales.
#[cfg(not(feature = "verify"))]
fn handlers() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        alfred_invoke,
        alfred_agent_spawn,
        page_windows::alfred_open_window,
        agents::window::alfred_open_agents_window,
        agents::window::alfred_show_main_window,
        notify_command::alfred_notify_system,
        alfred_restart,
        background::alfred_close_hides,
        alfred_open_devtools
    ]
}

#[cfg(feature = "verify")]
fn handlers() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        alfred_invoke,
        alfred_agent_spawn,
        page_windows::alfred_open_window,
        agents::window::alfred_open_agents_window,
        agents::window::alfred_show_main_window,
        notify_command::alfred_notify_system,
        alfred_restart,
        background::alfred_close_hides,
        alfred_open_devtools,
        verify::verify_result
    ]
}

/// Lecteurs de fichiers reçus, chacun dans son processus (voir `isolated.rs`) : son option et son point d’entrée.
#[doc(hidden)]
pub const FILE_READERS: &[(&str, fn() -> i32)] = &[
    (documents::EXTRACT_PDF_FLAG, documents::extract_pdf_from_stdin),
    (office::READ_SPREADSHEET_FLAG, office::read_spreadsheet_from_stdin),
    (document_pages::RENDER_PDF_FLAG, document_pages::render_from_stdin),
    (meetings::audio_file::DECODE_FLAG, meetings::audio_file::decode_main),
];

/// Argument qui fait de l’exécutable la CLI `alfred` des agents (`agent_cli.rs`).
pub const CLI_FLAG: &str = agent_cli::CLI_FLAG;

/// Argument qui fait de l’exécutable le processus de la recherche par le sens (`module_semantic.rs`).
pub const EMBED_WORKER_FLAG: &str = module_semantic::WORKER_FLAG;

/// Processus de la recherche par le sens : rend le code de sortie.
pub fn embed_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    module_semantic::worker_main(args)
}

/// Argument qui fait de l’exécutable le processus de lecture des images (`ocr.rs`).
pub const OCR_WORKER_FLAG: &str = ocr::WORKER_FLAG;

/// Processus de lecture des images : rend le code de sortie.
pub fn ocr_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    ocr::worker_main(args)
}

/// Argument qui fait de l’exécutable le processus de compréhension des images (`vision.rs`).
pub const VISION_WORKER_FLAG: &str = vision::WORKER_FLAG;

/// Processus de compréhension des images : rend le code de sortie.
pub fn vision_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    vision::worker_main(args)
}

/// Argument qui fait de l’exécutable le processus de séparation des voix des réunions (`meetings/diarize`).
pub const DIARIZE_WORKER_FLAG: &str = meetings::diarize::WORKER_FLAG;

/// Processus de séparation des voix : rend le code de sortie.
pub fn diarize_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    meetings::diarize::worker_main(args)
}

/// Argument qui fait de l’exécutable le processus des décisions (`decisions.rs`).
pub const DECIDE_WORKER_FLAG: &str = decisions::WORKER_FLAG;

/// Processus des décisions : rend le code de sortie.
pub fn decide_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    decisions::worker_main(args)
}

/// Argument qui fait de l’exécutable le processus des décisions apprises (`learned/model.rs`).
pub const LEARNED_WORKER_FLAG: &str = learned::model::WORKER_FLAG;

/// Processus des décisions apprises : rend le code de sortie.
pub fn learned_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    learned::model::worker_main(args)
}

/// Argument qui fait de l’exécutable le processus de la voix d’Alfred (`voice/speech_worker.rs`).
pub const SPEECH_WORKER_FLAG: &str = voice::SPEECH_WORKER_FLAG;

/// Processus de la voix d’Alfred : rend le code de sortie.
pub fn speech_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    voice::speech_worker_main(args)
}

/// Argument qui fait de l’exécutable le processus de dictée (`voice/stt_worker.rs`).
pub const STT_WORKER_FLAG: &str = voice::STT_WORKER_FLAG;

/// Processus de dictée : rend le code de sortie.
pub fn stt_worker_main(args: Vec<std::ffi::OsString>) -> i32 {
    voice::stt_worker_main(args)
}

/// CLI `alfred` des agents : rend le code de sortie.
pub fn cli_main(args: Vec<String>) -> i32 {
    agent_cli::main(args)
}

/// Ce qui ouvre une adresse ou un fichier avec l’application du système (`host_open`).
fn opener() -> host_open::Opener {
    host_open::Opener {
        url: |url| tauri_plugin_opener::open_url(url, None::<&str>).map_err(|error| error.to_string()),
        path: |path| tauri_plugin_opener::open_path(path, None::<&str>).map_err(|error| error.to_string()),
        #[cfg(windows)]
        reveal: |path| tauri_plugin_opener::reveal_item_in_dir(path).map_err(|error| error.to_string()),
    }
}

/// Ouvre la base et lance tout ce qui en dépend. Sur le fil principal.
fn open(app: &tauri::AppHandle, data_dir: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let state = AppState::new(data_dir).unwrap_or_else(|error| startup::give_up(app, &error));
    app.manage(state.clone());
    startup::tell_damaged_database(app, &state);
    // L’icône d’Alfred dans la barre des menus, dans la langue lue par `AppState::new`. Sans elle, une fenêtre
    // cachée ne se rouvrirait que par le Dock : son échec est écrit au journal sans arrêter Alfred.
    if let Err(error) = background::install(app) {
        log::error!("Icône de la barre des menus impossible : {error}");
    }
    // La pastille : questions gardées, raccourci global. Un raccourci refusé est dit dans les réglages.
    pill::install(app, &state);
    // La voix d’Alfred se charge pendant que la fenêtre s’ouvre.
    {
        let state = state.clone();
        tauri::async_runtime::spawn(async move { voice::preload(state) });
    }

    // Les événements du cœur partent vers la fenêtre ; le pont de développement s’y abonne aussi.
    let handle = app.clone();
    let mut switches = state::SpaceSwitches::new(&state);
    let mut events = state.events.subscribe();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events::next(&mut events).await {
            // Un autre espace ouvert (ou plus aucun) : les fenêtres de page de l’espace quitté se
            // ferment, plutôt que de lire et d’écrire dans le suivant, même si l’événement s’est perdu.
            if switches.happened(&handle.state::<Arc<AppState>>()) {
                for (label, page) in handle.webview_windows() {
                    if label.starts_with(page_windows::PREFIX) {
                        let _ = page.close();
                    }
                }
            }
            let _ = handle.emit("alfred:event", event);
        }
    });

    if let Err(error) = tauri::async_runtime::block_on(server::start(state.clone())) {
        startup::give_up(app, &error);
    }
    #[cfg(feature = "verify")]
    verify::attach(app, data_dir, state.server()?.port)?;
    let _runtime = tauri::async_runtime::handle().inner().enter();
    app_backups::start(&state);
    backups::start(state.clone());
    jobs::start(state.clone());
    module_events::start(state.clone());
    agents::watches::start(state.clone());
    ai_providers::start(state.clone());
    meetings::start(state.clone());
    // Micro de réunion (AP-13) : le pont du vrai micro vers le micro virtuel, si l’interrupteur est allumé.
    voice::meeting_mic::install(&state);
    module_semantic::start(state.clone());
    memory::start(state.clone());
    file_text::start(state.clone());
    team_sync::start(state.clone());
    creator_access::start(state.clone());
    automations::start(state.clone());
    watchman_desktop::start(app.clone(), state.clone(), data_dir);
    state_refresh::start(state.clone());
    app_update::start(state.clone());
    schedules::start(state);
    app.manage(startup::Opened);
    Ok(())
}

/// macOS peut arrêter la page d’une fenêtre (mémoire) : la grande vue resterait un fond flou vide.
fn builder() -> tauri::Builder<tauri::Wry> {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        log::error!("Page de la fenêtre « {} » arrêtée par le système", webview.label());
        if webview.label() == pill::windows::OVERLAY {
            pill::background(async { pill::opening::failed("le système a arrêté la page", "") });
        }
    });
    builder
}

pub fn run() {
    builder()
        // Un second lancement montre la fenêtre de celui qui tourne déjà, même cachée (AP-1) ; un second démarrage
        // à l’ouverture de session (`--hidden`) ne la montre pas.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !background::starts_hidden(&args) {
                background::reveal_main(app, background::Reason::SecondLaunch);
            }
        }))
        // Les décorations ne sont ni gardées ni remises : la configuration en décide (sans barre native sous Windows,
        // `tauri.windows.conf.json`). Un état gardé avant ce choix remettait la barre de Windows, en double avec les
        // boutons de la barre du haut. La visibilité non plus : une fenêtre cachée en arrière-plan (AP-1) puis
        // « Quitter » reviendrait cachée au lancement suivant ; `setup` décide de la montrer.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::DECORATIONS
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        )
        // Raccourcis globaux de la pastille (AP-2, AP-13, AP-34), réglables dans Réglages › Raccourcis.
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|_app, shortcut, event| {
                    let pressed = event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed;
                    if let Some(slot) = pill::shortcut::slot_of(shortcut) {
                        pill::on_shortcut(slot, pressed);
                    } else if pressed && pill::shortcut::is_escape(shortcut) {
                        // Échap pendant la conversation vocale (AP-12), la réponse en réunion (AP-13) ou la dictée mains libres.
                        pill::on_escape();
                    }
                })
                .build(),
        )
        // « Ouvrir Alfred à l’ouverture de session » : lancé ainsi, Alfred reçoit `--hidden` et démarre caché.
        .plugin(tauri_plugin_autostart::Builder::new().arg(background::HIDDEN_FLAG).build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // Asynchrone : un protocole synchrone lit et transpile les fichiers d’un cadre sur le fil principal, et fige
        // toutes les fenêtres pendant l’ouverture d’une page.
        .register_asynchronous_uri_scheme_protocol("alfred-page", |context, request, responder| {
            let app = context.app_handle().clone();
            let path = request.uri().path().to_string();
            blocking::spawn(async move {
                let state = startup::state(&app).await;
                tauri::async_runtime::spawn_blocking(move || {
                    let origin = if cfg!(windows) { "http://alfred-page.localhost" } else { "alfred-page:" };
                    responder.respond(page_response(pages::respond(&state, &path, "", origin)));
                });
            });
        })
        // Les fichiers de la grande vue, pour elle seule. Un son, une vidéo ou un document lourd ne passe pas par une
        // commande : il se lit par morceaux.
        .register_asynchronous_uri_scheme_protocol(pill::viewer::SCHEME, |context, request, responder| {
            let is_overlay = context.webview_label() == pill::windows::OVERLAY;
            let query = request.uri().query().filter(|_| is_overlay).unwrap_or_default().to_string();
            let range = request.headers().get("Range").and_then(|range| range.to_str().ok()).map(str::to_string);
            tauri::async_runtime::spawn_blocking(move || responder.respond(pill::shown_bytes(&query, range.as_deref())));
        })
        .setup(|app| {
            webview::keep_awake(app.handle());
            host_open::install(opener());
            // D’abord : une panique plus tard laisse une trace (en release, elle ferme Alfred sans message).
            if let Ok(log_dir) = app.path().app_log_dir() {
                panics::install(&log_dir);
                journal_local::install(&log_dir);
            }
            // Avant tout chargement de page : aucun document de la fenêtre n’a WebRTC.
            if let Some(window) = app.get_webview_window("main") {
                webview::harden(&window);
                // La fenêtre est créée cachée (`visible: false`) : elle se montre tout de suite, sauf au démarrage à
                // l’ouverture de session (AP-1), où Alfred reste dans la barre des menus.
                if !background::starts_hidden(std::env::args_os()) {
                    let _ = window.show();
                }
            }
            let data_dir = app.path().app_data_dir()?;
            vault::init(&data_dir);
            git_network::init(&data_dir);
            // Une voix effacée attend que la base soit nettoyée avant de s’ouvrir (AP-114) : la fenêtre, déjà là, montre le
            // dernier espace connu, et ses commandes attendent (`startup::state`). Rien à nettoyer : tout se suit ici.
            let database = data_dir.join("alfred.sqlite");
            if !meetings::scrub::needed(&database) {
                return open(app.handle(), &data_dir);
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                meetings::scrub::at_start(&database);
                let app = handle.clone();
                let opened = handle.run_on_main_thread(move || {
                    if let Err(error) = open(&app, &data_dir) {
                        startup::give_up(&app, &AppError::new(error.to_string()));
                    }
                });
                if let Err(error) = opened {
                    log::error!("Alfred n’a pas pu finir de s’ouvrir : {error}");
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            let focused = match event {
                tauri::WindowEvent::Focused(focused) => Some(*focused),
                tauri::WindowEvent::Destroyed => Some(false),
                _ => None,
            };
            if let Some(focused) = focused {
                let state = window.app_handle().try_state::<std::sync::Arc<state::AppState>>();
                module_semantic::focus(state.as_deref(), window.label(), focused);
            }
            // La croix de la fenêtre principale la cache, si le réglage le demande (AP-1) : Alfred continue en
            // arrière-plan, avec ses fenêtres de page. L’interface l’apprend par `alfred_close_hides` et ne la ferme
            // pas (`src/shell/windowClose.ts`).
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if background::on_close(window.label(), background::keeps_running()) == background::OnClose::Hide {
                    api.prevent_close();
                    background::hide_main(window);
                }
            }
            // Fermer vraiment la fenêtre principale ferme ses fenêtres de page : sans elle, rien ne permet d’en
            // rouvrir une ni de changer d’espace.
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                for (label, page) in window.app_handle().webview_windows() {
                    if label.starts_with(page_windows::PREFIX) {
                        let _ = page.close();
                    }
                }
            }
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let windows = window.app_handle().webview_windows();
                if background::nothing_left(window.label(), windows.keys().map(String::as_str)) {
                    window.app_handle().exit(0);
                }
            }
        })
        .invoke_handler(handlers())
        .build(tauri::generate_context!())
        .expect("Alfred n’a pas pu démarrer")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => {
                automations::shutdown(&app.state::<Arc<AppState>>());
                agents::shutdown();
                python::kernel::kernels().stop_all("Alfred se ferme.");
                journal_local::closed();
            }
            // Clic sur l’icône du Dock : la fenêtre principale revient, même cachée (AP-1). Une notification, non (AP-149).
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => background::reopen(app),
            _ => {
                let _ = app;
            }
        });
}

/// Accès réservé aux tests d’intégration (`src-tauri/tests/`) : le cœur d’Alfred sans la fenêtre Tauri. Rien ici ne
/// change le comportement de l’application ; ces fonctions assemblent ce que `run` assemble, sur un port libre.
#[doc(hidden)]
pub mod testing {
    use std::sync::Arc;

    pub use crate::dispatch::dispatch;
    pub use crate::error::{AppError, AppResult};
    pub use crate::events::AppEvent;
    pub use crate::state::AppState;

    /// Démarre les routes HTTP locales (pont `/sdk` et CLI des agents, webhooks, retour OAuth) sur un port libre et
    /// le déclare, comme `server::start`, sans prendre le port fixe de l’instance de développement.
    pub async fn start_server(state: &Arc<AppState>) -> u16 {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("port local libre");
        let port = listener.local_addr().expect("adresse locale").port();
        let _ = state.server.set(crate::state::ServerInfo { port });
        let router = crate::server::routes().with_state(state.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        port
    }

    /// Donne le droit de créer sans interroger de marketplace, aux parcours qui ne portent pas sur lui.
    pub fn grant_creation(state: &AppState) {
        state.part::<crate::creator_access::Access>().grant(true);
    }

    /// Lance la boucle qui rafraîchit les états partagés, comme au démarrage d’Alfred.
    pub fn start_state_refresh(state: &Arc<AppState>) {
        crate::state_refresh::start(state.clone());
    }

    /// Lance la boucle de planification, comme au démarrage d’Alfred.
    pub fn start_schedules(state: &Arc<AppState>) {
        crate::schedules::start(state.clone());
    }

    /// Réponse du protocole `alfred-page` à un chemin, telle que la reçoit un cadre isolé.
    pub struct Page {
        pub status: u16,
        pub content_type: &'static str,
        pub csp: Option<String>,
        pub body: String,
    }

    pub fn page(state: &AppState, path: &str) -> Page {
        let page = crate::pages::respond(state, path, "", "alfred-page:");
        Page {
            status: page.status,
            content_type: page.content_type,
            csp: page.csp,
            body: String::from_utf8_lossy(&page.body).into_owned(),
        }
    }

    /// Remet un jeton d’outils à une conversation, comme le fait le lancement d’un agent.
    pub fn register_agent(state: &AppState, token: &str, conversation: &str) {
        if let Ok(mut tokens) = state.agent_tokens.lock() {
            tokens.insert(token.to_string(), conversation.to_string());
        }
    }

    /// Fait d’une conversation celle de Builder, le seul agent qui construit et vérifie une page ou un module (AP-35).
    pub fn give_to_builder(state: &AppState, conversation: &str) {
        let db = state.app_db.lock().expect("base de l’application");
        db.execute(
            "INSERT INTO agent_bindings (conversation, agent) VALUES (?1, ?2) ON CONFLICT (conversation) DO UPDATE SET agent = excluded.agent",
            [conversation, crate::agent_roster::BUILDER],
        )
        .expect("conversation de Builder");
    }
}
